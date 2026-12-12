use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, BitXor, BitXorAssign, Not, Shl, Shr};

pub const EMPTY: usize = 0;
pub const PAWN: usize = 1;
pub const KNIGHT: usize = 2;
pub const BISHOP: usize = 3;
pub const ROOK: usize = 4;
pub const QUEEN: usize = 5;
pub const KING: usize = 6;

pub const WHITE: usize = 0;
pub const BLACK: usize = 1;

pub const F_CAP: u32 = 1;
pub const F_EP: u32 = 2;
pub const F_CASTLE: u32 = 4;
pub const F_DBL: u32 = 8;

pub const FILE_A: u64 = 0x0101010101010101;
pub const FILE_H: u64 = FILE_A << 7;
pub const RANK_1: u64 = 0xFF;
pub const RANK_3: u64 = RANK_1 << 16;
pub const RANK_6: u64 = RANK_1 << 40;
pub const RANK_8: u64 = RANK_1 << 56;

pub const SEE_VAL: [i32; 7] = [0, 100, 320, 330, 500, 900, 20000];

pub const INF: i32 = 32000;
pub const MATE: i32 = 30000;
pub const MATE_BOUND: i32 = MATE - 200;
pub const MAX_PLY: usize = 128;

#[inline(always)]
pub const fn mkp(c: usize, t: usize) -> u8 {
    (t | (c << 3)) as u8
}

#[inline(always)]
pub const fn ptype(p: u8) -> usize {
    (p & 7) as usize
}

#[inline(always)]
pub const fn pcol(p: u8) -> usize {
    (p >> 3) as usize
}

#[inline(always)]
pub const fn king_dist(a: usize, b: usize) -> i32 {
    let r_diff = ((a >> 3) as i32 - (b >> 3) as i32).abs();
    let f_diff = ((a & 7) as i32 - (b & 7) as i32).abs();
    r_diff + f_diff
}

// ---------------------------------------------------------------- Bitboard
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(transparent)]
pub struct Bitboard(pub u64);

impl Bitboard {
    pub const EMPTY: Self = Self(0);

    #[inline(always)]
    pub const fn from_sq(sq: usize) -> Self {
        Self(1u64 << sq)
    }

    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline(always)]
    pub const fn any(self) -> bool {
        self.0 != 0
    }

    #[inline(always)]
    pub const fn contains(self, sq: usize) -> bool {
        (self.0 & (1u64 << sq)) != 0
    }

    #[inline(always)]
    pub const fn popcnt(self) -> u32 {
        self.0.count_ones()
    }

    #[inline(always)]
    pub const fn lsb(self) -> usize {
        self.0.trailing_zeros() as usize
    }

    #[inline(always)]
    pub const fn msb(self) -> usize {
        63 - self.0.leading_zeros() as usize
    }

    #[inline(always)]
    pub fn pop_lsb(&mut self) -> usize {
        let s = self.lsb();
        self.0 &= self.0 - 1;
        s
    }
}

impl Iterator for Bitboard {
    type Item = usize;
    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        if self.0 == 0 {
            None
        } else {
            Some(self.pop_lsb())
        }
    }
}

impl BitAnd for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn bitand(self, rhs: Self) -> Self { Self(self.0 & rhs.0) }
}
impl BitAnd<u64> for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn bitand(self, rhs: u64) -> Self { Self(self.0 & rhs) }
}
impl BitAndAssign for Bitboard {
    #[inline(always)]
    fn bitand_assign(&mut self, rhs: Self) { self.0 &= rhs.0; }
}
impl BitOr for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self { Self(self.0 | rhs.0) }
}
impl BitOr<u64> for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: u64) -> Self { Self(self.0 | rhs) }
}
impl BitOrAssign for Bitboard {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Self) { self.0 |= rhs.0; }
}
impl BitXor for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn bitxor(self, rhs: Self) -> Self { Self(self.0 ^ rhs.0) }
}
impl BitXorAssign for Bitboard {
    #[inline(always)]
    fn bitxor_assign(&mut self, rhs: Self) { self.0 ^= rhs.0; }
}
impl Not for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn not(self) -> Self { Self(!self.0) }
}
impl Shl<usize> for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn shl(self, rhs: usize) -> Self { Self(self.0 << rhs) }
}
impl Shr<usize> for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn shr(self, rhs: usize) -> Self { Self(self.0 >> rhs) }
}

// ---------------------------------------------------------------- Move
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(transparent)]
pub struct Move(pub u32);

impl Move {
    pub const NONE: Self = Self(0);

    #[inline(always)]
    pub const fn new(from: usize, to: usize, promo: usize, flags: u32) -> Self {
        Self((from as u32) | ((to as u32) << 6) | ((promo as u32) << 12) | (flags << 15))
    }

    #[inline(always)]
    pub const fn from(self) -> usize {
        (self.0 & 63) as usize
    }

    #[inline(always)]
    pub const fn to(self) -> usize {
        ((self.0 >> 6) & 63) as usize
    }

    #[inline(always)]
    pub const fn promo(self) -> usize {
        ((self.0 >> 12) & 7) as usize
    }

    #[inline(always)]
    pub const fn flags(self) -> u32 {
        (self.0 >> 15) & 15
    }

    #[inline(always)]
    pub const fn is_cap(self) -> bool {
        (self.flags() & F_CAP) != 0
    }

    #[inline(always)]
    pub const fn is_ep(self) -> bool {
        (self.flags() & F_EP) != 0
    }

    #[inline(always)]
    pub const fn is_castle(self) -> bool {
        (self.flags() & F_CASTLE) != 0
    }

    #[inline(always)]
    pub const fn is_dbl(self) -> bool {
        (self.flags() & F_DBL) != 0
    }

    #[inline(always)]
    pub const fn is_quiet(self) -> bool {
        !self.is_cap() && self.promo() == 0
    }

    pub fn to_uci(self) -> String {
        if self == Self::NONE {
            return "0000".to_string();
        }
        let f = self.from();
        let t = self.to();
        let mut s = String::with_capacity(5);
        s.push((b'a' + (f & 7) as u8) as char);
        s.push((b'1' + (f >> 3) as u8) as char);
        s.push((b'a' + (t & 7) as u8) as char);
        s.push((b'1' + (t >> 3) as u8) as char);
        let pr = self.promo();
        if pr != 0 {
            let c = b" pnbrqk"[pr] as char;
            s.push(c);
        }
        s
    }
}

// ---------------------------------------------------------------- MoveList
pub struct MoveList {
    pub m: [Move; 256],
    pub sc: [i32; 256],
    pub n: usize,
}

impl MoveList {
    #[inline(always)]
    pub fn new() -> Self {
        Self {
            m: [Move::NONE; 256],
            sc: [0; 256],
            n: 0,
        }
    }

    #[inline(always)]
    pub fn add(&mut self, mv: Move) {
        self.m[self.n] = mv;
        self.n += 1;
    }

    #[inline(always)]
    pub fn pick_move(&mut self, i: usize) {
        let mut best = i;
        for j in (i + 1)..self.n {
            if self.sc[j] > self.sc[best] {
                best = j;
            }
        }
        if best != i {
            self.m.swap(i, best);
            self.sc.swap(i, best);
        }
    }
}