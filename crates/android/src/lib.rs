//! RemoteFerry viewer core for Android: JNI bindings over the C API of
//! `rf-mobile` (the same core the iOS app links).
//!
//! The Kotlin side is `com.remoteferry.android.core.NativeCore`. Its static
//! `external` functions map one to one onto `rf_start`, `rf_connect`, ...; the
//! core calls back into its static `onEvent(String)` and
//! `onFrame(String, byte[], int, boolean)` from background threads.

use jni::{
    objects::{GlobalRef, JClass, JStaticMethodID, JString, JValue},
    signature::{Primitive, ReturnType},
    sys::{jboolean, jint, jstring, JNI_VERSION_1_6},
    JNIEnv, JavaVM,
};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    sync::OnceLock,
};

struct Bridge {
    vm: JavaVM,
    class: GlobalRef,
    on_event: JStaticMethodID,
    on_frame: JStaticMethodID,
}

static BRIDGE: OnceLock<Bridge> = OnceLock::new();

const CLASS: &str = "com/remoteferry/android/core/NativeCore";

/// Run `f` with a JNI environment for the current (core) thread. Threads are
/// attached as daemons once and stay attached; each call gets its own local
/// frame so references never pile up on these long-lived threads.
fn with_env(f: impl FnOnce(&mut JNIEnv, &Bridge) -> jni::errors::Result<()>) {
    let Some(b) = BRIDGE.get() else { return };
    let Ok(mut env) = b.vm.attach_current_thread_as_daemon() else { return };
    let _ = env.with_local_frame(8, |env| -> jni::errors::Result<()> {
        let r = f(env, b);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        r
    });
}

extern "C" fn on_event(_ctx: *mut c_void, json: *const c_char) {
    if json.is_null() {
        return;
    }
    let text = unsafe { CStr::from_ptr(json) }.to_string_lossy();
    with_env(|env, b| {
        let s = env.new_string(text.as_ref())?;
        let class: &JClass = b.class.as_obj().into();
        unsafe {
            env.call_static_method_unchecked(class, b.on_event, ReturnType::Primitive(Primitive::Void), &[JValue::Object(&s).as_jni()])?;
        }
        Ok(())
    });
}

extern "C" fn on_frame(_ctx: *mut c_void, session: *const c_char, data: *const u8, len: usize, rtp_ts: u32, keyframe: u8) {
    if session.is_null() || data.is_null() {
        return;
    }
    let session = unsafe { CStr::from_ptr(session) }.to_string_lossy();
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    with_env(|env, b| {
        let s = env.new_string(session.as_ref())?;
        let arr = env.byte_array_from_slice(bytes)?;
        let class: &JClass = b.class.as_obj().into();
        unsafe {
            env.call_static_method_unchecked(
                class,
                b.on_frame,
                ReturnType::Primitive(Primitive::Void),
                &[
                    JValue::Object(&s).as_jni(),
                    JValue::Object(&arr).as_jni(),
                    JValue::Int(rtp_ts as i32).as_jni(),
                    JValue::Bool(keyframe as jboolean).as_jni(),
                ],
            )?;
        }
        Ok(())
    });
}

fn cstring(env: &mut JNIEnv, s: &JString) -> Option<CString> {
    if s.is_null() {
        return None;
    }
    let s: String = env.get_string(s).ok()?.into();
    CString::new(s).ok()
}

/// Cache the VM, the class and its callback methods (FindClass only sees app
/// classes from a thread that came from Java, so it happens here).
#[no_mangle]
pub extern "system" fn JNI_OnLoad(vm: JavaVM, _: *mut c_void) -> jint {
    let setup = {
        let Ok(mut env) = vm.get_env() else { return -1 };
        (|| -> jni::errors::Result<(GlobalRef, JStaticMethodID, JStaticMethodID)> {
            let class = env.find_class(CLASS)?;
            let on_event = env.get_static_method_id(&class, "onEvent", "(Ljava/lang/String;)V")?;
            let on_frame = env.get_static_method_id(&class, "onFrame", "(Ljava/lang/String;[BIZ)V")?;
            Ok((env.new_global_ref(class)?, on_event, on_frame))
        })()
    };
    let Ok((class, on_event, on_frame)) = setup else { return -1 };
    logcat::init();
    let _ = BRIDGE.set(Bridge { vm, class, on_event, on_frame });
    JNI_VERSION_1_6
}

/// The core logs with `tracing` to stderr, which Android drops: send it to
/// logcat instead (tag `RemoteFerry`). Installed before `rf_start`, whose own
/// subscriber then steps aside.
mod logcat {
    use std::{ffi::CString, io};

    #[cfg(target_os = "android")]
    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
    }

    pub struct Writer;

    impl io::Write for Writer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let line = String::from_utf8_lossy(buf);
            let line = line.trim_end();
            if let Ok(_text) = CString::new(line.replace('\0', "")) {
                #[cfg(target_os = "android")]
                unsafe {
                    __android_log_write(4, c"RemoteFerry".as_ptr(), _text.as_ptr());
                }
                #[cfg(not(target_os = "android"))]
                eprintln!("{line}");
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    pub fn init() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("info,webrtc=warn,webrtc_ice=warn"))
            .with_ansi(false)
            .without_time()
            .with_writer(|| Writer)
            .try_init();
    }
}

#[no_mangle]
pub extern "system" fn Java_com_remoteferry_android_core_NativeCore_nStart(
    mut env: JNIEnv,
    _: JClass,
    server: JString,
    data_dir: JString,
    device_name: JString,
) -> jint {
    let (Some(server), Some(dir), Some(name)) =
        (cstring(&mut env, &server), cstring(&mut env, &data_dir), cstring(&mut env, &device_name))
    else {
        return -1;
    };
    unsafe { rf_mobile::rf_start(server.as_ptr(), dir.as_ptr(), name.as_ptr(), on_event, on_frame, std::ptr::null_mut()) }
}

#[no_mangle]
pub extern "system" fn Java_com_remoteferry_android_core_NativeCore_nConnect(
    mut env: JNIEnv,
    _: JClass,
    id: JString,
    password: JString,
) -> jint {
    let (Some(id), Some(pw)) = (cstring(&mut env, &id), cstring(&mut env, &password)) else { return -1 };
    unsafe { rf_mobile::rf_connect(id.as_ptr(), pw.as_ptr()) }
}

#[no_mangle]
pub extern "system" fn Java_com_remoteferry_android_core_NativeCore_send(
    mut env: JNIEnv,
    _: JClass,
    session: JString,
    json: JString,
) {
    if let (Some(s), Some(j)) = (cstring(&mut env, &session), cstring(&mut env, &json)) {
        unsafe { rf_mobile::rf_send(s.as_ptr(), j.as_ptr()) }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_remoteferry_android_core_NativeCore_requestKeyframe(
    mut env: JNIEnv,
    _: JClass,
    session: JString,
) {
    if let Some(s) = cstring(&mut env, &session) {
        unsafe { rf_mobile::rf_request_keyframe(s.as_ptr()) }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_remoteferry_android_core_NativeCore_close(mut env: JNIEnv, _: JClass, session: JString) {
    if let Some(s) = cstring(&mut env, &session) {
        unsafe { rf_mobile::rf_close(s.as_ptr()) }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_remoteferry_android_core_NativeCore_nPresence(
    mut env: JNIEnv,
    _: JClass,
    ids: JString,
) -> jint {
    let Some(ids) = cstring(&mut env, &ids) else { return 0 };
    unsafe { rf_mobile::rf_presence(ids.as_ptr()) }
}

#[no_mangle]
pub extern "system" fn Java_com_remoteferry_android_core_NativeCore_nFormatId(
    mut env: JNIEnv,
    _: JClass,
    id: JString,
) -> jstring {
    let Some(id) = cstring(&mut env, &id) else { return std::ptr::null_mut() };
    unsafe {
        let p = rf_mobile::rf_format_id(id.as_ptr());
        if p.is_null() {
            return std::ptr::null_mut();
        }
        let text = CStr::from_ptr(p).to_string_lossy().into_owned();
        rf_mobile::rf_free_string(p);
        env.new_string(text).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
    }
}
