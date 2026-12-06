use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::Tensor;
use serde::Deserialize;
use std::collections::HashMap;

fn e<E: std::fmt::Display>(x: E) -> anyhow::Error {
    anyhow::anyhow!("{x}")
}

pub fn init_ort() {
    static O: std::sync::Once = std::sync::Once::new();
    O.call_once(|| {
        if std::env::var_os("ORT_DYLIB_PATH").is_none() {
            std::env::set_var("ORT_DYLIB_PATH", "libonnxruntime_mt.so");
        }
    });
}

#[derive(Deserialize)]
struct Vocab {
    pieces: Vec<String>,
    scores: Vec<f32>,
    unk: i64,
    eos: i64,
    pad: i64,
    start: i64,
    #[serde(default)]
    prefix: String,
}

pub struct Mt {
    enc: Session,
    dec: Session,
    v: Vocab,
    map: HashMap<String, (i64, f32)>,
    maxlen: usize,
}

impl Mt {
    pub fn new(enc: &str, dec: &str, vocab: &str, threads: usize) -> anyhow::Result<Self> {
        init_ort();
        let v: Vocab = serde_json::from_str(&std::fs::read_to_string(vocab)?)?;
        let mk = |p: &str| -> anyhow::Result<Session> {
            Session::builder()
                .map_err(e)?
                .with_optimization_level(GraphOptimizationLevel::Level3)
                .map_err(e)?
                .with_intra_threads(threads)
                .map_err(e)?
                .commit_from_file(p)
                .map_err(e)
        };
        let mut map = HashMap::new();
        let mut maxlen = 1;
        for (i, p) in v.pieces.iter().enumerate() {
            if !p.is_empty() && v.scores[i] > -99.0 {
                maxlen = maxlen.max(p.chars().count());
                map.insert(p.clone(), (i as i64, v.scores[i]));
            }
        }
        Ok(Mt { enc: mk(enc)?, dec: mk(dec)?, v, map, maxlen })
    }

    pub fn encode(&self, text: &str) -> Vec<i64> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let norm: Vec<char> = format!("▁{}", words.join("▁")).chars().collect();
        let n = norm.len();
        let mut best = vec![f32::NEG_INFINITY; n + 1];
        let mut back = vec![(0usize, 0i64); n + 1];
        best[0] = 0.0;
        for i in 0..n {
            if best[i] == f32::NEG_INFINITY {
                continue;
            }
            let mut s = String::new();
            for j in i..n.min(i + self.maxlen) {
                s.push(norm[j]);
                if let Some(&(id, sc)) = self.map.get(&s) {
                    let c = best[i] + sc;
                    if c > best[j + 1] {
                        best[j + 1] = c;
                        back[j + 1] = (i, id);
                    }
                }
            }
            let c = best[i] - 20.0;
            if c > best[i + 1] {
                best[i + 1] = c;
                back[i + 1] = (i, self.v.unk);
            }
        }
        let mut ids = Vec::new();
        let mut k = n;
        while k > 0 {
            let (p, id) = back[k];
            ids.push(id);
            k = p;
        }
        ids.reverse();
        if !self.v.prefix.is_empty() {
            if let Some(&(id, _)) = self.map.get(&self.v.prefix) {
                ids.insert(0, id);
            }
        }
        ids.push(self.v.eos);
        ids
    }

    fn decode(&self, ids: &[i64]) -> String {
        ids.iter()
            .filter(|&&i| i != self.v.eos && i != self.v.pad && i != self.v.unk && i >= 0)
            .filter_map(|&i| self.v.pieces.get(i as usize))
            .map(|s| s.as_str())
            .collect::<String>()
            .replace('▁', " ")
            .trim()
            .to_string()
    }

    pub fn translate(&mut self, text: &str) -> anyhow::Result<String> {
        let ids = self.encode(text);
        let n = ids.len();
        if n <= 1 {
            return Ok(String::new());
        }
        let hidden: Vec<f32> = {
            let out = self
                .enc
                .run(ort::inputs![
                    "input_ids" => Tensor::from_array(([1usize, n], ids)).map_err(e)?,
                    "attention_mask" => Tensor::from_array(([1usize, n], vec![1i64; n])).map_err(e)?
                ])
                .map_err(e)?;
            let (_, d) = out["last_hidden_state"].try_extract_tensor::<f32>().map_err(e)?;
            d.to_vec()
        };
        let d = hidden.len() / n;
        let mut out_ids: Vec<i64> = vec![self.v.start];
        let max_new = (n * 2 + 10).min(128);
        for _ in 0..max_new {
            let l = out_ids.len();
            let next = {
                let out = self
                    .dec
                    .run(ort::inputs![
                        "input_ids" => Tensor::from_array(([1usize, l], out_ids.clone())).map_err(e)?,
                        "encoder_hidden_states" => Tensor::from_array(([1usize, n, d], hidden.clone())).map_err(e)?,
                        "encoder_attention_mask" => Tensor::from_array(([1usize, n], vec![1i64; n])).map_err(e)?
                    ])
                    .map_err(e)?;
                let (shape, lg) = out["logits"].try_extract_tensor::<f32>().map_err(e)?;
                let vs = shape[2] as usize;
                let row = &lg[(l - 1) * vs..l * vs];
                let mut bi = 0usize;
                let mut bv = f32::NEG_INFINITY;
                for (i, &x) in row.iter().enumerate() {
                    if i as i64 != self.v.pad && x > bv {
                        bv = x;
                        bi = i;
                    }
                }
                bi as i64
            };
            if next == self.v.eos {
                break;
            }
            out_ids.push(next);
        }
        Ok(self.decode(&out_ids[1..]))
    }
}
