//! JNI bridge between the Android app and maarse-host.
//!
//! The app starts the host in a service that runs in its own process
//! (`:host`), so the host's `process::exit` on a fatal error ends only that
//! process, and stopping the node is ending the process. The UI talks to the
//! host like the web client does: the companion protocol over WebSocket on
//! 127.0.0.1, with the access key (`--require-key`).

use jni::JNIEnv;
use jni::objects::{JClass, JObjectArray, JString};
use jni::sys::jboolean;

/// `HostService.runHost(String[] args, boolean server)`: runs the host with
/// these arguments. Never returns.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_maarse_app_HostService_runHost(
    mut env: JNIEnv,
    _class: JClass,
    args: JObjectArray,
    server: jboolean,
) {
    let mut argv = Vec::new();
    let n = env.get_array_length(&args).unwrap_or(0);
    for i in 0..n {
        let Ok(obj) = env.get_object_array_element(&args, i) else { continue };
        let s: JString = obj.into();
        if let Ok(v) = env.get_string(&s) {
            argv.push(String::from(v));
        }
    }
    log::to_logcat();
    maarse_host::set_server_mode(server != 0);
    // The phone app's own node (not the server mode) is a client unless its owner chooses another role.
    maarse_host::set_phone_mode(server == 0);
    maarse_host::run(argv);
}

/// `Voice.encode(short[] pcm, int mode)`: 8 kHz PCM to a Codec2 voice
/// message (`maarse_voice`, the same format as the web client's).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_maarse_app_Voice_encode<'a>(
    env: JNIEnv<'a>,
    _class: JClass,
    pcm: jni::objects::JShortArray,
    mode: jni::sys::jint,
) -> jni::sys::jbyteArray {
    let n = env.get_array_length(&pcm).unwrap_or(0) as usize;
    let mut buf = vec![0i16; n];
    if env.get_short_array_region(&pcm, 0, &mut buf).is_err() {
        return std::ptr::null_mut();
    }
    let Some(out) = maarse_voice::encode(&buf, mode as u8) else { return std::ptr::null_mut() };
    env.byte_array_from_slice(&out).map(|a| a.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// `Voice.decode(byte[] message)`: a Codec2 voice message to 8 kHz PCM.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_maarse_app_Voice_decode<'a>(
    env: JNIEnv<'a>,
    _class: JClass,
    data: jni::objects::JByteArray,
) -> jni::sys::jshortArray {
    let Ok(bytes) = env.convert_byte_array(&data) else { return std::ptr::null_mut() };
    let Some(pcm) = maarse_voice::decode(&bytes) else { return std::ptr::null_mut() };
    let Ok(arr) = env.new_short_array(pcm.len() as i32) else { return std::ptr::null_mut() };
    if env.set_short_array_region(&arr, 0, &pcm).is_err() {
        return std::ptr::null_mut();
    }
    arr.into_raw()
}

/// `Games.nativeCall(String store, String request)`: one request against the
/// app's saved games (`maarse_hostrules::games`). Returns the response and,
/// if the games changed, the new store on a second line.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_maarse_app_Games_nativeCall<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    store: JString<'a>,
    request: JString<'a>,
) -> jni::sys::jstring {
    let Ok(store) = env.get_string(&store).map(String::from) else { return std::ptr::null_mut() };
    let Ok(request) = env.get_string(&request).map(String::from) else { return std::ptr::null_mut() };
    let (save, mut out) = maarse_host::games_call(&store, &request);
    // Both are compact JSON, so neither holds a line break.
    if let Some(s) = save {
        out.push('\n');
        out.push_str(&s);
    }
    env.new_string(out).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// `Games.nativeWordList(String lang, String text)`: loads the word list of a language
/// (one word per line) for the word game. Returns the number of words, or -1.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_maarse_app_Games_nativeWordList<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    lang: JString<'a>,
    text: JString<'a>,
) -> jni::sys::jint {
    let Ok(lang) = env.get_string(&lang).map(String::from) else { return -1 };
    let Ok(text) = env.get_string(&text).map(String::from) else { return -1 };
    maarse_host::set_word_list(&lang, &text).map(|n| n as i32).unwrap_or(-1)
}

/// `Games.nativeWordListGz(String lang, byte[] gzip)`: the same for a gzipped list (the lists
/// that ship in the app's assets); unpacked by the same code the host uses for its own copy.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_maarse_app_Games_nativeWordListGz<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    lang: JString<'a>,
    data: jni::objects::JByteArray<'a>,
) -> jni::sys::jint {
    let Ok(lang) = env.get_string(&lang).map(String::from) else { return -1 };
    let Ok(bytes) = env.convert_byte_array(&data) else { return -1 };
    maarse_host::set_word_list_gz(&lang, &bytes).map(|n| n as i32).unwrap_or(-1)
}

#[cfg(target_os = "android")]
mod log {
    use std::ffi::CString;
    use std::io::{BufRead, BufReader};
    use std::os::fd::FromRawFd;

    unsafe extern "C" {
        fn __android_log_write(prio: i32, tag: *const libc::c_char, text: *const libc::c_char) -> i32;
    }

    /// Android throws stdout and stderr away; send them to logcat instead
    /// (tag "maarse-host"), so `adb logcat` shows what the host prints.
    pub fn to_logcat() {
        for (fd, prio) in [(1, 4 /* INFO */), (2, 6 /* ERROR */)] {
            let mut p = [0; 2];
            // SAFETY: plain POSIX calls on fds we own; the read end is handed
            // to a File that owns it from then on.
            let file = unsafe {
                if libc::pipe(p.as_mut_ptr()) != 0 || libc::dup2(p[1], fd) < 0 {
                    continue;
                }
                libc::close(p[1]);
                std::fs::File::from_raw_fd(p[0])
            };
            std::thread::spawn(move || {
                let tag = CString::new("maarse-host").unwrap();
                for line in BufReader::new(file).lines().map_while(Result::ok) {
                    if let Ok(t) = CString::new(line) {
                        // SAFETY: both pointers are valid C strings for the call.
                        unsafe { __android_log_write(prio, tag.as_ptr(), t.as_ptr()) };
                    }
                }
            });
        }
    }
}

#[cfg(not(target_os = "android"))]
mod log {
    pub fn to_logcat() {}
}
