//! Android's side: TiniBridge (android/…/TiniBridge.kt) called through KompozR's JNI binding. The bridge object is
//! kept as a global reference from `nativeInit`; calls come from the UI thread or the workers (attached).

#![allow(unsafe_code)]

use super::{Bridge, Permission, Shown};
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
}

impl Bridge for Android {
    fn query_audio(&self) -> Vec<tini_library::Track> {
        let tracks = self.text_call(c"queryAudio").map(|rows| tini_library::tracks_from_rows(&rows)).unwrap_or_default();
        log(&format!("library: {} tracks", tracks.len()));
        tracks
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

    fn konrul_call(&self, line: &str) -> Option<String> {
        let text = self
            .call(c"konrulCall", c"([B)[B", |env, obj, m| {
                let bytes = env.new_bytes(line.as_bytes())?;
                env.utf8(env.call_object(obj, m, &[jvalue::from(bytes.object())])?.object())
            })
            .filter(|t| !t.is_empty());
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
        self.call(c"sendToDevice", c"([B[B)V", |env, obj, m| {
            let uris = env.new_bytes(uris.join("\n").as_bytes())?;
            let device = env.new_bytes(device.unwrap_or_default().as_bytes())?;
            env.call_void(obj, m, &[jvalue::from(uris.object()), jvalue::from(device.object())]).then_some(())
        });
    }

    fn set_shown(&self, shown: Option<Shown>) {
        let row = shown.map(|s| format!("{}\t{}\t{}", s.uri, s.mime, s.name.replace(['\t', '\n'], " "))).unwrap_or_default();
        self.call(c"setShown", c"([B)V", |env, obj, m| {
            let bytes = env.new_bytes(row.as_bytes())?;
            env.call_void(obj, m, &[jvalue::from(bytes.object())]).then_some(())
        });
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
    super::library_changed();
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
