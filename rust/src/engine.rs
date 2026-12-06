use crate::{mt::Mt, tr::Tr};
use jni::objects::{GlobalRef, JValue};
use jni::{JNIEnv, JavaVM};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub struct Cfg {
    pub enc: String,
    pub dec: String,
    pub vocab: String,
    pub threads: usize,
}

struct Job {
    uid: u64,
    en: String,
    fin: bool,
}

struct Slot {
    jobs: VecDeque<Job>,
    quit: bool,
}

struct Pub {
    uid: u64,
    en: String,
    fil: String,
    fin: bool,
    last_sub: Instant,
    sent_w: usize,
}

struct Hub {
    translate: AtomicBool,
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
    hub: Arc<Hub>,
    th: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn start(cfg: Cfg, vm: JavaVM, l: GlobalRef) -> Engine {
        let hub = Arc::new(Hub {
            translate: AtomicBool::new(true),
            slot: Mutex::new(Slot { jobs: VecDeque::new(), quit: false }),
            cv: Condvar::new(),
            p: Mutex::new(Pub { uid: 0, en: String::new(), fil: String::new(), fin: false, last_sub: Instant::now(), sent_w: 0 }),
            vm,
            l,
        });
        let h = hub.clone();
        let th = thread::spawn(move || mt_worker(h, cfg));
        Engine { hub, th: Some(th) }
    }

    pub fn set_translate(&self, t: bool) {
        self.hub.translate.store(t, Relaxed);
    }

    pub fn text(&self, env: &mut JNIEnv, uid: u64, en: &str, fin: bool) {
        let en = en.trim();
        if en.is_empty() {
            return;
        }
        let h = &*self.hub;
        let words = en.split_whitespace().count();
        let go = {
            let mut p = lk(&h.p);
            if p.uid != uid {
                p.uid = uid;
                p.fil.clear();
                p.sent_w = 0;
                p.last_sub = Instant::now();
            }
            p.en = en.to_string();
            p.fin = fin;
            emit(env, &h.l, &p.en, &p.fil, fin, uid);
            if !h.translate.load(Relaxed) {
                false
            } else if fin {
                true
            } else {
                let now = Instant::now();
                let closed = en.ends_with(|c: char| ".?!".contains(c));
                let due = now.duration_since(p.last_sub) >= Duration::from_millis(650) || words >= p.sent_w + 3 || (closed && words > p.sent_w);
                if due && words > p.sent_w {
                    p.last_sub = now;
                    p.sent_w = words;
                    true
                } else {
                    false
                }
            }
        };
        if go {
            submit(h, Job { uid, en: en.to_string(), fin });
        }
    }

    pub fn stop(&mut self) {
        lk(&self.hub.slot).quit = true;
        self.hub.cv.notify_all();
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

fn submit(h: &Hub, job: Job) {
    {
        let mut g = lk(&h.slot);
        g.jobs.retain(|j| j.fin && j.uid != job.uid);
        g.jobs.push_back(job);
        while g.jobs.len() > 6 {
            g.jobs.pop_front();
        }
    }
    h.cv.notify_one();
}

fn mt_worker(h: Arc<Hub>, cfg: Cfg) {
    let mut env = match h.vm.attach_current_thread() {
        Ok(e) => e,
        Err(_) => return,
    };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut mt = match Mt::new(&cfg.enc, &cfg.dec, &cfg.vocab, cfg.threads) {
            Ok(m) => m,
            Err(e) => {
                status(&mut env, &h.l, &format!("error: translator {e}"));
                return;
            }
        };
        let mut tr = Tr::new(|s: &str| mt.translate(s).unwrap_or_default());
        loop {
            let job = {
                let mut g = lk(&h.slot);
                loop {
                    if g.quit {
                        return;
                    }
                    if let Some(j) = g.jobs.pop_front() {
                        break j;
                    }
                    g = h.cv.wait(g).unwrap_or_else(|e| e.into_inner());
                }
            };
            if !h.translate.load(Relaxed) {
                continue;
            }
            let fil = tr.translate(&job.en, &[], job.fin);
            pub_fil(&h, &mut env, &job, fil);
        }
    }));
    if r.is_err() {
        status(&mut env, &h.l, "error: translator crashed");
    }
}
