use std::f64::consts::PI;

pub struct Resampler {
    step: f64,
    pos: f64,
    hist: Vec<f32>,
    cutoff: f64,
    n: isize,
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

impl Resampler {
    pub fn new(inr: u32, outr: u32) -> Self {
        let step = inr as f64 / outr as f64;
        Resampler { step, pos: 0.0, hist: Vec::new(), cutoff: (1.0 / step).min(1.0) * 0.97, n: 16 }
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.hist.extend_from_slice(input);
        let n = self.n;
        loop {
            let c = self.pos.floor() as isize;
            if c + n >= self.hist.len() as isize {
                break;
            }
            let mut acc = 0f64;
            for k in (c - n + 1)..=(c + n) {
                if k < 0 {
                    continue;
                }
                let x = self.pos - k as f64;
                let w = 0.5 + 0.5 * (PI * x / n as f64).cos();
                acc += self.hist[k as usize] as f64 * self.cutoff * sinc(x * self.cutoff) * w;
            }
            out.push(acc as f32);
            self.pos += self.step;
        }
        let drop = (self.pos.floor() as isize - n).max(0) as usize;
        self.hist.drain(..drop);
        self.pos -= drop as f64;
    }
}
