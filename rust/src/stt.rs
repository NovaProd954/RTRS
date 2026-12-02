use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

pub struct Stt {
    state: WhisperState,
    threads: i32,
}

fn clean(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        return String::new();
    }
    let b = (t.starts_with('[') && t.ends_with(']')) || (t.starts_with('(') && t.ends_with(')'));
    let m = t.chars().all(|c| c == '♪' || c == ' ' || c == '-' || c == '.');
    if b || m {
        String::new()
    } else {
        t.to_string()
    }
}

impl Stt {
    pub fn new(path: &str, threads: i32) -> anyhow::Result<Self> {
        let ctx = WhisperContext::new_with_params(path, WhisperContextParameters::default())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let state = ctx.create_state().map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(Stt { state, threads })
    }

    pub fn run(&mut self, audio: &[f32]) -> String {
        let peak = audio.iter().fold(0f32, |m, x| m.max(x.abs()));
        let buf: Vec<f32>;
        let a: &[f32] = if peak > 1e-4 && peak < 0.5 {
            let g = (0.8 / peak).min(8.0);
            buf = audio.iter().map(|x| x * g).collect();
            &buf
        } else {
            audio
        };
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_n_threads(self.threads);
        p.set_language(Some("en"));
        p.set_translate(false);
        p.set_print_special(false);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);
        p.set_no_context(true);
        p.set_single_segment(true);
        p.set_temperature(0.0);
        p.set_audio_ctx(((a.len() / 320) + 100).min(1500) as i32);
        if self.state.full(p, a).is_err() {
            return String::new();
        }
        let n = self.state.full_n_segments().unwrap_or(0);
        let mut s = String::new();
        for i in 0..n {
            if let Ok(t) = self.state.full_get_segment_text(i) {
                s.push_str(&t);
            }
        }
        clean(&s)
    }
}
