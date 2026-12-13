use std::alloc::{alloc_zeroed, handle_alloc_error, Layout};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use crate::types::*;

pub const NN_KING_BUCKETS: usize = 8;
pub const NN_FEATURES: usize = NN_KING_BUCKETS * 768;
pub const NN_HIDDEN: usize = 256;
pub const NN_OUT_BUCKETS: usize = 8;
pub const NN_QA: i32 = 255;
pub const NN_QB: i32 = 64;
pub const NN_SCALE: i32 = 400;
pub const NN_MAGIC: &[u8; 8] = b"AENNUE03";
pub const NN_FILE_SIZE: usize =
    8 + 2 * (NN_FEATURES * NN_HIDDEN + NN_HIDDEN + NN_OUT_BUCKETS * 2 * NN_HIDDEN)
        + 4 * NN_OUT_BUCKETS;

#[rustfmt::skip]
pub const KING_BUCKETS: [usize; 64] = [
    0, 0, 1, 2, 2, 1, 0, 0,
    3, 3, 4, 4, 4, 4, 3, 3,
    5, 5, 6, 6, 6, 6, 5, 5,
    5, 5, 6, 6, 6, 6, 5, 5,
    7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7,
];

#[repr(C, align(64))]
pub struct NnueNet {
    pub w0: [[i16; NN_HIDDEN]; NN_FEATURES],
    pub b0: [i16; NN_HIDDEN],
    pub w1: [[i16; 2 * NN_HIDDEN]; NN_OUT_BUCKETS],
    pub b1: [i32; NN_OUT_BUCKETS],
}

#[repr(C, align(64))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Accumulator {
    pub v: [[i16; NN_HIDDEN]; 2],
}

impl Default for Accumulator {
    fn default() -> Self {
        Self { v: [[0; NN_HIDDEN]; 2] }
    }
}

static NN_NET: RwLock<Option<Arc<NnueNet>>> = RwLock::new(None);
pub static OPT_USE_NNUE: AtomicBool = AtomicBool::new(true);

#[inline(always)]
pub fn king_state(persp: usize, ksq: usize) -> (usize, usize) {
    let oksq = if persp == WHITE { ksq } else { ksq ^ 56 };
    let bucket = KING_BUCKETS[oksq];
    let mirror = if (oksq & 7) >= 4 { 7 } else { 0 };
    (bucket, mirror)
}

#[inline(always)]
pub fn nn_index(persp: usize, ksq: usize, pc: u8, sq: usize) -> usize {
    let t = (pc & 7) as usize;
    let c = (pc >> 3) as usize;
    let enemy = (c != persp) as usize;
    let (bucket, mirror) = king_state(persp, ksq);
    let osq = (if persp == WHITE { sq } else { sq ^ 56 }) ^ mirror;
    bucket * 768 + (enemy * 6 + (t - 1)) * 64 + osq
}

#[inline(always)]
pub fn out_bucket(piece_count: usize) -> usize {
    (piece_count.saturating_sub(2) / 4).min(NN_OUT_BUCKETS - 1)
}

#[inline(always)]
pub fn get_net() -> Option<Arc<NnueNet>> {
    NN_NET.read().unwrap().clone()
}

#[inline(always)]
pub fn nnue_active() -> bool {
    OPT_USE_NNUE.load(Ordering::Relaxed) && NN_NET.read().unwrap().is_some()
}

impl Accumulator {
    #[inline(always)]
    pub fn init(&mut self, net: Option<&NnueNet>) {
        if let Some(n) = net {
            self.v[0] = n.b0;
            self.v[1] = n.b0;
        } else {
            self.v = [[0; NN_HIDDEN]; 2];
        }
    }

    #[inline(always)]
    pub fn add_persp(&mut self, net: &NnueNet, persp: usize, ksq: usize, pc: u8, sq: usize) {
        let w = &net.w0[nn_index(persp, ksq, pc, sq)];
        let acc = &mut self.v[persp];
        for i in 0..NN_HIDDEN {
            acc[i] = acc[i].wrapping_add(w[i]);
        }
    }

    #[inline(always)]
    pub fn sub_persp(&mut self, net: &NnueNet, persp: usize, ksq: usize, pc: u8, sq: usize) {
        let w = &net.w0[nn_index(persp, ksq, pc, sq)];
        let acc = &mut self.v[persp];
        for i in 0..NN_HIDDEN {
            acc[i] = acc[i].wrapping_sub(w[i]);
        }
    }

    #[inline(always)]
    pub fn sub_add_persp(
        &mut self,
        net: &NnueNet,
        persp: usize,
        ksq: usize,
        pc_sub: u8,
        sq_sub: usize,
        pc_add: u8,
        sq_add: usize,
    ) {
        let w_sub = &net.w0[nn_index(persp, ksq, pc_sub, sq_sub)];
        let w_add = &net.w0[nn_index(persp, ksq, pc_add, sq_add)];
        let acc = &mut self.v[persp];
        for i in 0..NN_HIDDEN {
            acc[i] = acc[i].wrapping_sub(w_sub[i]).wrapping_add(w_add[i]);
        }
    }

    #[inline(always)]
    pub fn output(&self, net: &NnueNet, stm: usize, piece_count: usize) -> i32 {
        let ob = out_bucket(piece_count);
        let us = &self.v[stm];
        let them = &self.v[stm ^ 1];
        let w1 = &net.w1[ob];
        let w1_us = &w1[..NN_HIDDEN];
        let w1_them = &w1[NN_HIDDEN..];

        let mut sum_us: i32 = 0;
        for i in 0..NN_HIDDEN {
            let c = us[i].clamp(0, NN_QA as i16) as i32;
            sum_us += (c * (w1_us[i] as i32)) * c;
        }

        let mut sum_them: i32 = 0;
        for i in 0..NN_HIDDEN {
            let c = them[i].clamp(0, NN_QA as i16) as i32;
            sum_them += (c * (w1_them[i] as i32)) * c;
        }

        let sum = (sum_us as i64) + (sum_them as i64);
        let o = (sum / (NN_QA as i64)) + (net.b1[ob] as i64);
        ((o * (NN_SCALE as i64)) / ((NN_QA * NN_QB) as i64)) as i32
    }
}

pub fn load_net_mem(data: &[u8]) -> bool {
    if data.len() != NN_FILE_SIZE || &data[0..8] != NN_MAGIC {
        return false;
    }

    let mut net: Box<NnueNet> = unsafe {
        let layout = Layout::new::<NnueNet>();
        let ptr = alloc_zeroed(layout) as *mut NnueNet;
        if ptr.is_null() {
            handle_alloc_error(layout);
        }
        Box::from_raw(ptr)
    };

    let mut offset = 8;
    for f in 0..NN_FEATURES {
        for h in 0..NN_HIDDEN {
            net.w0[f][h] = i16::from_le_bytes([data[offset], data[offset + 1]]);
            offset += 2;
        }
    }
    for h in 0..NN_HIDDEN {
        net.b0[h] = i16::from_le_bytes([data[offset], data[offset + 1]]);
        offset += 2;
    }
    for ob in 0..NN_OUT_BUCKETS {
        for h in 0..(2 * NN_HIDDEN) {
            let w = i16::from_le_bytes([data[offset], data[offset + 1]]);
            net.w1[ob][h] = w.clamp(-127, 127);
            offset += 2;
        }
    }
    for ob in 0..NN_OUT_BUCKETS {
        net.b1[ob] = i32::from_le_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]);
        offset += 4;
    }

    *NN_NET.write().unwrap() = Some(Arc::from(net));
    true
}

pub fn load_net_file(path: &str) -> bool {
    match fs::read(path) {
        Ok(bytes) => load_net_mem(&bytes),
        Err(_) => false,
    }
}

pub fn unload_net() {
    *NN_NET.write().unwrap() = None;
}
