use crate::{mt::Mt, resample::Resampler, ring::Ring, stt::Stt, tr::Tr};
use jni::objects::{GlobalRef, JValue};
use jni::{JNIEnv, JavaVM};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use webrtc_vad::{SampleRate, Vad, VadMode};

pub struct Shared {
    pub ring: Ring,
    pub run: AtomicBool,
    pub paused: AtomicBool,
    pub translate: AtomicBool,
}

pub struct Cfg {
    pub stt: String,
    pub enc: String,
    pub dec: String,
    pub vocab: String,
    pub rate: u32,
    pub threads: i32,
}

struct Job {
    uid: u64,
    en: String,
    breaks: Vec<usize>,
    fin: bool,
}

struct Slot {
    job: Option<Job>,
    quit: bool,
}

struct Pub {
    uid: u64,
    en: String,
    fil: String,
    fin: bool,
}

struct Hub {
    sh: Arc<Shared>,
    slot: Mutex<Slot>,
    cv: Condvar,
    p: Mutex<Pub>,
    vm: JavaVM,
    l: GlobalRef,
}

fn lk<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Engine {
    pub sh: Arc<Shared>,
    hub: Arc<Hub>,
    th: Vec<JoinHandle<()>>,
}

impl Engine {
    pub fn start(cfg: Cfg, vm: JavaVM, l: GlobalRef) -> Engine {
        crate::stt::init_ort();
        let sh = Arc::new(Shared {
            ring: Ring::new(20),
            run: AtomicBool::new(true),
            paused: AtomicBool::new(false),
            translate: AtomicBool::new(true),
        });
        let hub = Arc::new(Hub {
            sh: sh.clone(),
            slot: Mutex::new(Slot { job: None, quit: false }),
            cv: Condvar::new(),
            p: Mutex::new(Pub { uid: 0, en: String::new(), fil: String::new(), fin: false }),
            vm,
            l,
        });
        let (tx, rx) = channel::<Result<(), String>>();
        let (h1, c1) = (hub.clone(), (cfg.enc.clone(), cfg.dec.clone(), cfg.vocab.clone(), ((cfg.threads / 2).max(1)) as usize));
        let t1 = thread::spawn(move || mt_worker(h1, c1, tx));
        let h2 = hub.clone();
        let t2 = thread::spawn(move || worker(cfg, h2, rx));
        Engine { sh, hub, th: vec![t1, t2] }
    }

    pub fn stop(&mut self) {
        self.sh.run.store(false, Relaxed);
        lk(&self.hub.slot).quit = true;
        self.hub.cv.notify_all();
        for t in self.th.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn emit(env: &mut JNIEnv, l: &GlobalRef, en: &str, fil: &str, fin: bool, uid: u64) {
    let _ = env.with_local_frame::<_, (), jni::errors::Error>(8, |env| {
        let a = env.new_string(en)?;
        let b = env.new_string(fil)?;
        env.call_method(
            l,
            "onSubtitle",
            "(Ljava/lang/String;Ljava/lang/String;ZJ)V",
            &[JValue::Object(&a), JValue::Object(&b), JValue::Bool(fin as u8), JValue::Long(uid as i64)],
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

fn pub_en(h: &Hub, env: &mut JNIEnv, uid: u64, en: &str, fin: bool) {
    let mut p = lk(&h.p);
    if p.uid != uid {
        p.uid = uid;
        p.fil.clear();
    }
    p.en = en.to_string();
    p.fin = fin;
    emit(env, &h.l, &p.en, &p.fil, fin, uid);
}

fn pub_fil(h: &Hub, env: &mut JNIEnv, j: &Job, fil: String) {
    let mut p = lk(&h.p);
    if j.fin {
        if p.uid == j.uid {
            p.fil = fil.clone();
        }
        emit(env, &h.l, &j.en, &fil, true, j.uid);
    } else if p.uid == j.uid && !p.fin && p.fil != fil {
        p.fil = fil;
        emit(env, &h.l, &p.en, &p.fil, false, j.uid);
    }
}

fn mt_worker(h: Arc<Hub>, c: (String, String, String, usize), tx: Sender<Result<(), String>>) {
    let mut env = match h.vm.attach_current_thread() {
        Ok(e) => e,
        Err(_) => {
            let _ = tx.send(Err("jni attach".into()));
            return;
        }
    };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut mt = match Mt::new(&c.0, &c.1, &c.2, c.3) {
            Ok(m) => m,
            Err(e) => {
                let _ = tx.send(Err(format!("{e}")));
                return;
            }
        };
        let _ = tx.send(Ok(()));
        let mut tr = Tr::new(|s: &str| mt.translate(s).unwrap_or_default());
        loop {
            let job = {
                let mut g = lk(&h.slot);
                loop {
                    if g.quit {
                        return;
                    }
                    if let Some(j) = g.job.take() {
                        break j;
                    }
                    g = h.cv.wait(g).unwrap_or_else(|e| e.into_inner());
                }
            };
            if !h.sh.translate.load(Relaxed) {
                continue;
            }
            let fil = tr.translate(&job.en, &job.breaks, job.fin);
            pub_fil(&h, &mut env, &job, fil);
        }
    }));
    if r.is_err() {
        status(&mut env, &h.l, "error: translator crashed");
    }
}

fn worker(cfg: Cfg, h: Arc<Hub>, rx: std::sync::mpsc::Receiver<Result<(), String>>) {
    let mut env = match h.vm.attach_current_thread() {
        Ok(e) => e,
        Err(_) => return,
    };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&cfg, &h, &mut env, rx)));
    if r.is_err() {
        status(&mut env, &h.l, "error: engine crashed");
    }
}

fn submit(h: &Hub, uid: u64, en: &str, breaks: &[usize], fin: bool) {
    lk(&h.slot).job = Some(Job { uid, en: en.to_string(), breaks: breaks.to_vec(), fin });
    h.cv.notify_one();
}

fn run(cfg: &Cfg, h: &Hub, env: &mut JNIEnv, rx: std::sync::mpsc::Receiver<Result<(), String>>) {
    let sh = &*h.sh;
    let l = &h.l;
    status(env, l, "loading");
    let mut stt = match Stt::new(&cfg.stt, (cfg.threads - 1).max(2) as usize) {
        Ok(s) => s,
        Err(e) => {
            status(env, l, &format!("error: stt {e}"));
            return;
        }
    };
    match rx.recv() {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            status(env, l, &format!("error: mt {e}"));
            return;
        }
        Err(_) => {
            status(env, l, "error: mt thread died");
            return;
        }
    }
    let mut sink = Vec::new();
    sh.ring.pop(&mut sink);
    status(env, l, "ready");

    const FR: usize = 480;
    let mut rs = Resampler::new(cfg.rate, 16000);
    let mut vad = Vad::new_with_rate_and_mode(SampleRate::Rate16kHz, VadMode::Aggressive);
    let mut raw: Vec<f32> = Vec::new();
    let mut m16: Vec<f32> = Vec::new();
    let mut pre: Vec<f32> = Vec::new();
    let mut inspeech = false;
    let mut run_v = 0u32;
    let mut sil = 0u32;
    let mut voiced = 0u32;
    let mut ulen = 0u32;
    let mut uid = 0u64;
    let mut cur = String::new();
    let mut cur_br: Vec<usize> = Vec::new();
    let mut cur_w = 0usize;
    let mut sent_w = 0usize;
    let mut last_sub = Instant::now();
    let mut dirty = false;

    while sh.run.load(Relaxed) {
        raw.clear();
        sh.ring.pop(&mut raw);
        if sh.paused.load(Relaxed) {
            if inspeech {
                stt.reset();
            }
            inspeech = false;
            pre.clear();
            m16.clear();
            run_v = 0;
            dirty = false;
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        if raw.is_empty() {
            thread::sleep(Duration::from_millis(8));
        } else {
            if cfg.rate == 16000 {
                m16.extend_from_slice(&raw);
            } else {
                rs.process(&raw, &mut m16);
            }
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
                    stt.reset();
                    stt.push(&pre);
                    pre.clear();
                    sil = 0;
                    voiced = run_v;
                    ulen = 0;
                    run_v = 0;
                    uid += 1;
                    cur.clear();
                    cur_br.clear();
                    cur_w = 0;
                    sent_w = 0;
                    dirty = false;
                    last_sub = Instant::now();
                }
            } else {
                stt.push(fr);
                ulen += 1;
                if v {
                    sil = 0;
                    voiced += 1;
                } else {
                    sil += 1;
                }
                if sil >= 17 || ulen >= 1000 {
                    stt.decode();
                    stt.flush();
                    let r = stt.result(true);
                    if voiced >= 5 && !r.text.is_empty() {
                        pub_en(h, env, uid, &r.text, true);
                        if sh.translate.load(Relaxed) {
                            submit(h, uid, &r.text, &r.breaks, true);
                        }
                    }
                    inspeech = false;
                    pre.clear();
                    stt.reset();
                    dirty = false;
                }
            }
        }
        m16.drain(..off);
        if inspeech {
            if stt.decode() && voiced >= 5 {
                let r = stt.result(false);
                if !r.text.is_empty() {
                    cur = r.text;
                    cur_br = r.breaks;
                    cur_w = r.words;
                    pub_en(h, env, uid, &cur, false);
                    dirty = true;
                }
            }
            if dirty && sh.translate.load(Relaxed) {
                let now = Instant::now();
                let closed = cur.ends_with(|c: char| ".?!".contains(c)) || cur_br.last() == Some(&cur_w);
                let due = now.duration_since(last_sub) >= Duration::from_millis(650) || cur_w >= sent_w + 3 || (closed && cur_w > sent_w);
                if due && cur_w > sent_w {
                    submit(h, uid, &cur, &cur_br, false);
                    last_sub = now;
                    sent_w = cur_w;
                    dirty = false;
                }
            }
        }
    }
}
