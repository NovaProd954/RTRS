use std::collections::{HashMap, VecDeque};

pub struct Tr<F: FnMut(&str) -> String> {
    f: F,
    map: HashMap<String, String>,
    ord: VecDeque<String>,
    pub calls: usize,
}

fn term(c: char) -> bool {
    matches!(c, '.' | '?' | '!' | '…')
}

pub fn clauses(text: &str, breaks: &[usize], fin: bool) -> Vec<(String, bool)> {
    let w: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    for (i, x) in w.iter().enumerate() {
        cur.push(x);
        let last = x.chars().last();
        let end = last.map(term).unwrap_or(false)
            || breaks.contains(&(i + 1))
            || (cur.len() >= 16 && matches!(last, Some(',') | Some(';')))
            || cur.len() >= 26;
        if end {
            out.push((cur.join(" "), true));
            cur.clear();
        }
    }
    if !cur.is_empty() {
        out.push((cur.join(" "), fin));
    }
    out
}

impl<F: FnMut(&str) -> String> Tr<F> {
    pub fn new(f: F) -> Self {
        Tr { f, map: HashMap::new(), ord: VecDeque::new(), calls: 0 }
    }

    fn one(&mut self, c: &str) -> String {
        let (core, tail) = match c.char_indices().rev().find(|(_, ch)| !term(*ch)) {
            Some((i, ch)) => c.split_at(i + ch.len_utf8()),
            None => (c, ""),
        };
        let core = core.trim();
        if core.is_empty() {
            return String::new();
        }
        let mut r = if let Some(v) = self.map.get(core) {
            v.clone()
        } else {
            self.calls += 1;
            let v = (self.f)(core);
            self.map.insert(core.to_string(), v.clone());
            self.ord.push_back(core.to_string());
            while self.ord.len() > 400 {
                if let Some(o) = self.ord.pop_front() {
                    self.map.remove(&o);
                }
            }
            v
        };
        if !tail.is_empty() && !r.is_empty() && !r.ends_with(term) {
            r.push_str(tail);
        }
        r
    }

    pub fn translate(&mut self, text: &str, breaks: &[usize], fin: bool) -> String {
        let cl = clauses(text, breaks, fin);
        let mut parts: Vec<String> = Vec::new();
        for (c, _) in cl {
            let t = self.one(&c);
            if !t.is_empty() {
                parts.push(t);
            }
        }
        parts.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_and_clauses() {
        let mut t = Tr::new(|s: &str| format!("<{s}>"));
        assert_eq!(t.translate("Hello there my friend", &[], false), "<Hello there my friend>");
        assert_eq!(t.calls, 1);
        let b = t.translate("Hello there my friend. How are you", &[], false);
        assert_eq!(b, "<Hello there my friend>. <How are you>");
        assert_eq!(t.calls, 2);
        let c = t.translate("Hello there my friend. How are you?", &[], true);
        assert_eq!(c, "<Hello there my friend>. <How are you>?");
        assert_eq!(t.calls, 2);
    }

    #[test]
    fn breaks_and_final_reuse() {
        let mut t = Tr::new(|s: &str| s.to_uppercase());
        let live = t.translate("we went to the store and then", &[6], false);
        assert_eq!(live, "WE WENT TO THE STORE AND THEN");
        let c0 = t.calls;
        let fin = t.translate("we went to the store and then home.", &[6], true);
        assert_eq!(t.calls, c0 + 1);
        assert_eq!(fin, "WE WENT TO THE STORE AND THEN HOME.");
    }
}
