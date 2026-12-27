//! Android's side: TiniBridge (android/…/TiniBridge.kt) called through KompozR's JNI binding. The bridge object is
//! kept as a global reference from `nativeInit`; calls come from the UI thread or the workers (attached).

#![allow(unsafe_code)]

use super::{Bridge, Permission, PlaylistFile, Shown, TrackFile, Written};
use kompoz::platform::android::jni::{Env, Global, JNIEnv, JObject, MethodId, Vm, jclass, jvalue};
use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct Android {
    vm: Vm,
    object: Global,
}

// SAFETY: a global reference is valid on any thread; every call attaches the calling thread first.
unsafe impl Send for Android {}
// SAFETY: as above.
unsafe impl Sync for Android {}

static ANDROID: OnceLock<Android> = OnceLock::new();

/// Before `nativeInit` (the activity's onCreate, just after the library loads): no music, no permission.
struct NotReady;

impl Bridge for NotReady {
    fn query_audio(&self) -> Vec<tini_library::Track> {
        Vec::new()
    }
    fn permission(&self) -> Permission {
        Permission::None
    }
    fn request_permission(&self) {}
    fn open_app_settings(&self) {}
    fn cover(&self, _: i64, _: &str, _: u32, _: &Path) -> bool {
        false
    }
    fn cache_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }
    fn data_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }
    fn is_ready(&self) -> bool {
        false
    }
}

pub fn bridge() -> &'static dyn Bridge {
    match ANDROID.get() {
        Some(a) => a,
        None => &NotReady,
    }
}

impl Android {
    fn call<T>(&self, name: &CStr, signature: &CStr, f: impl FnOnce(&Env<'static>, JObject, MethodId) -> Option<T>) -> Option<T> {
        let env = self.vm.attach()?;
        let class = env.class_of(self.object.object())?;
        let method = env.method(&class, name, signature)?;
        f(&env, self.object.object(), method)
    }

    /// A bridge method without arguments giving UTF-8 bytes.
    fn text_call(&self, name: &CStr) -> Option<String> {
        self.call(name, c"()[B", |env, obj, m| env.utf8(env.call_object(obj, m, &[])?.object()))
    }

    /// A path the bridge's `name` (no arguments) gives; none if it gives nothing.
    fn path_call(&self, name: &CStr) -> Option<PathBuf> {
        self.text_call(name).filter(|t| !t.is_empty()).map(PathBuf::from)
    }

    fn void_call(&self, name: &CStr) {
        self.call(name, c"()V", |env, obj, m| env.call_void(obj, m, &[]).then_some(()));
    }

    /// A bridge method taking byte arrays (`args`: UTF-8 text, or a picture's bytes) and answering a change of a
    /// playlist or its picture (`what`, for the log): `ok\t<uri>`, `consent` or `failed`.
    fn written_call(&self, what: &str, name: &CStr, signature: &CStr, args: &[&[u8]]) -> Written {
        let answer = self.call(name, signature, |env, obj, m| {
            let arrays = args.iter().map(|a| env.new_bytes(a)).collect::<Option<Vec<_>>>()?;
            let values: Vec<jvalue> = arrays.iter().map(|a| jvalue::from(a.object())).collect();
            env.utf8(env.call_object(obj, m, &values)?.object())
        });
        let written = written_from(answer.as_deref().unwrap_or_default());
        if written == Written::Failed {
            log(&format!("{what}: a change failed"));
        }
        written
    }
}

/// A playlist change's answer (`ok\t<uri>`, `consent`, anything else a failure).
fn written_from(answer: &str) -> Written {
    match answer.split_once('\t') {
        Some(("ok", uri)) if !uri.is_empty() => Written::Done(uri.to_string()),
        _ if answer == "consent" => Written::NeedsConsent,
        _ => Written::Failed,
    }
}

/// The playlist files' rows (`uri\tname\town`).
fn playlists_from(rows: &str) -> Vec<PlaylistFile> {
    rows.lines()
        .filter_map(|row| {
            let mut f = row.split('\t');
            let (id, name, own) = (f.next()?, f.next()?, f.next()?);
            (!id.is_empty() && !name.is_empty()).then(|| PlaylistFile { id: id.to_string(), name: name.to_string(), own: own == "1" })
        })
        .collect()
}

impl Bridge for Android {
    fn query_audio(&self) -> Vec<tini_library::Track> {
        let tracks = self.text_call(c"queryAudio").map(|rows| tini_library::tracks_from_rows(&rows)).unwrap_or_default();
        log(&format!("library: {} tracks", tracks.len()));
        tracks
    }

    fn audio_paths(&self) -> Vec<(i64, String)> {
        let rows = self.text_call(c"audioPaths").unwrap_or_default();
        rows.lines()
            .filter_map(|l| {
                let (id, path) = l.split_once('\t')?;
                Some((id.parse().ok()?, path.to_string())).filter(|(_, p): &(i64, String)| !p.is_empty())
            })
            .collect()
    }

    fn permission(&self) -> Permission {
        match self.call(c"permissionState", c"()I", |env, obj, m| env.call_int(obj, m, &[])) {
            Some(1) => Permission::Granted,
            Some(2) => Permission::Denied,
            _ => Permission::None,
        }
    }

    fn request_permission(&self) {
        self.void_call(c"requestPermission");
    }

    fn open_app_settings(&self) {
        self.void_call(c"openAppSettings");
    }

    fn cover(&self, album_id: i64, track_uri: &str, size: u32, out: &Path) -> bool {
        self.call(c"cover", c"(J[BI[B)Z", |env, obj, m| {
            let uri = env.new_bytes(track_uri.as_bytes())?;
            let path = env.new_bytes(out.to_string_lossy().as_bytes())?;
            let size = size.min(i32::MAX as u32) as i32;
            Some(env.call_boolean(
                obj,
                m,
                &[jvalue::from(album_id), jvalue::from(uri.object()), jvalue::from(size), jvalue::from(path.object())],
            ))
        })
        .unwrap_or(false)
    }

    fn log(&self, text: &str) {
        log(text);
    }

    /// Konrul's provider's `request` method, through KompozR's `ContentResolver` (blocks up to Konrul's 25 s: called
    /// from a worker, never the UI thread).
    fn konrul_call(&self, line: &str) -> Option<String> {
        use kompoz::lifecycle::BundleGetters as _;
        use kompoz::prelude::ContentResolver;
        let text = super::konrul_provider::request(line, |authority, line| {
            let answer = ContentResolver::default().try_call_authority(authority, "request", Some(line), None)?;
            Ok(answer.and_then(|b| b.get_string("response")))
        });
        if text.is_none() {
            log("konrul: no answer");
        }
        text
    }

    fn music_dir(&self) -> Option<PathBuf> {
        self.path_call(c"musicDir")
    }

    fn scan_files(&self, paths: &[String]) {
        if paths.is_empty() {
            return;
        }
        self.call(c"scanFiles", c"([B)V", |env, obj, m| {
            let bytes = env.new_bytes(paths.join("\n").as_bytes())?;
            env.call_void(obj, m, &[jvalue::from(bytes.object())]).then_some(())
        });
    }

    fn send_to_device(&self, uris: &[String], device: Option<&str>) {
        // (to the Konrul whose API answered, so asking and sending reach the same one)
        self.call(c"sendToDevice", c"([B[B[B)V", |env, obj, m| {
            let uris = env.new_bytes(uris.join("\n").as_bytes())?;
            let device = env.new_bytes(device.unwrap_or_default().as_bytes())?;
            let konrul = env.new_bytes(super::konrul_provider::package().as_bytes())?;
            env.call_void(obj, m, &[jvalue::from(uris.object()), jvalue::from(device.object()), jvalue::from(konrul.object())])
                .then_some(())
        });
    }

    fn set_shown(&self, shown: Option<Shown>) {
        let row = shown.map(|s| format!("{}\t{}\t{}", s.uri, s.mime, s.name.replace(['\t', '\n'], " "))).unwrap_or_default();
        self.call(c"setShown", c"([B)V", |env, obj, m| {
            let bytes = env.new_bytes(row.as_bytes())?;
            env.call_void(obj, m, &[jvalue::from(bytes.object())]).then_some(())
        });
    }

    fn playlists(&self) -> Vec<PlaylistFile> {
        let files = self.text_call(c"playlists").map(|rows| playlists_from(&rows)).unwrap_or_default();
        log(&format!("playlists: {} files", files.len()));
        files
    }

    fn read_playlist(&self, id: &str) -> Option<Vec<u8>> {
        // (raw bytes: a list that isn't UTF-8 must reach the reader as it is; empty is the bridge's "none")
        self.call(c"readPlaylist", c"([B)[B", |env, obj, m| {
            let uri = env.new_bytes(id.as_bytes())?;
            env.bytes(env.call_object(obj, m, &[jvalue::from(uri.object())])?.object())
        })
        .filter(|b| !b.is_empty())
    }

    fn write_playlist(&self, id: Option<&str>, name: &str, text: &str) -> Written {
        let args = [id.unwrap_or_default().as_bytes(), name.as_bytes(), text.as_bytes()];
        self.written_call("playlist", c"writePlaylist", c"([B[B[B)[B", &args)
    }

    fn rename_playlist(&self, id: &str, name: &str) -> Written {
        self.written_call("playlist", c"renamePlaylist", c"([B[B)[B", &[id.as_bytes(), name.as_bytes()])
    }

    fn trash_playlist(&self, id: &str) -> Written {
        self.written_call("playlist", c"trashPlaylist", c"([B)[B", &[id.as_bytes()])
    }

    fn read_image(&self, path: &str) -> Option<Vec<u8>> {
        // (empty is the bridge's "none": no picture, or one Tını can't read)
        self.call(c"readImage", c"([B)[B", |env, obj, m| {
            let path = env.new_bytes(path.as_bytes())?;
            env.bytes(env.call_object(obj, m, &[jvalue::from(path.object())])?.object())
        })
        .filter(|b| !b.is_empty())
    }

    fn save_image(&self, path: &str, jpeg: &[u8]) -> Written {
        self.written_call("picture", c"saveImage", c"([B[B)[B", &[path.as_bytes(), jpeg])
    }

    fn rename_image(&self, from: &str, to: &str) -> Written {
        self.written_call("picture", c"renameImage", c"([B[B)[B", &[from.as_bytes(), to.as_bytes()])
    }

    fn trash_image(&self, path: &str) -> Written {
        self.written_call("picture", c"trashImage", c"([B)[B", &[path.as_bytes()])
    }

    fn pick_image(&self) {
        let side = crate::picker::side().min(i32::MAX as u32) as i32;
        self.call(c"pickImage", c"(I)V", |env, obj, m| env.call_void(obj, m, &[jvalue::from(side)]).then_some(()));
    }

    fn ask_consent(&self, id: &str, trash: bool) {
        self.call(c"askConsent", c"([BZ)V", |env, obj, m| {
            let uri = env.new_bytes(id.as_bytes())?;
            env.call_void(obj, m, &[jvalue::from(uri.object()), jvalue::from(trash)]).then_some(())
        });
    }

    fn open_track(&self, uri: &str, write: bool) -> Option<TrackFile> {
        let fd = self.call(c"openTrack", c"([BZ)I", |env, obj, m| {
            let uri = env.new_bytes(uri.as_bytes())?;
            env.call_int(obj, m, &[jvalue::from(uri.object()), jvalue::from(write)])
        });
        match fd {
            Some(fd) if fd >= 0 => Some(TrackFile::Fd(fd)),
            _ => {
                log(if write { "tags: a track didn't open to write" } else { "tags: a track didn't open" });
                None
            }
        }
    }

    fn ask_tags_consent(&self, uris: &[String]) {
        let asked = self.call(c"askTagsConsent", c"([B)V", |env, obj, m| {
            let bytes = env.new_bytes(uris.join("\n").as_bytes())?;
            env.call_void(obj, m, &[jvalue::from(bytes.object())]).then_some(())
        });
        if asked.is_none() {
            log("tags: the consent couldn't be asked");
            crate::tags::consent_failed();
        }
    }

    fn rescan(&self, uris: &[String]) {
        if uris.is_empty() {
            return;
        }
        self.call(c"rescan", c"([B)V", |env, obj, m| {
            let bytes = env.new_bytes(uris.join("\n").as_bytes())?;
            env.call_void(obj, m, &[jvalue::from(bytes.object())]).then_some(())
        });
    }

    fn ask(&self, id: u64, device: &str, question: &str, allow: &str, refuse: &str) {
        let id = id.min(i64::MAX as u64) as i64;
        let asked = self.call(c"ask", c"(J[B[B[B[B)V", |env, obj, m| {
            let texts = [device, question, allow, refuse].iter().map(|t| env.new_bytes(t.as_bytes())).collect::<Option<Vec<_>>>()?;
            let mut values = vec![jvalue::from(id)];
            values.extend(texts.iter().map(|t| jvalue::from(t.object())));
            env.call_void(obj, m, &values).then_some(())
        });
        if asked.is_none() {
            log("trust: the notification couldn't be shown");
        }
    }

    fn serve(&self, on: bool) {
        let told = self.call(c"serve", c"(Z)V", |env, obj, m| env.call_void(obj, m, &[jvalue::from(on)]).then_some(()));
        if told.is_none() {
            log("remote: the playback service couldn't be told");
        }
    }

    fn unask(&self, id: u64) {
        let id = id.min(i64::MAX as u64) as i64;
        self.call(c"unask", c"(J)V", |env, obj, m| env.call_void(obj, m, &[jvalue::from(id)]).then_some(()));
    }

    fn cache_dir(&self) -> PathBuf {
        self.path_call(c"cacheDir").unwrap_or_else(std::env::temp_dir)
    }

    fn data_dir(&self) -> PathBuf {
        self.path_call(c"filesDir").unwrap_or_else(|| self.cache_dir().join("data"))
    }
}

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: std::ffi::c_int, tag: *const std::ffi::c_char, text: *const std::ffi::c_char)
    -> std::ffi::c_int;
}

/// A line into logcat under the tag `tini` (info).
fn log(text: &str) {
    const INFO: std::ffi::c_int = 4;
    let Ok(text) = std::ffi::CString::new(text) else { return };
    // SAFETY: both strings are NUL-terminated and live through the call; liblog copies them.
    unsafe {
        __android_log_write(INFO, c"tini".as_ptr(), text.as_ptr());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativeInit(env: *mut JNIEnv, _: jclass, bridge: JObject) {
    // SAFETY: the env of this native call.
    let env = unsafe { Env::from_raw(env) };
    let (Some(vm), Some(object)) = (env.vm(), env.new_global(bridge)) else { return };
    let _ = ANDROID.set(Android { vm, object });
    // (settings read before the bridge came, from a temporary folder, read again; other devices' messages listened to
    // from now on, with a screen or without)
    crate::settings::bridge_ready();
    crate::remote::wake();
    super::library_changed();
}

/// A message from another device's Tını that Konrul's broadcast brought (AppMessageReceiver's, on the main thread;
/// Tını maybe started for it with no screen): the sender's device id, its app and the body (UTF-8, JSON text).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativeMessage(
    env: *mut JNIEnv,
    _: jclass,
    device: JObject,
    app: JObject,
    body: JObject,
) {
    // SAFETY: the env of this native call.
    let env = unsafe { Env::from_raw(env) };
    let (Some(device), Some(app), Some(body)) = (env.utf8(device), env.utf8(app), env.utf8(body)) else {
        log("relay: a broadcast unreadable");
        return;
    };
    crate::remote::incoming_broadcast(&device, &app, &body);
}

/// Another app's songs of another Konrul device to play (`PlayRemoteActivity`): the device's id, its paths (UTF-8,
/// NUL between them) and the one to start with. On the main thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativePlayRemote(
    env: *mut JNIEnv,
    _: jclass,
    device: JObject,
    paths: JObject,
    index: i32,
) {
    // SAFETY: the env of this native call.
    let env = unsafe { Env::from_raw(env) };
    let (Some(device), Some(paths)) = (env.utf8(device), env.utf8(paths)) else {
        log("open: a request unreadable");
        return;
    };
    let paths = paths.split('\0').map(str::to_string).collect();
    match crate::open_remote::RemoteOpen::new(&device, paths, usize::try_from(index).unwrap_or(0)) {
        Some(open) => crate::open_remote::request(open),
        None => log("open: a request without a device or a path"),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativeLibraryChanged(_: *mut JNIEnv, _: jclass) {
    super::library_changed();
}

/// Konrul answered a send (the activity's result): the transfer's id, or its error code (UTF-8 bytes, empty for none).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativeSent(env: *mut JNIEnv, _: jclass, transfer_id: JObject, error: JObject) {
    // SAFETY: the env of this native call.
    let env = unsafe { Env::from_raw(env) };
    let text = |array: JObject| env.utf8(array).filter(|t| !t.is_empty());
    crate::ui::send::sent(text(transfer_id), text(error));
}

/// The user's answer to the system's consent dialog (the activity's result, on the main thread as `nativeSent`'s).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativeConsent(_: *mut JNIEnv, _: jclass, granted: u8) {
    crate::playlists::consented(granted != 0);
}

/// The photo picker's answer (the activity's result, on the main thread as `nativeConsent`'s): the picture as a
/// JPEG; empty when cancelled, or (`failed`) when the picture couldn't be read or the picker didn't open.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativePicked(env: *mut JNIEnv, _: jclass, jpeg: JObject, failed: u8) {
    use crate::picker::Picked;
    // SAFETY: the env of this native call.
    let env = unsafe { Env::from_raw(env) };
    crate::picker::picked(match env.bytes(jpeg).filter(|b| !b.is_empty()) {
        Some(jpeg) => Picked::Jpeg(jpeg),
        None if failed != 0 => Picked::Failed,
        None => Picked::Cancelled,
    });
}

/// The user's answer to the consent for a tags save (the activity's result, or at once when every file is Tını's
/// own; on the main thread as `nativeConsent`'s).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativeTagsConsent(_: *mut JNIEnv, _: jclass, granted: u8) {
    crate::tags::consented(granted != 0);
}

/// The consent asked for a tags save will never be answered (its dialog went with the finishing activity): the save
/// is let go silently (on the main thread).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativeTagsConsentLost(_: *mut JNIEnv, _: jclass) {
    crate::tags::consent_lost();
}

/// The consent for a tags save couldn't be asked (the system's dialog didn't start): told as a failure (on the
/// main thread).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativeTagsConsentFailed(_: *mut JNIEnv, _: jclass) {
    crate::tags::consent_failed();
}

/// Whether the activity is in front (its onResume, its onPause; on the main thread).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativeInFront(_: *mut JNIEnv, _: jclass, front: u8) {
    crate::remote::trust::set_in_front(front != 0);
}

/// A button of a question's notification (QuestionAnswerReceiver's, on the main thread): whether `device` (UTF-8, as
/// the notification carried it with the question's id) may control Tını.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_plyg_tini_TiniBridge_nativeAnswered(env: *mut JNIEnv, _: jclass, id: i64, device: JObject, allow: u8) {
    // SAFETY: the env of this native call.
    let env = unsafe { Env::from_raw(env) };
    let (Ok(id), Some(device)) = (u64::try_from(id), env.utf8(device).filter(|d| !d.is_empty())) else { return };
    crate::remote::trust::answered(id, &device, allow != 0);
}
