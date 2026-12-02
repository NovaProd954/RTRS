use crate::{mt::Mt, resample::Resampler, ring::Ring, stt::Stt};
use jni::objects::{GlobalRef, JValue};
use jni::{JNIEnv, JavaVM};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use webrtc_vad::{SampleRate, Vad, VadMode};

pub struct Shared {
    pub ring: Ring,
    pub run: AtomicBool,
    pub paused: AtomicBool,
    pub translate: AtomicBool,
}

pub struct Cfg {
    pub whisper: String,
    pub enc: String,
    pub dec: String,
    pub vocab: String,
    pub rate: u32,
    pub threads: i32,
}

pub struct Engine {
    pub sh: Arc<Shared>,
    th: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn start(cfg: Cfg, vm: JavaVM, l: GlobalRef) -> Engine {
        let sh = Arc::new(Shared {
            ring: Ring::new(20),
            run: AtomicBool::new(true),
            paused: AtomicBool::new(false),
            translate: AtomicBool::new(true),
        });
        let s2 = sh.clone();
        let th = thread::spawn(move || worker(cfg, s2, vm, l));
        Engine { sh, th: Some(th) }
    }

    pub fn stop(&mut self) {
        self.sh.run.store(false, Relaxed);
        if let Some(t) = self.th.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn emit(env: &mut JNIEnv, l: &GlobalRef, en: &str, fil: &str, fin: bool) {
    let _ = env.with_local_frame::<_, (), jni::errors::Error>(8, |env| {
        let a = env.new_string(en)?;
        let b = env.new_string(fil)?;
        env.call_method(
            l,
            "onSubtitle",
            "(Ljava/lang/String;Ljava/lang/String;Z)V",
            &[JValue::Object(&a), JValue::Object(&b), JValue::Bool(fin as u8)],
        )?;
        Ok(())
    });
    let _ = env.exception_clear();
}

fn status(env: &mut JNIEnv, l: &GlobalRef, s: &str) {
    let _ = env.with_local_frame::<_, (), jni::errors::Error>(8, |env| {
        let a = env.new_string(s)?;
        env.call_method(l, "onStatus", "(Ljava/lang/String;)V", &[JValue::Object(&a)])?;
        Ok(())
    });
    let _ = env.exception_clear();
}

fn worker(cfg: Cfg, sh: Arc<Shared>, vm: JavaVM, l: GlobalRef) {
    let mut env = match vm.attach_current_thread() {
        Ok(e) => e,
        Err(_) => return,
    };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&cfg, &sh, &mut env, &l)));
    if r.is_err() {
        status(&mut env, &l, "error: engine crashed");
    }
}

fn proc(stt: &mut Stt, mt: &mut Mt, audio: &[f32], tr: bool) -> (String, String) {
    let en = stt.run(audio);
    if en.is_empty() {
        return (en, String::new());
    }
    let fil = if tr { mt.translate(&en).unwrap_or_default() } else { String::new() };
    (en, fil)
}

fn run(cfg: &Cfg, sh: &Shared, env: &mut JNIEnv, l: &GlobalRef) {
    status(env, l, "loading");
    let mut stt = match Stt::new(&cfg.whisper, cfg.threads) {
        Ok(s) => s,
        Err(e) => {
            status(env, l, &format!("error: stt {e}"));
            return;
        }
    };
    let mut mt = match Mt::new(&cfg.enc, &cfg.dec, &cfg.vocab, ((cfg.threads / 2).max(1)) as usize) {
        Ok(m) => m,
        Err(e) => {
            status(env, l, &format!("error: mt {e}"));
            return;
        }
    };
    let mut sink = Vec::new();
    sh.ring.pop(&mut sink);
    status(env, l, "ready");

    const FR: usize = 480;
    let mut rs = Resampler::new(cfg.rate, 16000);
    let mut vad = Vad::new_with_rate_and_mode(SampleRate::Rate16kHz, VadMode::Aggressive);
    let mut raw: Vec<f32> = Vec::new();
    let mut m16: Vec<f32> = Vec::new();
    let mut pre: Vec<f32> = Vec::new();
    let mut utt: Vec<f32> = Vec::new();
    let mut inspeech = false;
    let mut run_v = 0u32;
    let mut sil = 0u32;
    let mut voiced = 0u32;
    let mut since = 0u32;
    let mut last = String::new();

    while sh.run.load(Relaxed) {
        raw.clear();
        sh.ring.pop(&mut raw);
        if sh.paused.load(Relaxed) {
            inspeech = false;
            utt.clear();
            pre.clear();
            m16.clear();
            run_v = 0;
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        if raw.is_empty() {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        let lag_ok = raw.len() < (cfg.rate as usize) * 2;
        if cfg.rate == 16000 {
            m16.extend_from_slice(&raw);
        } else {
            rs.process(&raw, &mut m16);
        }
        let mut off = 0;
        while m16.len() - off >= FR {
            let fr = &m16[off..off + FR];
            off += FR;
            let pcm: Vec<i16> = fr.iter().map(|x| (x * 32767.0).clamp(-32768.0, 32767.0) as i16).collect();
            let v = vad.is_voice_segment(&pcm).unwrap_or(false);
            if !inspeech {
                pre.extend_from_slice(fr);
                if pre.len() > FR * 8 {
                    let d = pre.len() - FR * 8;
                    pre.drain(..d);
                }
                run_v = if v { run_v + 1 } else { 0 };
                if run_v >= 2 {
                    inspeech = true;
                    utt.clear();
                    utt.extend_from_slice(&pre);
                    sil = 0;
                    voiced = run_v;
                    since = 0;
                    run_v = 0;
                    last.clear();
                }
            } else {
                utt.extend_from_slice(fr);
                since += 1;
                if v {
                    sil = 0;
                    voiced += 1;
                } else {
                    sil += 1;
                }
                let end = sil >= 17 || utt.len() >= 16000 * 14;
                if end {
                    if voiced >= 6 {
                        let cut = (sil as usize).saturating_sub(4) * FR;
                        utt.truncate(utt.len().saturating_sub(cut));
                        let (en, fil) = proc(&mut stt, &mut mt, &utt, sh.translate.load(Relaxed));
                        if !en.is_empty() {
                            emit(env, l, &en, &fil, true);
                        } else if !last.is_empty() {
                            emit(env, l, "", "", true);
                        }
                    }
                    inspeech = false;
                    utt.clear();
                    pre.clear();
                    last.clear();
                } else if since >= 33 && v && lag_ok && voiced >= 6 {
                    since = 0;
                    let (en, fil) = proc(&mut stt, &mut mt, &utt, sh.translate.load(Relaxed));
                    if !en.is_empty() {
                        emit(env, l, &en, &fil, false);
                        last = en;
                    }
                }
            }
        }
        m16.drain(..off);
    }
}
