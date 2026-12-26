//! The user's folders watched: every sub-folder (new ones as they appear, symlinks not followed), what changes in them
//! told once its burst is over (500 ms quiet, at most 5 s after its first event). Linux's inotify, on a thread of its
//! own that only tells: what is told asks for a scan, never touches the UI. Elsewhere nothing is watched.

use std::path::PathBuf;

type OnChange = Box<dyn Fn() + Send>;

/// How long a burst of changes waits for quiet before it is told.
#[cfg(target_os = "linux")]
const QUIET: std::time::Duration = std::time::Duration::from_millis(500);
/// The longest a burst waits (a long copy is told on its way).
#[cfg(target_os = "linux")]
const MOST: std::time::Duration = std::time::Duration::from_secs(5);

/// The watch of some folders, stopped when dropped (its thread ended, its watches closed): held, never read.
pub struct Watcher {
    #[cfg(target_os = "linux")]
    _running: Option<linux::Running>,
}

impl Watcher {
    /// Watches `folders` and their sub-folders (set up before it returns), calling `on_change` once for each burst of
    /// changes in them, on its thread.
    pub fn new(folders: &[PathBuf], on_change: OnChange) -> Watcher {
        #[cfg(target_os = "linux")]
        {
            Watcher { _running: linux::Running::start(folders, on_change) }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (folders, on_change);
            Watcher {}
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{MOST, OnChange, QUIET};
    use std::collections::HashMap;
    use std::ffi::CString;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::thread::JoinHandle;
    use std::time::Instant;

    /// What is watched in a folder: what changes its music, and the folder itself going away.
    const MASK: u32 = libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MODIFY
        | libc::IN_CLOSE_WRITE
        | libc::IN_MOVED_FROM
        | libc::IN_MOVED_TO
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF
        | libc::IN_ONLYDIR
        | libc::IN_DONT_FOLLOW;

    pub struct Running {
        /// Written to stop the thread.
        stop: OwnedFd,
        thread: Option<JoinHandle<()>>,
    }

    impl Running {
        pub fn start(folders: &[PathBuf], on_change: OnChange) -> Option<Running> {
            // SAFETY: plain calls; each fd returned is checked and then owned.
            let ino = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
            if ino < 0 {
                log("watch: inotify unavailable");
                return None;
            }
            let ino = unsafe { OwnedFd::from_raw_fd(ino) };
            let stop = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
            if stop < 0 {
                log("watch: no eventfd");
                return None;
            }
            let stop = unsafe { OwnedFd::from_raw_fd(stop) };
            let mut w = Watches { ino, by_wd: HashMap::new(), full: false };
            for f in folders {
                if let Ok(f) = std::fs::canonicalize(f) {
                    w.add_tree(&f);
                }
            }
            let stop_fd = stop.as_raw_fd();
            let thread = std::thread::Builder::new()
                .name("tini-watch".into())
                .spawn(move || w.run(stop_fd, on_change))
                .ok()?;
            Some(Running { stop, thread: Some(thread) })
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let one: u64 = 1;
            // SAFETY: an eventfd we own, eight bytes written from a live u64.
            unsafe { libc::write(self.stop.as_raw_fd(), (&one as *const u64).cast(), 8) };
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    struct Watches {
        ino: OwnedFd,
        /// Each watch's folder.
        by_wd: HashMap<i32, PathBuf>,
        /// The system's limit of watches reached (told once).
        full: bool,
    }

    impl Watches {
        /// `dir` and the folders under it watched (symlinks not followed: no loops).
        fn add_tree(&mut self, dir: &Path) {
            let mut todo = vec![dir.to_path_buf()];
            while let Some(d) = todo.pop() {
                if !self.add(&d) {
                    continue;
                }
                let Ok(entries) = std::fs::read_dir(&d) else { continue };
                for e in entries.flatten() {
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        todo.push(e.path());
                    }
                }
            }
        }

        fn add(&mut self, dir: &Path) -> bool {
            if self.full {
                return false;
            }
            let Ok(c) = CString::new(dir.as_os_str().as_bytes()) else { return false };
            // SAFETY: an open inotify fd and a valid C string.
            let wd = unsafe { libc::inotify_add_watch(self.ino.as_raw_fd(), c.as_ptr(), MASK) };
            if wd < 0 {
                if io::Error::last_os_error().raw_os_error() == Some(libc::ENOSPC) {
                    self.full = true;
                    log("watch: the system's limit of watches reached");
                }
                return false;
            }
            self.by_wd.insert(wd, dir.to_path_buf());
            true
        }

        /// The watches of `dir` and what is under it dropped (moved away: their paths no longer theirs).
        fn remove_tree(&mut self, dir: &Path) {
            let gone: Vec<i32> = self.by_wd.iter().filter(|(_, p)| p.starts_with(dir)).map(|(&wd, _)| wd).collect();
            for wd in gone {
                self.by_wd.remove(&wd);
                // SAFETY: an open inotify fd; a watch of it (or one already gone: an error, ignored).
                unsafe { libc::inotify_rm_watch(self.ino.as_raw_fd(), wd) };
            }
        }

        fn run(mut self, stop: i32, on_change: OnChange) {
            // (first event, last event) of the burst not told yet
            let mut pending: Option<(Instant, Instant)> = None;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let timeout = match pending {
                    None => -1,
                    Some((first, last)) => {
                        let due = (last + QUIET).min(first + MOST);
                        due.saturating_duration_since(Instant::now()).as_millis().min(i32::MAX as u128) as i32
                    }
                };
                let mut fds = [
                    libc::pollfd { fd: self.ino.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                    libc::pollfd { fd: stop, events: libc::POLLIN, revents: 0 },
                ];
                // SAFETY: two live pollfds.
                let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
                if n < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                    log("watch: poll failed");
                    return;
                }
                if fds[1].revents != 0 {
                    return;
                }
                if fds[0].revents != 0 && self.read(&mut buf) {
                    let now = Instant::now();
                    pending = Some((pending.map_or(now, |(first, _)| first), now));
                }
                if let Some((first, last)) = pending {
                    let now = Instant::now();
                    if now >= last + QUIET || now >= first + MOST {
                        pending = None;
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&on_change));
                    }
                }
            }
        }

        /// The events waiting read (new folders watched, moved-away ones dropped); whether any changed the folders.
        fn read(&mut self, buf: &mut [u8]) -> bool {
            let mut changed = false;
            loop {
                // SAFETY: an open inotify fd, read into a live buffer of its length.
                let n = unsafe { libc::read(self.ino.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    return changed;
                }
                let head = std::mem::size_of::<libc::inotify_event>();
                let mut at = 0;
                while at + head <= n as usize {
                    // SAFETY: a whole event's header lies at `at` (the kernel writes whole events); read unaligned.
                    let ev: libc::inotify_event = unsafe { std::ptr::read_unaligned(buf[at..].as_ptr().cast()) };
                    let name_end = (at + head + ev.len as usize).min(n as usize);
                    let raw = &buf[at + head..name_end];
                    let name = &raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len())];
                    at = name_end;
                    changed |= self.event(ev.wd, ev.mask, name);
                }
            }
        }

        fn event(&mut self, wd: i32, mask: u32, name: &[u8]) -> bool {
            if mask & libc::IN_Q_OVERFLOW != 0 {
                return true;
            }
            if mask & libc::IN_IGNORED != 0 {
                self.by_wd.remove(&wd);
                return false;
            }
            let Some(dir) = self.by_wd.get(&wd) else { return false };
            let path = dir.join(std::ffi::OsStr::from_bytes(name));
            if mask & libc::IN_ISDIR != 0 && !name.is_empty() {
                if mask & libc::IN_MOVED_FROM != 0 {
                    self.remove_tree(&path);
                }
                if mask & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0 {
                    self.add_tree(&path);
                }
            }
            true
        }
    }

    fn log(msg: &str) {
        crate::platform::bridge().log(msg);
    }
}
