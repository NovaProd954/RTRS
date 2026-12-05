mod engine;
mod fbank;
mod mt;
mod resample;
mod ring;
mod stt;
mod tr;

use engine::{Cfg, Engine};
use jni::objects::{JClass, JObject, JShortArray, JString};
use jni::sys::{jboolean, jint, jlong};
use jni::JNIEnv;
use std::sync::atomic::Ordering::Relaxed;

fn s(env: &mut JNIEnv, j: &JString) -> String {
    env.get_string(j).map(String::from).unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_app_dynisland_Native_nativeInit(
    mut env: JNIEnv,
    _c: JClass,
    w: JString,
    e: JString,
    d: JString,
    v: JString,
    rate: jint,
    threads: jint,
    l: JObject,
) -> jlong {
    let cfg = Cfg {
        stt: s(&mut env, &w),
        enc: s(&mut env, &e),
        dec: s(&mut env, &d),
        vocab: s(&mut env, &v),
        rate: rate.max(8000) as u32,
        threads: threads.max(1),
    };
    let vm = match env.get_java_vm() {
        Ok(v) => v,
        Err(_) => return 0,
    };
    let g = match env.new_global_ref(&l) {
        Ok(g) => g,
        Err(_) => return 0,
    };
    Box::into_raw(Box::new(Engine::start(cfg, vm, g))) as jlong
}

#[no_mangle]
pub extern "system" fn Java_app_dynisland_Native_nativePush(
    env: JNIEnv,
    _c: JClass,
    h: jlong,
    pcm: JShortArray,
    n: jint,
    ch: jint,
) {
    if h == 0 || n <= 0 {
        return;
    }
    let eng = unsafe { &*(h as *const Engine) };
    let mut b = vec![0i16; n as usize];
    if env.get_short_array_region(&pcm, 0, &mut b).is_err() {
        return;
    }
    let ch = ch.max(1) as usize;
    let m: Vec<f32> = b
        .chunks(ch)
        .map(|f| f.iter().map(|&x| x as f32).sum::<f32>() / (ch as f32 * 32768.0))
        .collect();
    eng.sh.ring.push(&m);
}

#[no_mangle]
pub extern "system" fn Java_app_dynisland_Native_nativeSetPaused(_e: JNIEnv, _c: JClass, h: jlong, p: jboolean) {
    if h != 0 {
        unsafe { &*(h as *const Engine) }.sh.paused.store(p != 0, Relaxed);
    }
}

#[no_mangle]
pub extern "system" fn Java_app_dynisland_Native_nativeSetTranslate(_e: JNIEnv, _c: JClass, h: jlong, t: jboolean) {
    if h != 0 {
        unsafe { &*(h as *const Engine) }.sh.translate.store(t != 0, Relaxed);
    }
}

#[no_mangle]
pub extern "system" fn Java_app_dynisland_Native_nativeStop(_e: JNIEnv, _c: JClass, h: jlong) {
    if h != 0 {
        drop(unsafe { Box::from_raw(h as *mut Engine) });
    }
}
