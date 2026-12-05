use crate::fbank::Fbank;
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::tensor::TensorElementType;
use ort::value::Tensor;
use std::borrow::Cow;

fn e<E: std::fmt::Display>(x: E) -> anyhow::Error {
    anyhow::anyhow!("{x}")
}

pub fn init_ort() {
    static O: std::sync::Once = std::sync::Once::new();
    O.call_once(|| {
        if std::env::var_os("ORT_DYLIB_PATH").is_none() {
            std::env::set_var("ORT_DYLIB_PATH", "libonnxruntime.so");
        }
    });
}

enum St {
    F(Vec<i64>, Vec<f32>),
    I(Vec<i64>, Vec<i64>),
}

pub struct Res {
    pub text: String,
    pub breaks: Vec<usize>,
    pub words: usize,
}

pub struct Stt {
    enc: Session,
    dec: Session,
    joi: Session,
    names: Vec<String>,
    init: Vec<St>,
    st: Vec<St>,
    toks: Vec<String>,
    fb: Fbank,
    t: usize,
    shift: usize,
    ctx: usize,
    done: usize,
    ids: Vec<i64>,
    hist: Vec<i64>,
    dout: Vec<f32>,
    words: usize,
    breaks: Vec<usize>,
    run: usize,
    since: bool,
    pause: usize,
    upper: bool,
    gen: u64,
    cache_gen: u64,
    cache: String,
}

fn ctx_init(n: usize) -> Vec<i64> {
    let mut v = vec![-1i64; n];
    v[n - 1] = 0;
    v
}

fn load(p: &str, th: usize) -> anyhow::Result<Session> {
    Session::builder()
        .map_err(e)?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(e)?
        .with_intra_threads(th)
        .map_err(e)?
        .with_inter_threads(1)
        .map_err(e)?
        .commit_from_file(p)
        .map_err(e)
}

fn meta_i(s: &Session, k: &str) -> Option<usize> {
    s.metadata().ok()?.custom(k).ok()??.trim().parse().ok()
}

impl Stt {
    pub fn new(dir: &str, threads: usize) -> anyhow::Result<Self> {
        init_ort();
        let j = |n: &str| format!("{dir}/{n}");
        let enc = load(&j("stt_encoder.onnx"), threads.max(1))?;
        let dec = load(&j("stt_decoder.onnx"), 1)?;
        let joi = load(&j("stt_joiner.onnx"), 1)?;
        let mut toks: Vec<String> = Vec::new();
        for l in std::fs::read_to_string(j("stt_tokens.txt"))?.lines() {
            if let Some((p, i)) = l.rsplit_once(' ') {
                if let Ok(i) = i.trim().parse::<usize>() {
                    if toks.len() <= i {
                        toks.resize(i + 1, String::new());
                    }
                    toks[i] = p.to_string();
                }
            }
        }
        let mut names = Vec::new();
        let mut init = Vec::new();
        let mut t = 0usize;
        for (k, inp) in enc.inputs.iter().enumerate() {
            let shape = inp.input_type.tensor_shape().ok_or_else(|| anyhow::anyhow!("encoder input {} is not a tensor", inp.name))?;
            let dims: Vec<i64> = shape.iter().map(|&d| if d <= 0 { 1 } else { d }).collect();
            if k == 0 {
                if dims.len() != 3 {
                    anyhow::bail!("unexpected encoder x rank {}", dims.len());
                }
                t = dims[1] as usize;
                continue;
            }
            let n: usize = dims.iter().product::<i64>() as usize;
            let ty = inp.input_type.tensor_type();
            names.push(inp.name.clone());
            init.push(match ty {
                Some(TensorElementType::Int64) => St::I(dims, vec![0i64; n]),
                Some(TensorElementType::Float32) => St::F(dims, vec![0f32; n]),
                other => anyhow::bail!("unsupported state type {:?} for {}", other, inp.name),
            });
        }
        let shift = meta_i(&enc, "decode_chunk_len").unwrap_or(t.saturating_sub(13)).max(1);
        let ctx = meta_i(&dec, "context_size").unwrap_or(2).max(1);
        let upper = !toks.iter().any(|p| p.chars().any(|c| c.is_lowercase()));
        let st = init.iter().map(|s| match s {
            St::F(d, v) => St::F(d.clone(), v.clone()),
            St::I(d, v) => St::I(d.clone(), v.clone()),
        }).collect();
        let mut s = Stt {
            enc, dec, joi, names, init, st, toks, fb: Fbank::new(), t, shift, ctx, done: 0,
            ids: Vec::new(), hist: ctx_init(ctx), dout: Vec::new(), words: 0, breaks: Vec::new(),
            run: 0, since: false, pause: 10, upper, gen: 0, cache_gen: u64::MAX, cache: String::new(),
        };
        s.dout = s.decoder()?;
        s.warm();
        Ok(s)
    }

    fn warm(&mut self) {
        let z = vec![0f32; 16000];
        self.fb.push(&z);
        let _ = self.decode();
        self.reset();
    }

    pub fn reset(&mut self) {
        self.fb.reset();
        self.done = 0;
        self.st = self.init.iter().map(|s| match s {
            St::F(d, v) => St::F(d.clone(), v.clone()),
            St::I(d, v) => St::I(d.clone(), v.clone()),
        }).collect();
        self.ids.clear();
        self.hist = ctx_init(self.ctx);
        self.words = 0;
        self.breaks.clear();
        self.run = 0;
        self.since = false;
        self.gen += 1;
        if let Ok(d) = self.decoder() {
            self.dout = d;
        }
    }

    fn decoder(&mut self) -> anyhow::Result<Vec<f32>> {
        let y = self.hist.clone();
        let n = y.len();
        let out = self.dec.run(ort::inputs!["y" => Tensor::from_array(([1usize, n], y)).map_err(e)?]).map_err(e)?;
        let (_, d) = out[0].try_extract_tensor::<f32>().map_err(e)?;
        Ok(d.to_vec())
    }

    pub fn push(&mut self, pcm: &[f32]) {
        self.fb.push(pcm);
    }

    pub fn flush(&mut self) -> bool {
        let z = vec![0f32; 16000 * 2 / 3];
        self.fb.push(&z);
        self.decode()
    }

    pub fn decode(&mut self) -> bool {
        let mut changed = false;
        while self.fb.frames() >= self.done + self.t {
            match self.chunk() {
                Ok(c) => changed |= c,
                Err(_) => {
                    self.done += self.shift;
                    break;
                }
            }
            self.done += self.shift;
            if self.done >= 2000 {
                self.fb.trim(self.done);
                self.done = 0;
            }
        }
        changed
    }

    fn chunk(&mut self) -> anyhow::Result<bool> {
        let x = self.fb.take(self.done, self.t);
        let mut ins: Vec<(Cow<'static, str>, ort::session::SessionInputValue<'static>)> = Vec::with_capacity(self.st.len() + 1);
        ins.push((Cow::Borrowed("x"), Tensor::from_array(([1usize, self.t, 80usize], x)).map_err(e)?.into()));
        for (n, s) in self.names.iter().zip(self.st.iter_mut()) {
            let v: ort::session::SessionInputValue<'static> = match s {
                St::F(d, v) => Tensor::from_array((d.clone(), std::mem::take(v))).map_err(e)?.into(),
                St::I(d, v) => Tensor::from_array((d.clone(), std::mem::take(v))).map_err(e)?.into(),
            };
            ins.push((Cow::Owned(n.clone()), v));
        }
        let eo: Vec<f32>;
        let (tn, cd);
        {
            let out = self.enc.run(ins).map_err(e)?;
            for (n, s) in self.names.iter().zip(self.st.iter_mut()) {
                let o = &out[format!("new_{n}").as_str()];
                match s {
                    St::F(d, v) => {
                        let (sh, data) = o.try_extract_tensor::<f32>().map_err(e)?;
                        *d = sh.iter().cloned().collect();
                        *v = data.to_vec();
                    }
                    St::I(d, v) => {
                        let (sh, data) = o.try_extract_tensor::<i64>().map_err(e)?;
                        *d = sh.iter().cloned().collect();
                        *v = data.to_vec();
                    }
                }
            }
            let (sh, data) = out["encoder_out"].try_extract_tensor::<f32>().map_err(e)?;
            tn = sh[1] as usize;
            cd = sh[2] as usize;
            eo = data.to_vec();
        }
        let ms = (self.shift * 10) / tn.max(1);
        self.pause = (420 / ms.max(1)).max(2);
        let mut changed = false;
        for f in 0..tn {
            let row = eo[f * cd..(f + 1) * cd].to_vec();
            let dd = self.dout.clone();
            let dl = dd.len();
            let lg = {
                let out = self
                    .joi
                    .run(ort::inputs![
                        "encoder_out" => Tensor::from_array(([1usize, cd], row)).map_err(e)?,
                        "decoder_out" => Tensor::from_array(([1usize, dl], dd)).map_err(e)?
                    ])
                    .map_err(e)?;
                let (_, l) = out[0].try_extract_tensor::<f32>().map_err(e)?;
                let mut bi = 0usize;
                let mut bv = f32::NEG_INFINITY;
                for (i, &v) in l.iter().enumerate() {
                    if v > bv {
                        bv = v;
                        bi = i;
                    }
                }
                bi
            };
            if lg != 0 && lg != 2 {
                self.ids.push(lg as i64);
                self.hist.remove(0);
                self.hist.push(lg as i64);
                self.dout = self.decoder()?;
                let p = self.toks.get(lg).map(|s| s.as_str()).unwrap_or("");
                if p.starts_with('▁') || self.words == 0 {
                    self.words += 1;
                }
                self.run = 0;
                self.since = true;
                changed = true;
            } else {
                self.run += 1;
                if self.since && self.run == self.pause {
                    self.since = false;
                    self.breaks.push(self.words);
                }
            }
        }
        if changed {
            self.gen += 1;
        }
        Ok(changed)
    }

    fn raw(&self) -> String {
        let mut s = String::new();
        for &i in &self.ids {
            if let Some(p) = self.toks.get(i as usize) {
                if p.starts_with('<') || p.starts_with('#') {
                    continue;
                }
                s.push_str(p);
            }
        }
        s.replace('▁', " ").trim().to_string()
    }

    pub fn result(&mut self, fin: bool) -> Res {
        if self.cache_gen != self.gen {
            self.cache = pretty(&self.raw(), self.upper, false);
            self.cache_gen = self.gen;
        }
        let mut text = self.cache.clone();
        if fin {
            text = pretty(&self.raw(), self.upper, true);
        }
        let words = text.split_whitespace().count();
        let breaks = self.breaks.iter().cloned().filter(|&b| b > 0 && b < words).collect();
        Res { text, breaks, words }
    }
}

pub fn pretty(s: &str, upper: bool, fin: bool) -> String {
    let t = s.trim();
    if t.is_empty() {
        return String::new();
    }
    let mut w: Vec<String> = t
        .split_whitespace()
        .map(|x| if upper { x.to_lowercase() } else { x.to_string() })
        .collect();
    if upper {
        for x in w.iter_mut() {
            if x == "i" {
                *x = "I".into();
            } else if let Some(r) = x.strip_prefix("i'") {
                *x = format!("I'{r}");
            }
        }
        if let Some(f) = w.first_mut() {
            let mut c = f.chars();
            if let Some(a) = c.next() {
                *f = a.to_uppercase().collect::<String>() + c.as_str();
            }
        }
    }
    let mut r = w.join(" ");
    if fin && !r.ends_with(|c: char| ".?!…".contains(c)) {
        r.push('.');
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(p: &str) -> Vec<f32> {
        std::fs::read(p).unwrap().chunks(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
    }

    #[test]
    fn pretty_cases() {
        assert_eq!(pretty("I THINK I'M HERE", true, true), "I think I'm here.");
        assert_eq!(pretty("hello World", false, false), "hello World");
    }

    #[test]
    #[ignore]
    fn fbank_dump() {
        let x = raw(&std::env::var("RTRS_RAW").unwrap());
        let mut f = Fbank::new();
        for c in x.chunks(640) {
            f.push(c);
        }
        let b: Vec<u8> = f.out.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(std::env::var("RTRS_OUT").unwrap(), b).unwrap();
    }

    #[test]
    #[ignore]
    fn decode_wav() {
        let x = raw(&std::env::var("RTRS_RAW").unwrap());
        let mut s = Stt::new(&std::env::var("RTRS_STT_DIR").unwrap(), 2).unwrap();
        let t0 = std::time::Instant::now();
        let mut first = None;
        for c in x.chunks(640) {
            s.push(c);
            if s.decode() && first.is_none() {
                first = Some(t0.elapsed());
            }
        }
        s.flush();
        let r = s.result(true);
        println!("TEXT: {}\nBREAKS: {:?} words {}\nwall {:?} for {:.2}s audio", r.text, r.breaks, r.words, t0.elapsed(), x.len() as f32 / 16000.0);
    }
}
