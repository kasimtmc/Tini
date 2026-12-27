//! The user's folders watched: every sub-folder (new ones as they appear, symlinks not followed; hidden ones, those
//! whose name starts with `.`, and Tını's own folders not), what changes their music (a music file, a folder) told
//! once its burst is over (500 ms quiet, at most 5 s after its first event). Linux's inotify, on a thread of its own
//! that walks the folders first (never on its caller's path) and only tells: what is told asks for a scan, never
//! touches the UI. Events lost (the queue overflowed) walk the folders again. A folder that isn't there (a disk
//! unplugged) is looked for again every 30 s, and told when it is back. Elsewhere nothing is watched.

use std::path::PathBuf;

type OnChange = Box<dyn Fn() + Send>;

/// How long a burst of changes waits for quiet before it is told.
#[cfg(target_os = "linux")]
const QUIET: std::time::Duration = std::time::Duration::from_millis(500);
/// The longest a burst waits (a long copy is told on its way).
#[cfg(target_os = "linux")]
const MOST: std::time::Duration = std::time::Duration::from_secs(5);
/// How often folders that aren't there (or lost their watch) are looked for.
#[cfg(target_os = "linux")]
const RECHECK: std::time::Duration = std::time::Duration::from_secs(30);

/// The watch of some folders, stopped when dropped (its thread ended, its watches closed): held, never read.
pub struct Watcher {
    #[cfg(target_os = "linux")]
    _running: Option<linux::Running>,
}

impl Watcher {
    /// Watches `folders` and their sub-folders but `skip` and what is under them (Tını's own folders: its writes are no
    /// change of the music), walked on its thread (it returns at once), calling `on_change` once for each burst of
    /// changes in them, on its thread.
    pub fn new(folders: &[PathBuf], skip: &[PathBuf], on_change: OnChange) -> Watcher {
        #[cfg(target_os = "linux")]
        {
            Watcher { _running: linux::Running::start(folders, skip, on_change) }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (folders, skip, on_change);
            Watcher {}
        }
    }

    /// The folders that weren't there looked for now, not at the next 30 s (a test's).
    #[doc(hidden)]
    pub fn recheck(&self) {
        #[cfg(target_os = "linux")]
        if let Some(r) = &self._running {
            r.recheck();
        }
    }

    /// Whether its first walk is over (a test's look inside; elsewhere than Linux, always).
    #[doc(hidden)]
    pub fn is_watching(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self._running.as_ref().is_none_or(|r| r.is_watching());
        #[cfg(not(target_os = "linux"))]
        true
    }

    /// Waits until its first walk is over (a test's).
    #[doc(hidden)]
    pub fn wait_watching(&self) {
        #[cfg(target_os = "linux")]
        if let Some(r) = &self._running {
            r.wait_watching();
        }
    }

    /// The events of what `during` does lost, as when the queue overflows (a test's).
    #[doc(hidden)]
    pub fn lose_events(&self, during: impl FnOnce()) {
        #[cfg(target_os = "linux")]
        if let Some(r) = &self._running {
            return r.lose_events(during);
        }
        during();
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{MOST, OnChange, QUIET, RECHECK};
    use std::collections::HashMap;
    use std::ffi::CString;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex, MutexGuard};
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

    /// What the thread is asked, and what it says back.
    #[derive(Default)]
    struct Ctl {
        stop: bool,
        /// Its first walk is over.
        watching: bool,
        /// (a test's) Stop reading events until let go; `held` once it has.
        hold: bool,
        held: bool,
        /// (a test's) The events waiting thrown away, as an overflow.
        overflow: bool,
        /// (a test's) The folders that weren't there looked for now.
        recheck: bool,
    }

    #[derive(Default)]
    struct Shared {
        ctl: Mutex<Ctl>,
        cv: Condvar,
        /// Asked to stop (also seen mid-walk: a drop never waits out a whole walk).
        stop: AtomicBool,
    }

    impl Shared {
        fn ctl(&self) -> MutexGuard<'_, Ctl> {
            self.ctl.lock().unwrap_or_else(|e| e.into_inner())
        }
        fn wait<'a>(&self, g: MutexGuard<'a, Ctl>) -> MutexGuard<'a, Ctl> {
            self.cv.wait(g).unwrap_or_else(|e| e.into_inner())
        }
    }

    pub struct Running {
        /// Written to wake the thread (to stop, or a test's ask).
        wake: OwnedFd,
        shared: Arc<Shared>,
        thread: Option<JoinHandle<()>>,
    }

    impl Running {
        pub fn start(folders: &[PathBuf], skip: &[PathBuf], on_change: OnChange) -> Option<Running> {
            // SAFETY: plain calls; each fd returned is checked and then owned.
            let ino = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
            if ino < 0 {
                log("watch: inotify unavailable");
                return None;
            }
            let ino = unsafe { OwnedFd::from_raw_fd(ino) };
            let wake = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
            if wake < 0 {
                log("watch: no eventfd");
                return None;
            }
            let wake = unsafe { OwnedFd::from_raw_fd(wake) };
            let shared = Arc::new(Shared::default());
            let (wake_fd, sh) = (wake.as_raw_fd(), shared.clone());
            let (roots, skip) = (folders.to_vec(), skip.to_vec());
            let thread = std::thread::Builder::new()
                .name("tini-watch".into())
                .spawn(move || {
                    // (Tını's own folders as the walk meets them: their real paths)
                    let skip = skip.iter().map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())).collect();
                    let w = Watches {
                        ino,
                        roots,
                        skip,
                        stop: sh.clone(),
                        by_wd: HashMap::new(),
                        missing: Vec::new(),
                        unwatched: 0,
                        told_full: false,
                    };
                    w.run(wake_fd, &sh, on_change)
                })
                .ok()?;
            Some(Running { wake, shared, thread: Some(thread) })
        }

        fn poke(&self) {
            let one: u64 = 1;
            // SAFETY: an eventfd we own, eight bytes written from a live u64.
            unsafe { libc::write(self.wake.as_raw_fd(), (&one as *const u64).cast(), 8) };
        }

        pub fn is_watching(&self) -> bool {
            self.shared.ctl().watching
        }

        pub fn recheck(&self) {
            self.shared.ctl().recheck = true;
            self.poke();
        }

        pub fn wait_watching(&self) {
            let mut c = self.shared.ctl();
            while !c.watching && self.thread.as_ref().is_some_and(|t| !t.is_finished()) {
                let (g, _) = self.shared.cv.wait_timeout(c, std::time::Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner());
                c = g;
            }
        }

        pub fn lose_events(&self, during: impl FnOnce()) {
            {
                let mut c = self.shared.ctl();
                c.hold = true;
                self.poke();
                while !c.held && self.thread.as_ref().is_some_and(|t| !t.is_finished()) {
                    let (g, _) = self.shared.cv.wait_timeout(c, std::time::Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner());
                    c = g;
                }
            }
            during();
            let mut c = self.shared.ctl();
            c.overflow = true;
            c.hold = false;
            self.shared.cv.notify_all();
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.shared.stop.store(true, Ordering::SeqCst);
            self.shared.ctl().stop = true;
            self.shared.cv.notify_all();
            self.poke();
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    struct Watches {
        ino: OwnedFd,
        /// The folders asked (walked again after an overflow).
        roots: Vec<PathBuf>,
        /// Folders never watched, nor what is under them (Tını's own; real paths).
        skip: Vec<PathBuf>,
        /// Where a stop is asked.
        stop: Arc<Shared>,
        /// Each watch's folder.
        by_wd: HashMap<i32, PathBuf>,
        /// The folders asked that weren't there at the last look (looked for again every [`RECHECK`]).
        missing: Vec<PathBuf>,
        /// Folders the last walk could not watch (the system's limit of watches reached).
        unwatched: usize,
        /// That limit was told (once, with a count only).
        told_full: bool,
    }

    impl Watches {
        /// Every folder asked and those under it watched (again: a watched folder keeps its watch).
        fn walk_roots(&mut self) {
            self.unwatched = 0;
            self.missing.clear();
            for r in self.roots.clone() {
                match std::fs::canonicalize(&r) {
                    Ok(real) => self.add_tree(&real),
                    Err(_) => self.missing.push(r),
                }
            }
            if self.unwatched > 0 && !self.told_full {
                self.told_full = true;
                log(&format!("watch: the system's limit of watches reached, {} folders unwatched", self.unwatched));
            }
        }

        /// Whether a stop was asked.
        fn stopping(&self) -> bool {
            self.stop.stop.load(Ordering::SeqCst)
        }

        /// `dir` and the folders under it watched (symlinks not followed: no loops; hidden ones and Tını's own not),
        /// until a stop is asked.
        fn add_tree(&mut self, dir: &Path) {
            let mut todo = vec![dir.to_path_buf()];
            while let Some(d) = todo.pop() {
                if self.stopping() {
                    return;
                }
                if self.skip.iter().any(|s| d.starts_with(s)) || !self.add(&d) {
                    continue;
                }
                let Ok(entries) = std::fs::read_dir(&d) else { continue };
                for e in entries.flatten() {
                    if !super::super::hidden(&e.file_name()) && e.file_type().is_ok_and(|t| t.is_dir()) {
                        todo.push(e.path());
                    }
                }
            }
        }

        /// The folders asked that came back (or lost their watch while there) watched; whether any did.
        fn recheck(&mut self) -> bool {
            let mut back = false;
            let mut missing = Vec::new();
            for r in self.roots.clone() {
                let Ok(real) = std::fs::canonicalize(&r) else {
                    missing.push(r);
                    continue;
                };
                if self.by_wd.values().any(|p| *p == real) {
                    continue;
                }
                self.add_tree(&real);
                // (one the system's limit keeps unwatched isn't told each time)
                back |= self.by_wd.values().any(|p| *p == real);
            }
            self.missing = missing;
            back
        }

        /// Whether `dir` is watched (or could not be only for the limit: its sub-folders are counted too).
        fn add(&mut self, dir: &Path) -> bool {
            let Ok(c) = CString::new(dir.as_os_str().as_bytes()) else { return false };
            // SAFETY: an open inotify fd and a valid C string.
            let wd = unsafe { libc::inotify_add_watch(self.ino.as_raw_fd(), c.as_ptr(), MASK) };
            if wd < 0 {
                if io::Error::last_os_error().raw_os_error() == Some(libc::ENOSPC) {
                    self.unwatched += 1;
                    return true;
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

        fn run(mut self, wake: i32, shared: &Shared, on_change: OnChange) {
            self.walk_roots();
            shared.ctl().watching = true;
            shared.cv.notify_all();
            // (first event, last event) of the burst not told yet
            let mut pending: Option<(Instant, Instant)> = None;
            let mut buf = vec![0u8; 64 * 1024];
            let mut next_recheck = Instant::now() + RECHECK;
            loop {
                let mut lost = false;
                let recheck;
                {
                    let mut c = shared.ctl();
                    if c.hold && !c.stop {
                        c.held = true;
                        shared.cv.notify_all();
                        while c.hold && !c.stop {
                            c = shared.wait(c);
                        }
                        c.held = false;
                    }
                    if c.stop {
                        return;
                    }
                    if std::mem::take(&mut c.overflow) {
                        lost = true;
                    }
                    recheck = std::mem::take(&mut c.recheck);
                }
                if recheck || Instant::now() >= next_recheck {
                    next_recheck = Instant::now() + RECHECK;
                    if self.recheck() {
                        let now = Instant::now();
                        pending = Some((pending.map_or(now, |(first, _)| first), now));
                    }
                }
                if lost {
                    self.drain(&mut buf);
                    if self.event(-1, libc::IN_Q_OVERFLOW, &[]) {
                        let now = Instant::now();
                        pending = Some((pending.map_or(now, |(first, _)| first), now));
                    }
                }
                let due = match pending {
                    None => next_recheck,
                    Some((first, last)) => (last + QUIET).min(first + MOST).min(next_recheck),
                };
                let timeout = due.saturating_duration_since(Instant::now()).as_millis().min(i32::MAX as u128) as i32;
                let mut fds = [
                    libc::pollfd { fd: self.ino.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                    libc::pollfd { fd: wake, events: libc::POLLIN, revents: 0 },
                ];
                // SAFETY: two live pollfds.
                let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
                if n < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                    log("watch: poll failed");
                    return;
                }
                if fds[1].revents != 0 {
                    let mut v: u64 = 0;
                    // SAFETY: an eventfd, eight bytes read into a live u64 (its count reset).
                    unsafe { libc::read(wake, (&mut v as *mut u64).cast(), 8) };
                    continue;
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

        /// The events waiting thrown away (a test's lost events).
        fn drain(&mut self, buf: &mut [u8]) {
            // SAFETY: an open inotify fd, read into a live buffer of its length.
            while unsafe { libc::read(self.ino.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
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
                // (what happened meanwhile is not known: new folders among it watched; the scan reads the rest)
                self.walk_roots();
                return true;
            }
            if mask & libc::IN_IGNORED != 0 {
                self.by_wd.remove(&wd);
                return false;
            }
            let Some(dir) = self.by_wd.get(&wd).cloned() else { return false };
            if name.is_empty() {
                // (the folder itself went: deleted or unmounted; or moved away, an added folder's watch then no longer
                // its path's: dropped, looked for again. A sub-folder moved went with its parent's IN_MOVED_FROM, and
                // one moved within is watched anew at its IN_MOVED_TO: never dropped here)
                let added = mask & libc::IN_MOVE_SELF != 0
                    && self.roots.iter().any(|r| std::fs::canonicalize(r).map_or(*r == dir, |real| real == dir));
                if added {
                    self.remove_tree(&dir);
                }
                return true;
            }
            let name = std::ffi::OsStr::from_bytes(name);
            if super::super::hidden(name) {
                return false;
            }
            let path = dir.join(name);
            if mask & libc::IN_ISDIR != 0 {
                if self.skip.iter().any(|s| path.starts_with(s)) {
                    return false;
                }
                if mask & libc::IN_MOVED_FROM != 0 {
                    self.remove_tree(&path);
                }
                if mask & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0 {
                    self.add_tree(&path);
                }
                return true;
            }
            // (a playlist, a picture, a temporary file: no change of the music)
            super::super::scan::is_music(&path)
        }
    }

    fn log(msg: &str) {
        crate::platform::bridge().log(msg);
    }
}
