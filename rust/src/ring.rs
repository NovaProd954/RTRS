use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

pub struct Ring {
    buf: Box<[AtomicU32]>,
    mask: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
}

impl Ring {
    pub fn new(pow2: u32) -> Self {
        let n = 1usize << pow2;
        Ring {
            buf: (0..n).map(|_| AtomicU32::new(0)).collect(),
            mask: n - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    pub fn push(&self, data: &[f32]) -> usize {
        let h = self.head.load(Ordering::Relaxed);
        let t = self.tail.load(Ordering::Acquire);
        let free = self.buf.len() - h.wrapping_sub(t);
        let n = data.len().min(free);
        for i in 0..n {
            self.buf[(h.wrapping_add(i)) & self.mask].store(data[i].to_bits(), Ordering::Relaxed);
        }
        self.head.store(h.wrapping_add(n), Ordering::Release);
        n
    }

    pub fn pop(&self, out: &mut Vec<f32>) {
        let t = self.tail.load(Ordering::Relaxed);
        let h = self.head.load(Ordering::Acquire);
        let n = h.wrapping_sub(t);
        out.reserve(n);
        for i in 0..n {
            out.push(f32::from_bits(self.buf[(t.wrapping_add(i)) & self.mask].load(Ordering::Relaxed)));
        }
        self.tail.store(t.wrapping_add(n), Ordering::Release);
    }
}
