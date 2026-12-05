use std::f32::consts::PI;

const FL: usize = 400;
const FS: usize = 160;
const NFFT: usize = 512;
const NB: usize = 80;
const PAD: usize = (FL - FS) / 2;

pub struct Fbank {
    win: Vec<f32>,
    mel: Vec<(usize, Vec<f32>)>,
    cos: Vec<f32>,
    sin: Vec<f32>,
    rev: Vec<usize>,
    buf: Vec<f32>,
    started: bool,
    pub out: Vec<f32>,
}

fn melf(f: f64) -> f64 {
    1127.0 * (1.0 + f / 700.0).ln()
}

impl Fbank {
    pub fn new() -> Self {
        let win = (0..FL)
            .map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (FL as f64 - 1.0)).cos()).powf(0.85) as f32)
            .collect();
        let (lo, hi) = (20.0f64, 8000.0f64 - 400.0);
        let (ml, mh) = (melf(lo), melf(hi));
        let dm = (mh - ml) / (NB as f64 + 1.0);
        let bw = 16000.0 / NFFT as f64;
        let mut mel = Vec::with_capacity(NB);
        for b in 0..NB {
            let l = ml + b as f64 * dm;
            let c = ml + (b as f64 + 1.0) * dm;
            let r = ml + (b as f64 + 2.0) * dm;
            let mut first = usize::MAX;
            let mut w: Vec<f32> = Vec::new();
            for i in 0..NFFT / 2 {
                let m = melf(bw * i as f64);
                if m > l && m < r {
                    if first == usize::MAX {
                        first = i;
                    }
                    w.push(if m <= c { ((m - l) / (c - l)) as f32 } else { ((r - m) / (r - c)) as f32 });
                }
            }
            mel.push((if first == usize::MAX { 0 } else { first }, w));
        }
        let cos = (0..NFFT / 2).map(|k| (2.0 * PI * k as f32 / NFFT as f32).cos()).collect();
        let sin = (0..NFFT / 2).map(|k| -(2.0 * PI * k as f32 / NFFT as f32).sin()).collect();
        let bits = NFFT.trailing_zeros();
        let rev = (0..NFFT).map(|i| i.reverse_bits() >> (usize::BITS - bits)).collect();
        Fbank { win, mel, cos, sin, rev, buf: Vec::new(), started: false, out: Vec::new() }
    }

    pub fn reset(&mut self) {
        self.buf.clear();
        self.started = false;
        self.out.clear();
    }

    pub fn frames(&self) -> usize {
        self.out.len() / NB
    }

    pub fn push(&mut self, pcm: &[f32]) {
        self.buf.extend(pcm.iter().map(|x| x * 32768.0));
        if !self.started {
            if self.buf.len() < PAD {
                return;
            }
            let pad: Vec<f32> = self.buf[..PAD].iter().rev().cloned().collect();
            self.buf.splice(0..0, pad);
            self.started = true;
        }
        let mut off = 0;
        let mut re = [0f32; NFFT];
        let mut im = [0f32; NFFT];
        while self.buf.len() - off >= FL {
            self.frame(&self.buf[off..off + FL], &mut re, &mut im);
            off += FS;
            let mut p = [0f32; NFFT / 2];
            for i in 0..NFFT / 2 {
                p[i] = re[i] * re[i] + im[i] * im[i];
            }
            for (first, w) in &self.mel {
                let mut e = 0f32;
                for (k, wt) in w.iter().enumerate() {
                    e += wt * p[first + k];
                }
                self.out.push(e.max(1.1920929e-7).ln());
            }
        }
        self.buf.drain(..off);
    }

    fn frame(&self, x: &[f32], re: &mut [f32; NFFT], im: &mut [f32; NFFT]) {
        let mean = x.iter().sum::<f32>() / FL as f32;
        let mut y = [0f32; FL];
        for i in 0..FL {
            y[i] = x[i] - mean;
        }
        for i in (1..FL).rev() {
            y[i] -= 0.97 * y[i - 1];
        }
        y[0] -= 0.97 * y[0];
        for i in 0..NFFT {
            let j = self.rev[i];
            re[j] = if i < FL { y[i] * self.win[i] } else { 0.0 };
            im[j] = 0.0;
        }
        let mut len = 2;
        while len <= NFFT {
            let half = len / 2;
            let step = NFFT / len;
            let mut s = 0;
            while s < NFFT {
                for k in 0..half {
                    let (c, sn) = (self.cos[k * step], self.sin[k * step]);
                    let (a, b) = (s + k, s + k + half);
                    let tr = re[b] * c - im[b] * sn;
                    let ti = re[b] * sn + im[b] * c;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
                s += len;
            }
            len <<= 1;
        }
    }

    pub fn take(&mut self, from: usize, n: usize) -> Vec<f32> {
        self.out[from * NB..(from + n) * NB].to_vec()
    }

    pub fn trim(&mut self, upto: usize) {
        self.out.drain(..upto * NB);
    }
}
