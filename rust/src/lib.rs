mod engine;
mod mt;
mod tr;

use engine::{Cfg, Engine};
use jni::objects::{JClass, JObject, JString};
use jni::sys::{jboolean, jint, jlong};
use jni::JNIEnv;

fn s(env: &mut JNIEnv, j: &JString) -> String {
    env.get_string(j).map(String::from).unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_app_dynisland_Native_nativeInit(
    mut env: JNIEnv,
    _c: JClass,
    e: JString,
    d: JString,
    v: JString,
    threads: jint,
    l: JObject,
) -> jlong {
    let cfg = Cfg { enc: s(&mut env, &e), dec: s(&mut env, &d), vocab: s(&mut env, &v), threads: threads.clamp(1, 2) as usize };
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
pub extern "system" fn Java_app_dynisland_Native_nativeText(mut env: JNIEnv, _c: JClass, h: jlong, uid: jlong, text: JString, fin: jboolean) {
    if h == 0 {
        return;
    }
    let t = s(&mut env, &text);
    unsafe { &*(h as *const Engine) }.text(&mut env, uid as u64, &t, fin != 0);
}

#[no_mangle]
pub extern "system" fn Java_app_dynisland_Native_nativeSetTranslate(_e: JNIEnv, _c: JClass, h: jlong, t: jboolean) {
    if h != 0 {
        unsafe { &*(h as *const Engine) }.set_translate(t != 0);
    }
}

#[no_mangle]
pub extern "system" fn Java_app_dynisland_Native_nativeStop(_e: JNIEnv, _c: JClass, h: jlong) {
    if h != 0 {
        drop(unsafe { Box::from_raw(h as *mut Engine) });
    }
}
