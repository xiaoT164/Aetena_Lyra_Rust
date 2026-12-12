use std::fs;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use crate::types::*;

pub const NN_HIDDEN: usize = 128;
pub const NN_QA: i32 = 255;
pub const NN_QB: i32 = 64;
pub const NN_SCALE: i32 = 400;
pub const NN_MAGIC: &[u8; 8] = b"AENNUE01";
pub const NN_FILE_SIZE: usize = 8 + 2 * (768 * NN_HIDDEN + NN_HIDDEN + 2 * NN_HIDDEN) + 4;

#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub struct NnueNet {
    pub w0: [[i16; NN_HIDDEN]; 768],
    pub b0: [i16; NN_HIDDEN],
    pub w1: [i16; 2 * NN_HIDDEN],
    pub b1: i32,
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

static NN_NET: RwLock<Option<Box<NnueNet>>> = RwLock::new(None);
pub static OPT_USE_NNUE: AtomicBool = AtomicBool::new(true);

#[inline(always)]
pub fn nn_index(persp: usize, pc: u8, sq: usize) -> usize {
    let t = (pc & 7) as usize;
    let c = (pc >> 3) as usize;
    let enemy = (c != persp) as usize;
    let oriented_sq = if persp == WHITE { sq } else { sq ^ 56 };
    (enemy * 6 + (t - 1)) * 64 + oriented_sq
}

/// Быстрый доступ к загруженной сети во время поиска или обновления позиции
#[inline(always)]
pub fn with_net<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&NnueNet) -> R,
{
    let guard = NN_NET.read().unwrap();
    guard.as_deref().map(f)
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
    pub fn add(&mut self, net: &NnueNet, pc: u8, sq: usize) {
        let idx_w = nn_index(WHITE, pc, sq);
        let idx_b = nn_index(BLACK, pc, sq);
        let w0 = &net.w0[idx_w];
        let w1 = &net.w0[idx_b];
        for i in 0..NN_HIDDEN {
            self.v[0][i] = self.v[0][i].wrapping_add(w0[i]);
            self.v[1][i] = self.v[1][i].wrapping_add(w1[i]);
        }
    }

    #[inline(always)]
    pub fn sub(&mut self, net: &NnueNet, pc: u8, sq: usize) {
        let idx_w = nn_index(WHITE, pc, sq);
        let idx_b = nn_index(BLACK, pc, sq);
        let w0 = &net.w0[idx_w];
        let w1 = &net.w0[idx_b];
        for i in 0..NN_HIDDEN {
            self.v[0][i] = self.v[0][i].wrapping_sub(w0[i]);
            self.v[1][i] = self.v[1][i].wrapping_sub(w1[i]);
        }
    }

    #[inline(always)]
    pub fn output(&self, net: &NnueNet, stm: usize) -> i32 {
        let us = &self.v[stm];
        let them = &self.v[stm ^ 1];
        let mut sum: i32 = 0;

        for i in 0..NN_HIDDEN {
            let c = (us[i] as i32).clamp(0, NN_QA);
            sum += c * c * (net.w1[i] as i32);
        }
        for i in 0..NN_HIDDEN {
            let c = (them[i] as i32).clamp(0, NN_QA);
            sum += c * c * (net.w1[NN_HIDDEN + i] as i32);
        }

        let o = (sum / NN_QA) as i64 + (net.b1 as i64);
        ((o * (NN_SCALE as i64)) / ((NN_QA * NN_QB) as i64)) as i32
    }
}

pub fn load_net_mem(data: &[u8]) -> bool {
    if data.len() != NN_FILE_SIZE || &data[0..8] != NN_MAGIC {
        return false;
    }

    let mut net = Box::new(NnueNet {
        w0: [[0; NN_HIDDEN]; 768],
        b0: [0; NN_HIDDEN],
        w1: [0; 2 * NN_HIDDEN],
        b1: 0,
    });

    let mut offset = 8;
    for f in 0..768 {
        for h in 0..NN_HIDDEN {
            net.w0[f][h] = i16::from_le_bytes([data[offset], data[offset + 1]]);
            offset += 2;
        }
    }
    for h in 0..NN_HIDDEN {
        net.b0[h] = i16::from_le_bytes([data[offset], data[offset + 1]]);
        offset += 2;
    }
    for h in 0..(2 * NN_HIDDEN) {
        let w = i16::from_le_bytes([data[offset], data[offset + 1]]);
        net.w1[h] = w.clamp(-127, 127);
        offset += 2;
    }
    net.b1 = i32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ]);

    *NN_NET.write().unwrap() = Some(net);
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