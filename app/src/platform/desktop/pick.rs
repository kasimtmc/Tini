//! The system's file dialog (KompozR filekit's: the desktop portal's, else zenity's or kdialog's) for a folder (opened
//! in the XDG Music folder) or a picture (in the XDG Pictures folder), over the app's window, waited for on a thread
//! of its own: one open at a time of each kind ([`Slot`]), a test's picker in place of the dialog.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// A picker: what the dialog gave (a path, or the portal's `file://` address), none if closed without a choice; an
/// error if it couldn't be shown.
pub type Picker = Arc<dyn Fn() -> Result<Option<String>, ()> + Send + Sync>;

/// What is picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Image,
}

/// The pickers of one kind: whether one is open, and a test's in place of the dialog.
pub struct Slot {
    kind: Kind,
    test: RwLock<Option<Picker>>,
    open: AtomicBool,
}

impl Slot {
    pub const fn new(kind: Kind) -> Slot {
        Slot { kind, test: RwLock::new(None), open: AtomicBool::new(false) }
    }

    /// Makes `f` the picker (a test's: the system's dialog isn't shown), called off the UI thread; it gives a path or
    /// a `file://` address, none for a cancel.
    pub fn set_test(&self, f: impl Fn() -> Option<String> + Send + Sync + 'static) {
        *self.test.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(move || Ok(f())));
    }

    /// Whether a picker of it is open (or its answer still being made).
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }

    /// The slot taken for a picker; none if one is open (and left open).
    pub fn claim(&'static self) -> Option<Claim> {
        // (made only when taken: a claim dropped lets the slot go)
        (!self.open.swap(true, Ordering::SeqCst)).then(|| Claim(self))
    }
}

/// A slot taken: let go when dropped (even after a panic), so the next picker can open.
pub struct Claim(&'static Slot);

impl Drop for Claim {
    fn drop(&mut self) {
        self.0.open.store(false, Ordering::SeqCst);
    }
}

impl Claim {
    /// Shows the picker over `parent` (the portal's name of the window; empty: none), made here (the dialog's title is
    /// the app's texts': on the UI thread) and waited for on a thread named `name`, which tells `then` what it gave
    /// and lets the slot go; false (the slot let go) if there is no thread for it.
    pub fn show(self, parent: String, name: &str, then: impl FnOnce(Result<Option<String>, ()>) + Send + 'static) -> bool {
        let test = self.0.test.read().unwrap_or_else(|e| e.into_inner()).clone();
        let picker = test.unwrap_or_else(|| system(self.0.kind, parent));
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let _claim = self;
                then(picker());
            })
            .is_ok()
    }
}

/// The system's picker of `kind` over `parent`.
#[cfg(target_os = "linux")]
fn system(kind: Kind, parent: String) -> Picker {
    use kompoz::filekit::FileKitType;
    use kompoz::filekit::file_dialog::{FileDialogKind, FileDialogRequest};
    use kompoz::filekit::linux::{ChooserOptions, choose, default_title};
    let (start, request) = match kind {
        Kind::Folder => (
            super::xdg::music_dir_root(),
            FileDialogRequest { kind: FileDialogKind::OpenDirectory, ..FileDialogRequest::default() },
        ),
        Kind::Image => (
            super::xdg::pictures_dir_root(),
            FileDialogRequest { kind: FileDialogKind::OpenFiles, r#type: FileKitType::Image, ..FileDialogRequest::default() },
        ),
    };
    let request = FileDialogRequest {
        directory: if start.is_dir() { start.to_string_lossy().into_owned() } else { String::new() },
        ..request
    };
    let title = default_title(&request);
    Arc::new(move || {
        let result = choose(&ChooserOptions::from_env(), &parent, &title, &request);
        if result.error.is_some() {
            crate::platform::bridge().log(match kind {
                Kind::Folder => "folders: the folder picker couldn't be shown",
                Kind::Image => "playlists: the photo picker couldn't be shown",
            });
            return Err(());
        }
        Ok(result.files.into_iter().next())
    })
}

/// No picker here (the desktop's is Linux's in this version).
#[cfg(not(target_os = "linux"))]
fn system(_kind: Kind, _parent: String) -> Picker {
    Arc::new(|| Err(()))
}
