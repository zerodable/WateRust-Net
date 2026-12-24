use std::path::PathBuf;
use std::sync::OnceLock;

static ANDROID_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

#[cfg(target_os = "android")]
static ANDROID_JNI: OnceLock<(usize, usize)> = OnceLock::new();

#[cfg(target_os = "android")]
pub fn set_android_jni(vm_ptr: *mut std::ffi::c_void, activity_ptr: *mut std::ffi::c_void) {
    let _ = ANDROID_JNI.set((vm_ptr as usize, activity_ptr as usize));
}

#[cfg(target_os = "android")]
pub fn set_android_data_dir(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = ANDROID_DATA_DIR.set(dir);
}

/// Returns a writable app temporary/cache directory on both Desktop and Android.
pub fn app_temp_dir() -> PathBuf {
    if let Some(dir) = ANDROID_DATA_DIR.get() {
        let tmp = dir.join("cache");
        let _ = std::fs::create_dir_all(&tmp);
        return tmp;
    }
    std::env::temp_dir()
}

/// Flush a staging file written by Rust into the Android SAF `content://` URI chosen by the user.
/// No-op on Desktop.
pub fn commit_saved_file(path: &str) {
    #[cfg(not(target_os = "android"))]
    {
        let _ = path;
    }
    #[cfg(target_os = "android")]
    {
        let Some(&(vm_u, act_u)) = ANDROID_JNI.get() else { return };
        // SAFETY: vm_u and act_u come from AndroidApp::vm_as_ptr() / activity_as_ptr() and stay valid for the Activity lifetime.
        let Ok(vm) = (unsafe { jni::JavaVM::from_raw(vm_u as *mut jni::sys::JavaVM) }) else { return };
        let Ok(mut env) = vm.attach_current_thread() else { return };
        let act = unsafe { jni::objects::JObject::from_raw(act_u as jni::sys::jobject) };
        if let Ok(jpath) = env.new_string(path) {
            let _ = env.call_method(
                &act,
                "commitExportFile",
                "(Ljava/lang/String;)Z",
                &[jni::objects::JValue::Object(&jpath)],
            );
        }
        std::mem::forget(act);
    }
}

#[cfg(target_os = "android")]
fn android_pick_files_jni(allow_multiple: bool) -> Option<Vec<PathBuf>> {
    let &(vm_u, act_u) = ANDROID_JNI.get()?;
    // SAFETY: vm_u and act_u come from AndroidApp and stay valid for the Activity lifetime.
    let vm = unsafe { jni::JavaVM::from_raw(vm_u as *mut jni::sys::JavaVM) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let act = unsafe { jni::objects::JObject::from_raw(act_u as jni::sys::jobject) };
    let res = env.call_method(
        &act,
        "pickFileSync",
        "(Z)Ljava/lang/String;",
        &[jni::objects::JValue::Bool(if allow_multiple { 1 } else { 0 })],
    );
    std::mem::forget(act);
    let obj = res.ok()?.l().ok()?;
    if obj.is_null() {
        return None;
    }
    let jstr = jni::objects::JString::from(obj);
    let s: String = env.get_string(&jstr).ok()?.into();
    let paths: Vec<PathBuf> = s
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect();
    if paths.is_empty() { None } else { Some(paths) }
}

#[cfg(target_os = "android")]
fn android_create_file_jni(suggested_name: &str, mime: &str) -> Option<PathBuf> {
    let &(vm_u, act_u) = ANDROID_JNI.get()?;
    // SAFETY: vm_u and act_u come from AndroidApp and stay valid for the Activity lifetime.
    let vm = unsafe { jni::JavaVM::from_raw(vm_u as *mut jni::sys::JavaVM) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let act = unsafe { jni::objects::JObject::from_raw(act_u as jni::sys::jobject) };
    let jname = env.new_string(suggested_name).ok()?;
    let jmime = env.new_string(mime).ok()?;
    let res = env.call_method(
        &act,
        "createFileSync",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        &[
            jni::objects::JValue::Object(&jname),
            jni::objects::JValue::Object(&jmime),
        ],
    );
    std::mem::forget(act);
    let obj = res.ok()?.l().ok()?;
    if obj.is_null() {
        return None;
    }
    let jstr = jni::objects::JString::from(obj);
    let s: String = env.get_string(&jstr).ok()?.into();
    let trimmed = s.trim();
    if trimmed.is_empty() { None } else { Some(PathBuf::from(trimmed)) }
}

/// Cross-platform drop-in replacement for `rfd::FileDialog`.
/// Delegates 1:1 to `rfd::FileDialog` on Desktop, and uses native Android SAF via JNI on Android.
pub struct FileDialog {
    #[cfg(not(target_os = "android"))]
    inner: rfd::FileDialog,
    #[cfg(target_os = "android")]
    file_name: String,
    #[cfg(target_os = "android")]
    mime: String,
}

impl FileDialog {
    pub fn new() -> Self {
        #[cfg(not(target_os = "android"))]
        {
            Self {
                inner: rfd::FileDialog::new(),
            }
        }
        #[cfg(target_os = "android")]
        {
            Self {
                file_name: "waterust_output.epj".to_string(),
                mime: "application/octet-stream".to_string(),
            }
        }
    }

    #[allow(unused_mut)]
    pub fn set_title(mut self, title: impl Into<String>) -> Self {
        #[cfg(not(target_os = "android"))]
        {
            self.inner = self.inner.set_title(title);
        }
        #[cfg(target_os = "android")]
        {
            let _ = title.into();
        }
        self
    }

    pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
        #[cfg(not(target_os = "android"))]
        {
            self.inner = self.inner.set_file_name(name);
        }
        #[cfg(target_os = "android")]
        {
            self.file_name = name.into();
        }
        self
    }

    pub fn add_filter(mut self, name: impl Into<String>, extensions: &[impl ToString]) -> Self {
        #[cfg(not(target_os = "android"))]
        {
            self.inner = self.inner.add_filter(name, extensions);
        }
        #[cfg(target_os = "android")]
        {
            let _ = name.into();
            if let Some(first) = extensions.first() {
                let ext = first.to_string().to_lowercase();
                self.mime = match ext.as_str() {
                    "pdf" => "application/pdf",
                    "png" => "image/png",
                    "jpg" | "jpeg" => "image/jpeg",
                    "csv" => "text/csv",
                    "geojson" | "json" | "epj" => "application/json",
                    "inp" | "pat" | "txt" => "text/plain",
                    _ => "application/octet-stream",
                }
                .to_string();
            }
        }
        self
    }

    pub fn pick_file(self) -> Option<PathBuf> {
        #[cfg(not(target_os = "android"))]
        {
            self.inner.pick_file()
        }
        #[cfg(target_os = "android")]
        {
            android_pick_files_jni(false).and_then(|mut v| v.pop())
        }
    }

    pub fn pick_files(self) -> Option<Vec<PathBuf>> {
        #[cfg(not(target_os = "android"))]
        {
            self.inner.pick_files()
        }
        #[cfg(target_os = "android")]
        {
            android_pick_files_jni(true)
        }
    }

    pub fn save_file(self) -> Option<PathBuf> {
        #[cfg(not(target_os = "android"))]
        {
            self.inner.save_file()
        }
        #[cfg(target_os = "android")]
        {
            android_create_file_jni(&self.file_name, &self.mime)
        }
    }
}
