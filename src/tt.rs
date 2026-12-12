use std::sync::atomic::{AtomicU64, Ordering};
use crate::types::*;

pub const TT_EXACT: i32 = 0;
pub const TT_LOWER: i32 = 1;
pub const TT_UPPER: i32 = 2;

#[repr(C)]
pub struct TTEntry {
    pub key_xor_data: AtomicU64,
    pub data: AtomicU64,
}

impl Default for TTEntry {
    fn default() -> Self {
        Self {
            key_xor_data: AtomicU64::new(0),
            data: AtomicU64::new(0),
        }
    }
}

pub struct TranspositionTable {
    entries: Vec<TTEntry>,
    mask: usize,
}

#[inline(always)]
pub const fn to_tt(s: i32, ply: i32) -> i32 {
    if s >= MATE_BOUND {
        s + ply
    } else if s <= -MATE_BOUND {
        s - ply
    } else {
        s
    }
}

#[inline(always)]
pub const fn from_tt(s: i32, ply: i32) -> i32 {
    if s >= MATE_BOUND {
        s - ply
    } else if s <= -MATE_BOUND {
        s + ply
    } else {
        s
    }
}

impl TranspositionTable {
    pub fn new(mb: usize) -> Self {
        let mut tt = Self {
            entries: Vec::new(),
            mask: 0,
        };
        tt.resize(mb);
        tt
    }

    pub fn resize(&mut self, mb: usize) {
        let mb = mb.max(1);
        let entry_sz = std::mem::size_of::<TTEntry>();
        let mut n = 1usize;
        while n * 2 * entry_sz <= mb * 1024 * 1024 {
            n *= 2;
        }
        self.entries = (0..n).map(|_| TTEntry::default()).collect();
        self.mask = n - 1;
    }

    pub fn clear(&self) {
        for e in &self.entries {
            e.data.store(0, Ordering::Relaxed);
            e.key_xor_data.store(0, Ordering::Relaxed);
        }
    }

    #[inline(always)]
    pub fn store(&self, hash: u64, mv: Move, score: i32, depth: i32, flag: i32, age: u8) {
        let e = &self.entries[(hash as usize) & self.mask];
        let od = e.data.load(Ordering::Relaxed);
        let ok = e.key_xor_data.load(Ordering::Relaxed);

        let mut final_mv = mv;
        if od != 0 && (ok ^ od) == hash {
            let odepth = ((od >> 48) & 0xFF) as u8 as i8 as i32;
            let oage = ((od >> 58) & 63) as u8;
            if flag != TT_EXACT && depth + 3 < odepth && oage == (age & 63) {
                return;
            }
            if final_mv == Move::NONE {
                final_mv = Move((od & 0xFFFF_FFFF) as u32);
            }
        }

        let d = (final_mv.0 as u64)
            | (((score as i16 as u16) as u64) << 32)
            | (((depth as i8 as u8) as u64) << 48)
            | (((flag as u64) & 3) << 56)
            | (((age as u64) & 63) << 58);

        e.data.store(d, Ordering::Relaxed);
        e.key_xor_data.store(hash ^ d, Ordering::Relaxed);
    }

    #[inline(always)]
    pub fn probe(&self, hash: u64) -> Option<(Move, i32, i32, i32)> {
        let e = &self.entries[(hash as usize) & self.mask];
        let d = e.data.load(Ordering::Relaxed);
        let k = e.key_xor_data.load(Ordering::Relaxed);
        if d == 0 || (k ^ d) != hash {
            return None;
        }
        let mv = Move((d & 0xFFFF_FFFF) as u32);
        let score = ((d >> 32) & 0xFFFF) as u16 as i16 as i32;
        let depth = ((d >> 48) & 0xFF) as u8 as i8 as i32;
        let flag = ((d >> 56) & 3) as i32;
        Some((mv, score, depth, flag))
    }

    pub fn hashfull(&self, age: u8) -> i32 {
        let n = self.entries.len().min(1000);
        if n == 0 {
            return 0;
        }
        let target_age = age & 63;
        let mut cnt = 0usize;
        for i in 0..n {
            let d = self.entries[i].data.load(Ordering::Relaxed);
            if d != 0 && ((d >> 58) & 63) as u8 == target_age {
                cnt += 1;
            }
        }
        ((cnt * 1000) / n) as i32
    }
}