use crate::attacks::{bishop_att, queen_att, rook_att, tables};
use crate::nnue::{king_state, Accumulator, NnueNet};
use crate::tables::stab;
use crate::types::*;

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

#[derive(Clone, Copy, Default)]
pub struct Undo {
    pub mv: Move,
    pub cap: u8,
    pub castle: u8,
    pub ep: i8,
    pub half: i32,
    pub hash: u64,
    pub pawn_key: u64,
    pub has_acc: bool,
}

#[derive(Clone)]
pub struct Pos {
    pub bb: [[Bitboard; 7]; 2],
    pub occ: [Bitboard; 2],
    pub all: Bitboard,
    pub b: [u8; 64],
    pub side: usize,
    pub castle: u8,
    pub ep: i8,
    pub half: i32,
    pub full: i32,
    pub ksq: [usize; 2],
    pub hash: u64,
    pub pawn_key: u64,
    pub mg: [i32; 2],
    pub eg: [i32; 2],
    pub npm: [i32; 2],
    pub acc: Accumulator,
    pub acc_stack: Vec<Accumulator>,
    pub st: Vec<Undo>,
}

impl Default for Pos {
    fn default() -> Self {
        let mut p = Self {
            bb: [[Bitboard::EMPTY; 7]; 2],
            occ: [Bitboard::EMPTY; 2],
            all: Bitboard::EMPTY,
            b: [0; 64],
            side: WHITE,
            castle: 0,
            ep: -1,
            half: 0,
            full: 1,
            ksq: [0; 2],
            hash: 0,
            pawn_key: 0,
            mg: [0; 2],
            eg: [0; 2],
            npm: [0; 2],
            acc: Accumulator::default(),
            acc_stack: Vec::with_capacity(256),
            st: Vec::with_capacity(1024),
        };
        p.set_fen(START_FEN, None);
        p
    }
}

impl Pos {
    #[inline(always)]
    pub fn put_piece(&mut self, p: u8, sq: usize, net: Option<&NnueNet>) {
        let c = pcol(p);
        let t = ptype(p);
        let m = Bitboard::from_sq(sq);
        let st = stab();

        self.bb[c][t] |= m;
        self.occ[c] |= m;
        self.all |= m;
        self.b[sq] = p;

        let z = st.z.pc[p as usize][sq];
        self.hash ^= z;
        if t == PAWN {
            self.pawn_key ^= z;
        }
        self.mg[c] += st.psq_mg[c][t][sq];
        self.eg[c] += st.psq_eg[c][t][sq];
        if t != PAWN && t != KING {
            self.npm[c] += SEE_VAL[t];
        }
        if let Some(n) = net {
            self.acc.add_persp(n, WHITE, self.ksq[WHITE], p, sq);
            self.acc.add_persp(n, BLACK, self.ksq[BLACK], p, sq);
        }
    }

    #[inline(always)]
    pub fn remove_piece(&mut self, sq: usize, net: Option<&NnueNet>) {
        let p = self.b[sq];
        let c = pcol(p);
        let t = ptype(p);
        let m = Bitboard::from_sq(sq);
        let st = stab();

        self.bb[c][t] &= !m;
        self.occ[c] &= !m;
        self.all &= !m;
        self.b[sq] = 0;

        let z = st.z.pc[p as usize][sq];
        self.hash ^= z;
        if t == PAWN {
            self.pawn_key ^= z;
        }
        self.mg[c] -= st.psq_mg[c][t][sq];
        self.eg[c] -= st.psq_eg[c][t][sq];
        if t != PAWN && t != KING {
            self.npm[c] -= SEE_VAL[t];
        }
        if let Some(n) = net {
            self.acc.sub_persp(n, WHITE, self.ksq[WHITE], p, sq);
            self.acc.sub_persp(n, BLACK, self.ksq[BLACK], p, sq);
        }
    }

    #[inline(always)]
    pub fn refresh_acc_persp(&mut self, net: &NnueNet, persp: usize) {
        self.acc.v[persp] = net.b0;
        let ks = self.ksq[persp];
        for sq in self.all {
            self.acc.add_persp(net, persp, ks, self.b[sq], sq);
        }
    }

    pub fn refresh_acc(&mut self, net: Option<&NnueNet>) {
        if let Some(n) = net {
            self.refresh_acc_persp(n, WHITE);
            self.refresh_acc_persp(n, BLACK);
        } else {
            self.acc.init(None);
        }
    }

    #[inline(always)]
    pub fn attacked(&self, sq: usize, by: usize) -> bool {
        let t = tables();
        if (t.pawn[by ^ 1][sq] & self.bb[by][PAWN]).any() {
            return true;
        }
        if (t.knight[sq] & self.bb[by][KNIGHT]).any() {
            return true;
        }
        if (t.king[sq] & self.bb[by][KING]).any() {
            return true;
        }
        let bq = self.bb[by][BISHOP] | self.bb[by][QUEEN];
        if bq.any() && (bishop_att(sq, self.all) & bq).any() {
            return true;
        }
        let rq = self.bb[by][ROOK] | self.bb[by][QUEEN];
        if rq.any() && (rook_att(sq, self.all) & rq).any() {
            return true;
        }
        false
    }

    #[inline(always)]
    pub fn attackers_to(&self, sq: usize, occ: Bitboard) -> Bitboard {
        let t = tables();
        let bq = self.bb[0][BISHOP] | self.bb[1][BISHOP] | self.bb[0][QUEEN] | self.bb[1][QUEEN];
        let rq = self.bb[0][ROOK] | self.bb[1][ROOK] | self.bb[0][QUEEN] | self.bb[1][QUEEN];
        (t.pawn[BLACK][sq] & self.bb[WHITE][PAWN])
            | (t.pawn[WHITE][sq] & self.bb[BLACK][PAWN])
            | (t.knight[sq] & (self.bb[WHITE][KNIGHT] | self.bb[BLACK][KNIGHT]))
            | (t.king[sq] & (self.bb[WHITE][KING] | self.bb[BLACK][KING]))
            | (rook_att(sq, occ) & rq)
            | (bishop_att(sq, occ) & bq)
    }

    #[inline(always)]
    pub fn in_check(&self) -> bool {
        self.attacked(self.ksq[self.side], self.side ^ 1)
    }

    #[inline(always)]
    fn add_promos(list: &mut MoveList, from: usize, to: usize, flags: u32, queen_only: bool) {
        list.add(Move::new(from, to, QUEEN, flags));
        if queen_only {
            return;
        }
        list.add(Move::new(from, to, ROOK, flags));
        list.add(Move::new(from, to, BISHOP, flags));
        list.add(Move::new(from, to, KNIGHT, flags));
    }

    pub fn gen(&self, list: &mut MoveList, caps: bool) {
        list.n = 0;
        let t = tables();
        let c = self.side;
        let en = c ^ 1;
        let own = self.occ[c];
        let enemy = self.occ[en];
        let empty = !self.all;
        let pawns = self.bb[c][PAWN];
        let targets = if caps { enemy } else { !own };

        if c == WHITE {
            let one = Bitboard((pawns.0 << 8) & empty.0);
            let pr = Bitboard(one.0 & RANK_8);
            for to in pr {
                Self::add_promos(list, to - 8, to, 0, caps);
            }
            if !caps {
                let q = Bitboard(one.0 & !RANK_8);
                for to in q {
                    list.add(Move::new(to - 8, to, 0, 0));
                }
                let two = Bitboard(((one.0 & RANK_3) << 8) & empty.0);
                for to in two {
                    list.add(Move::new(to - 16, to, 0, F_DBL));
                }
            }
            let cl = Bitboard(((pawns.0 & !FILE_A) << 7) & enemy.0);
            for to in cl {
                let from = to - 7;
                if to >= 56 {
                    Self::add_promos(list, from, to, F_CAP, caps);
                } else {
                    list.add(Move::new(from, to, 0, F_CAP));
                }
            }
            let cr = Bitboard(((pawns.0 & !FILE_H) << 9) & enemy.0);
            for to in cr {
                let from = to - 9;
                if to >= 56 {
                    Self::add_promos(list, from, to, F_CAP, caps);
                } else {
                    list.add(Move::new(from, to, 0, F_CAP));
                }
            }
            if self.ep != -1 {
                let ep_sq = self.ep as usize;
                for from in t.pawn[BLACK][ep_sq] & pawns {
                    list.add(Move::new(from, ep_sq, 0, F_CAP | F_EP));
                }
            }
        } else {
            let one = Bitboard((pawns.0 >> 8) & empty.0);
            let pr = Bitboard(one.0 & RANK_1);
            for to in pr {
                Self::add_promos(list, to + 8, to, 0, caps);
            }
            if !caps {
                let q = Bitboard(one.0 & !RANK_1);
                for to in q {
                    list.add(Move::new(to + 8, to, 0, 0));
                }
                let two = Bitboard(((one.0 & RANK_6) >> 8) & empty.0);
                for to in two {
                    list.add(Move::new(to + 16, to, 0, F_DBL));
                }
            }
            let cl = Bitboard(((pawns.0 & !FILE_A) >> 9) & enemy.0);
            for to in cl {
                let from = to + 9;
                if to <= 7 {
                    Self::add_promos(list, from, to, F_CAP, caps);
                } else {
                    list.add(Move::new(from, to, 0, F_CAP));
                }
            }
            let cr = Bitboard(((pawns.0 & !FILE_H) >> 7) & enemy.0);
            for to in cr {
                let from = to + 7;
                if to <= 7 {
                    Self::add_promos(list, from, to, F_CAP, caps);
                } else {
                    list.add(Move::new(from, to, 0, F_CAP));
                }
            }
            if self.ep != -1 {
                let ep_sq = self.ep as usize;
                for from in t.pawn[WHITE][ep_sq] & pawns {
                    list.add(Move::new(from, ep_sq, 0, F_CAP | F_EP));
                }
            }
        }

        for pt in KNIGHT..=QUEEN {
            for s in self.bb[c][pt] {
                let att = match pt {
                    KNIGHT => t.knight[s],
                    BISHOP => bishop_att(s, self.all),
                    ROOK => rook_att(s, self.all),
                    _ => queen_att(s, self.all),
                };
                for to in att & targets {
                    let fl = if enemy.contains(to) { F_CAP } else { 0 };
                    list.add(Move::new(s, to, 0, fl));
                }
            }
        }

        let ks = self.ksq[c];
        for to in t.king[ks] & targets {
            let fl = if enemy.contains(to) { F_CAP } else { 0 };
            list.add(Move::new(ks, to, 0, fl));
        }

        if !caps {
            if c == WHITE {
                if (self.castle & 1) != 0
                    && self.b[4] == mkp(WHITE, KING)
                    && self.b[7] == mkp(WHITE, ROOK)
                    && (self.all.0 & 0x60) == 0
                    && !self.attacked(4, BLACK)
                    && !self.attacked(5, BLACK)
                    && !self.attacked(6, BLACK)
                {
                    list.add(Move::new(4, 6, 0, F_CASTLE));
                }
                if (self.castle & 2) != 0
                    && self.b[4] == mkp(WHITE, KING)
                    && self.b[0] == mkp(WHITE, ROOK)
                    && (self.all.0 & 0xE) == 0
                    && !self.attacked(4, BLACK)
                    && !self.attacked(3, BLACK)
                    && !self.attacked(2, BLACK)
                {
                    list.add(Move::new(4, 2, 0, F_CASTLE));
                }
            } else {
                if (self.castle & 4) != 0
                    && self.b[60] == mkp(BLACK, KING)
                    && self.b[63] == mkp(BLACK, ROOK)
                    && (self.all.0 & (0x60 << 56)) == 0
                    && !self.attacked(60, WHITE)
                    && !self.attacked(61, WHITE)
                    && !self.attacked(62, WHITE)
                {
                    list.add(Move::new(60, 62, 0, F_CASTLE));
                }
                if (self.castle & 8) != 0
                    && self.b[60] == mkp(BLACK, KING)
                    && self.b[56] == mkp(BLACK, ROOK)
                    && (self.all.0 & (0xE << 56)) == 0
                    && !self.attacked(60, WHITE)
                    && !self.attacked(59, WHITE)
                    && !self.attacked(58, WHITE)
                {
                    list.add(Move::new(60, 58, 0, F_CASTLE));
                }
            }
        }
    }

    pub fn make(&mut self, mv: Move, net: Option<&NnueNet>) {
        let from = mv.from();
        let to = mv.to();
        let promo = mv.promo();
        let fl = mv.flags();
        let st = stab();
        let t = tables();

        let has_acc = net.is_some();
        if has_acc {
            self.acc_stack.push(self.acc);
        }

        let mut u = Undo {
            mv,
            cap: 0,
            castle: self.castle,
            ep: self.ep,
            half: self.half,
            hash: self.hash,
            pawn_key: self.pawn_key,
            has_acc,
        };

        let p = self.b[from];
        let c = self.side;
        let en = c ^ 1;
        let old_ksq = self.ksq[c];

        if self.ep != -1 {
            self.hash ^= st.z.ep[(self.ep as usize) & 7];
        }
        let mut cap_sq = to;
        if (fl & F_EP) != 0 {
            cap_sq = if c == WHITE { to - 8 } else { to + 8 };
            u.cap = self.b[cap_sq];
            self.remove_piece(cap_sq, None);
        } else if self.b[to] != 0 {
            u.cap = self.b[to];
            self.remove_piece(to, None);
        }

        self.remove_piece(from, None);
        let placed = if promo != 0 { mkp(c, promo) } else { p };
        self.put_piece(placed, to, None);

        if ptype(p) == KING {
            self.ksq[c] = to;
        }
        let mut castle_rook = 0u8;
        let mut rf = 0usize;
        let mut rt = 0usize;
        if (fl & F_CASTLE) != 0 {
            let (r_from, r_to) = if to > from { (to + 1, to - 1) } else { (to - 2, to + 1) };
            rf = r_from;
            rt = r_to;
            castle_rook = self.b[rf];
            self.remove_piece(rf, None);
            self.put_piece(castle_rook, rt, None);
        }

        if let Some(n) = net {
            let refresh_c =
                ptype(p) == KING && king_state(c, old_ksq) != king_state(c, to);

            if refresh_c {
                self.refresh_acc_persp(n, c);
            } else {
                let ks = self.ksq[c];
                if u.cap != 0 {
                    self.acc.sub_persp(n, c, ks, u.cap, cap_sq);
                }
                self.acc.sub_add_persp(n, c, ks, p, from, placed, to);
                if (fl & F_CASTLE) != 0 {
                    self.acc.sub_add_persp(n, c, ks, castle_rook, rf, castle_rook, rt);
                }
            }

            let ks_en = self.ksq[en];
            if u.cap != 0 {
                self.acc.sub_persp(n, en, ks_en, u.cap, cap_sq);
            }
            self.acc.sub_add_persp(n, en, ks_en, p, from, placed, to);
            if (fl & F_CASTLE) != 0 {
                self.acc.sub_add_persp(n, en, ks_en, castle_rook, rf, castle_rook, rt);
            }
        }

        self.hash ^= st.z.cas[self.castle as usize];
        self.castle &= st.cmask[from] & st.cmask[to];
        self.hash ^= st.z.cas[self.castle as usize];

        self.ep = -1;
        if (fl & F_DBL) != 0 {
            let eps = (from + to) / 2;
            if (t.pawn[c][eps] & self.bb[en][PAWN]).any() {
                self.ep = eps as i8;
                self.hash ^= st.z.ep[eps & 7];
            }
        }

        self.half = if ptype(p) == PAWN || u.cap != 0 { 0 } else { self.half + 1 };
        if c == BLACK {
            self.full += 1;
        }
        self.side = en;
        self.hash ^= st.z.side;
        self.st.push(u);
    }

    pub fn unmake(&mut self, _net: Option<&NnueNet>) {
        let u = self.st.pop().expect("Undo stack underflow");
        self.side ^= 1;
        let c = self.side;
        if c == BLACK {
            self.full -= 1;
        }
        let mv = u.mv;
        let from = mv.from();
        let to = mv.to();
        let promo = mv.promo();
        let fl = mv.flags();

        let np = self.b[to];
        let orig = if promo != 0 { mkp(c, PAWN) } else { np };
        self.remove_piece(to, None);
        self.put_piece(orig, from, None);

        if (fl & F_EP) != 0 {
            let cs = if c == WHITE { to - 8 } else { to + 8 };
            self.put_piece(u.cap, cs, None);
        } else if u.cap != 0 {
            self.put_piece(u.cap, to, None);
        }

        if ptype(orig) == KING {
            self.ksq[c] = from;
        }
        if (fl & F_CASTLE) != 0 {
            let (rf, rt) = if to > from { (to + 1, to - 1) } else { (to - 2, to + 1) };
            let r = self.b[rt];
            self.remove_piece(rt, None);
            self.put_piece(r, rf, None);
        }

        self.castle = u.castle;
        self.ep = u.ep;
        self.half = u.half;
        self.hash = u.hash;
        self.pawn_key = u.pawn_key;

        if u.has_acc {
            self.acc = self.acc_stack.pop().expect("Acc stack underflow");
        }
    }

    pub fn make_null(&mut self) {
        let st = stab();
        let u = Undo {
            mv: Move::NONE,
            cap: 0,
            castle: self.castle,
            ep: self.ep,
            half: self.half,
            hash: self.hash,
            pawn_key: self.pawn_key,
            has_acc: false,
        };
        if self.ep != -1 {
            self.hash ^= st.z.ep[(self.ep as usize) & 7];
            self.ep = -1;
        }
        self.half += 1;
        if self.side == BLACK {
            self.full += 1;
        }
        self.side ^= 1;
        self.hash ^= st.z.side;
        self.st.push(u);
    }

    pub fn unmake_null(&mut self) {
        let u = self.st.pop().expect("Undo stack underflow");
        self.side ^= 1;
        if self.side == BLACK {
            self.full -= 1;
        }
        self.castle = u.castle;
        self.ep = u.ep;
        self.half = u.half;
        self.hash = u.hash;
        self.pawn_key = u.pawn_key;
    }

    #[inline(always)]
    pub fn is_repetition(&self) -> bool {
        let nst = self.st.len();
        let lim = nst.saturating_sub(self.half.max(0) as usize) as isize;
        let mut i = nst as isize - 2;
        while i >= lim {
            if self.st[i as usize].hash == self.hash {
                return true;
            }
            i -= 2;
        }
        false
    }

    pub fn set_fen(&mut self, fen: &str, net: Option<&NnueNet>) -> bool {
        let parts: Vec<&str> = fen.split_whitespace().collect();
        if parts.len() < 3 {
            return false;
        }

        let mut copy = Self {
            bb: [[Bitboard::EMPTY; 7]; 2],
            occ: [Bitboard::EMPTY; 2],
            all: Bitboard::EMPTY,
            b: [0; 64],
            side: WHITE,
            castle: 0,
            ep: -1,
            half: 0,
            full: 1,
            ksq: [0; 2],
            hash: 0,
            pawn_key: 0,
            mg: [0; 2],
            eg: [0; 2],
            npm: [0; 2],
            acc: Accumulator::default(),
            acc_stack: Vec::with_capacity(256),
            st: Vec::with_capacity(1024),
        };

        let mut r: isize = 7;
        let mut f: usize = 0;
        for ch in parts[0].chars() {
            if ch == '/' {
                r -= 1;
                f = 0;
                continue;
            }
            if ('1'..='8').contains(&ch) {
                f += (ch as usize) - ('0' as usize);
                continue;
            }
            if r < 0 || f > 7 {
                return false;
            }
            let col = if ch.is_ascii_uppercase() { WHITE } else { BLACK };
            let pt = match ch.to_ascii_lowercase() {
                'p' => PAWN,
                'n' => KNIGHT,
                'b' => BISHOP,
                'r' => ROOK,
                'q' => QUEEN,
                'k' => KING,
                _ => return false,
            };
            let sq = (r as usize) * 8 + f;
            copy.put_piece(mkp(col, pt), sq, None);
            if pt == KING {
                copy.ksq[col] = sq;
            }
            f += 1;
        }

        if copy.bb[WHITE][KING].is_empty() || copy.bb[BLACK][KING].is_empty() {
            return false;
        }

        copy.side = if parts[1].starts_with('b') { BLACK } else { WHITE };
        for ch in parts[2].chars() {
            match ch {
                'K' => copy.castle |= 1,
                'Q' => copy.castle |= 2,
                'k' => copy.castle |= 4,
                'q' => copy.castle |= 8,
                _ => {}
            }
        }

        if parts.len() >= 4 {
            let eb = parts[3].as_bytes();
            if eb.len() >= 2 && (b'a'..=b'h').contains(&eb[0]) && (b'1'..=b'8').contains(&eb[1]) {
                let eps = ((eb[1] - b'1') as usize) * 8 + ((eb[0] - b'a') as usize);
                let t = tables();
                if (t.pawn[copy.side ^ 1][eps] & copy.bb[copy.side][PAWN]).any() {
                    copy.ep = eps as i8;
                }
            }
        }
        if parts.len() >= 5 {
            copy.half = parts[4].parse().unwrap_or(0);
        }
        if parts.len() >= 6 {
            copy.full = parts[5].parse().unwrap_or(1);
        }

        let st = stab();
        if copy.side == BLACK {
            copy.hash ^= st.z.side;
        }
        copy.hash ^= st.z.cas[copy.castle as usize];
        if copy.ep != -1 {
            copy.hash ^= st.z.ep[(copy.ep as usize) & 7];
        }

        copy.refresh_acc(net);
        *self = copy;
        true
    }
}

pub fn legal_moves(p: &mut Pos, out: &mut MoveList) {
    let mut raw = MoveList::new();
    p.gen(&mut raw, false);
    out.n = 0;
    for i in 0..raw.n {
        let mv = raw.m[i];
        p.make(mv, None);
        let ok = !p.attacked(p.ksq[p.side ^ 1], p.side);
        p.unmake(None);
        if ok {
            out.add(mv);
        }
    }
}

pub fn perft(p: &mut Pos, depth: i32) -> u64 {
    let mut list = MoveList::new();
    p.gen(&mut list, false);
    let mut nodes = 0u64;
    for i in 0..list.n {
        p.make(list.m[i], None);
        if !p.attacked(p.ksq[p.side ^ 1], p.side) {
            nodes += if depth <= 1 { 1 } else { perft(p, depth - 1) };
        }
        p.unmake(None);
    }
    nodes
}
