use std::collections::HashMap;
use crate::board::{legal_moves, Pos, START_FEN};
use crate::tables::Rng;
use crate::types::*;

const BOOK_LINES: &[&str] = &[
    // 1.e4 e5
    "e4 e5 Nf3 Nc6 Bb5 a6 Ba4 Nf6 O-O Be7 Re1 b5 Bb3 d6 c3 O-O h3 Nb8 d4 Nbd7",
    "e4 e5 Nf3 Nc6 Bb5 Nf6 O-O Nxe4 d4 Nd6 Bxc6 dxc6 dxe5 Nf5 Qxd8+ Kxd8",
    "e4 e5 Nf3 Nc6 Bb5 a6 Bxc6 dxc6 O-O Bd6 d4 exd4 Nxd4 Ne7",
    "e4 e5 Nf3 Nc6 Bb5 a6 Ba4 Nf6 O-O Nxe4 d4 b5 Bb3 d5 dxe5 Be6 c3 Bc5 Nbd2 O-O Bc2 Bf5",
    "e4 e5 Nf3 Nc6 Bc4 Bc5 c3 Nf6 d3 d6 O-O O-O Re1 a6 Bb3 Ba7 h3 h6 Nbd2 Re8",
    "e4 e5 Nf3 Nc6 Bc4 Nf6 d3 Bc5 c3 d6 O-O a6 Re1 O-O Bb3 Ba7 Nbd2 Re8",
    "e4 e5 Nf3 Nc6 Bc4 Nf6 Ng5 d5 exd5 Na5 Bb5+ c6 dxc6 bxc6 Be2 h6 Nf3 e4 Ne5 Bd6",
    "e4 e5 Nf3 Nc6 d4 exd4 Nxd4 Nf6 Nxc6 bxc6 e5 Qe7 Qe2 Nd5 c4 Ba6",
    "e4 e5 Nf3 Nc6 d4 exd4 Nxd4 Bc5 Be3 Qf6 c3 Nge7 Bc4 O-O O-O Bb6",
    "e4 e5 Nf3 Nf6 Nxe5 d6 Nf3 Nxe4 d4 d5 Bd3 Nc6 O-O Be7 c4 Nb4 Be2 O-O Nc3 Bf5",
    "e4 e5 Nf3 Nc6 Nc3 Nf6 Bb5 Bb4 O-O O-O d3 d6 Bg5 Bxc3 bxc3 Qe7 Re1 Nd8",
    "e4 e5 Nf3 d6 d4 Nf6 Nc3 Nbd7 Bc4 Be7 O-O O-O a4 c6 Re1 Qc7",
    // 1.e4 c5
    "e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 a6 Be3 e5 Nb3 Be6 f3 Be7 Qd2 O-O O-O-O Nbd7",
    "e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 a6 Bg5 e6 f4 Be7 Qf3 Qc7 O-O-O Nbd7 g4 b5",
    "e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 a6 Be2 e5 Nb3 Be7 O-O O-O Be3 Be6",
    "e4 c5 Nf3 Nc6 d4 cxd4 Nxd4 Nf6 Nc3 e5 Ndb5 d6 Bg5 a6 Na3 b5 Nd5 Be7 Bxf6 Bxf6 c3 O-O",
    "e4 c5 Nf3 e6 d4 cxd4 Nxd4 Nc6 Nc3 Qc7 Be3 a6 Qd2 Nf6 O-O-O Bb4 f3 Ne5",
    "e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 Nc6 Bg5 e6 Qd2 a6 O-O-O Bd7 f4 Be7 Nf3 b5",
    "e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 g6 Be3 Bg7 f3 O-O Qd2 Nc6 Bc4 Bd7 O-O-O Rc8",
    "e4 c5 c3 Nf6 e5 Nd5 d4 cxd4 Nf3 Nc6 cxd4 d6 Bc4 Nb6 Bb5 dxe5 Nxe5 Bd7",
    "e4 c5 Nc3 Nc6 g3 g6 Bg2 Bg7 d3 d6 Be3 e6 Qd2 Nd4",
    "e4 c5 Nf3 e6 d4 cxd4 Nxd4 a6 Bd3 Bc5 Nb3 Ba7 O-O Nf6 Qe2 d6 c4 Nbd7",
    // 1.e4 other
    "e4 e6 d4 d5 Nc3 Bb4 e5 c5 a3 Bxc3+ bxc3 Ne7 Qg4 Qc7 Qxg7 Rg8 Qxh7 cxd4 Ne2 Nbc6 f4 Bd7",
    "e4 e6 d4 d5 Nd2 Nf6 e5 Nfd7 Bd3 c5 c3 Nc6 Ne2 cxd4 cxd4 f6 exf6 Nxf6 O-O Bd6",
    "e4 e6 d4 d5 e5 c5 c3 Nc6 Nf3 Qb6 a3 c4 Nbd2 Na5 Be2 Bd7",
    "e4 e6 d4 d5 exd5 exd5 Nf3 Nf6 Bd3 Bd6 O-O O-O Bg5 Bg4 Nbd2 Nbd7",
    "e4 c6 d4 d5 e5 Bf5 Nf3 e6 Be2 c5 Be3 Nd7 O-O Ne7 c4 Nc6",
    "e4 c6 d4 d5 Nc3 dxe4 Nxe4 Bf5 Ng3 Bg6 h4 h6 Nf3 Nd7 h5 Bh7 Bd3 Bxd3 Qxd3 e6",
    "e4 c6 d4 d5 exd5 cxd5 c4 Nf6 Nc3 e6 Nf3 Be7 cxd5 Nxd5 Bd3 Nc6 O-O O-O",
    "e4 d5 exd5 Qxd5 Nc3 Qa5 d4 Nf6 Nf3 c6 Bc4 Bf5 Bd2 e6 Qe2 Bb4",
    "e4 d6 d4 Nf6 Nc3 g6 Nf3 Bg7 Be2 O-O O-O c6 a4 Nbd7 Re1 e5",
    "e4 Nf6 e5 Nd5 d4 d6 Nf3 Bg4 Be2 e6 O-O Be7 h3 Bh5 c4 Nb6",
    // 1.d4 d5
    "d4 d5 c4 e6 Nc3 Nf6 Bg5 Be7 e3 O-O Nf3 Nbd7 Rc1 c6 Bd3 dxc4 Bxc4 Nd5 Bxe7 Qxe7 O-O Nxc3 Rxc3 e5",
    "d4 d5 c4 e6 Nc3 Nf6 cxd5 exd5 Bg5 Be7 e3 c6 Bd3 Nbd7 Qc2 O-O Nge2 Re8 O-O Nf8",
    "d4 d5 c4 e6 Nc3 Nf6 Bg5 Be7 e3 O-O Nf3 h6 Bh4 b6 Bxf6 Bxf6 cxd5 exd5 Rc1 c5",
    "d4 d5 c4 c6 Nf3 Nf6 Nc3 dxc4 a4 Bf5 e3 e6 Bxc4 Bb4 O-O Nbd7 Qe2 Bg6 e4 O-O",
    "d4 d5 c4 c6 Nf3 Nf6 Nc3 e6 e3 Nbd7 Bd3 dxc4 Bxc4 b5 Bd3 Bb7 O-O a6 e4 c5 d5 Qc7",
    "d4 d5 c4 dxc4 Nf3 Nf6 e3 e6 Bxc4 c5 O-O a6 Qe2 b5 Bb3 Nc6 Rd1 Qc7",
    "d4 d5 Nf3 Nf6 Bf4 e6 e3 c5 c3 Nc6 Nbd2 Bd6 Bg3 O-O Bd3 b6",
    "d4 d5 Nf3 Nf6 c4 e6 Nc3 Be7 Bg5 h6 Bh4 O-O e3 Ne4 Bxe7 Qxe7",
    // 1.d4 Nf6
    "d4 Nf6 c4 g6 Nc3 Bg7 e4 d6 Nf3 O-O Be2 e5 O-O Nc6 d5 Ne7 Ne1 Nd7 Nd3 f5 Bd2 Nf6",
    "d4 Nf6 c4 g6 Nc3 Bg7 e4 d6 f3 O-O Be3 e5 Nge2 c6 Qd2 Nbd7 O-O-O a6",
    "d4 Nf6 c4 g6 g3 Bg7 Bg2 O-O Nc3 d6 Nf3 Nbd7 O-O e5 e4 c6 h3 Qb6",
    "d4 Nf6 c4 g6 Nc3 d5 cxd5 Nxd5 e4 Nxc3 bxc3 Bg7 Nf3 c5 Be3 Qa5 Qd2 Bg4",
    "d4 Nf6 c4 g6 Nc3 d5 Nf3 Bg7 Qb3 dxc4 Qxc4 O-O e4 Bg4 Be3 Nfd7 Qb3 Nb6",
    "d4 Nf6 c4 e6 Nc3 Bb4 e3 O-O Bd3 d5 Nf3 c5 O-O Nc6 a3 Bxc3 bxc3 dxc4 Bxc4 Qc7 Bd3 e5",
    "d4 Nf6 c4 e6 Nc3 Bb4 Qc2 O-O a3 Bxc3+ Qxc3 b6 Bg5 Bb7 e3 d6 f3 Nbd7",
    "d4 Nf6 c4 e6 Nf3 b6 g3 Bb7 Bg2 Be7 O-O O-O Nc3 Ne4 Qc2 Nxc3 Qxc3 c5 Rd1 cxd4 Nxd4 d6",
    "d4 Nf6 c4 e6 g3 d5 Bg2 Be7 Nf3 O-O O-O dxc4 Qc2 a6 Qxc4 b5 Qc2 Bb7 Bd2 Nbd7",
    "d4 Nf6 Nf3 e6 Bf4 b6 e3 Bb7 h3 Be7 Nbd2 O-O c3 d5",
    "d4 f5 g3 Nf6 Bg2 e6 Nf3 d5 O-O Bd6 c4 c6 Nc3 O-O",
    // flank openings
    "c4 e5 Nc3 Nf6 Nf3 Nc6 g3 d5 cxd5 Nxd5 Bg2 Nb6 O-O Be7 a3 O-O b4 Be6",
    "c4 c5 Nc3 Nc6 g3 g6 Bg2 Bg7 Nf3 e6 O-O Nge7 d3 O-O Be3 d6",
    "c4 e5 Nc3 Nf6 Nf3 Nc6 e3 Bb4 Qc2 Bxc3 Qxc3 Qe7 a3 a5 b4 d6",
    "Nf3 d5 g3 Nf6 Bg2 e6 O-O Be7 d3 O-O Nbd2 c5 e4 Nc6 Re1 b5",
    "Nf3 d5 c4 d4 b4 c5 e3 Nc6 exd4 cxd4 d3 e5",
    "Nf3 Nf6 c4 g6 Nc3 Bg7 e4 d6 d4 O-O Be2 e5 O-O Nc6 d5 Ne7",
];

pub struct Book {
    entries: HashMap<u64, Vec<(Move, u32)>>,
}

fn parse_san(p: &mut Pos, san: &str) -> Move {
    let mut list = MoveList::new();
    legal_moves(p, &mut list);

    let s: String = san
        .chars()
        .filter(|&c| !matches!(c, 'x' | '+' | '#' | '!' | '?'))
        .collect();
    if s.is_empty() {
        return Move::NONE;
    }
    if s == "O-O" || s == "O-O-O" {
        let ks = s == "O-O";
        let target_file = if ks { 6 } else { 2 };
        for i in 0..list.n {
            let mv = list.m[i];
            if mv.is_castle() && (mv.to() & 7) == target_file {
                return mv;
            }
        }
        return Move::NONE;
    }

    let bytes = s.as_bytes();
    let (pt, i0) = match bytes[0] {
        b'N' => (KNIGHT, 1),
        b'B' => (BISHOP, 1),
        b'R' => (ROOK, 1),
        b'Q' => (QUEEN, 1),
        b'K' => (KING, 1),
        _ => (PAWN, 0),
    };

    let (main_part, promo) = if let Some(eq_idx) = s.find('=') {
        let pr = match s.as_bytes().get(eq_idx + 1).copied() {
            Some(b'N') => KNIGHT,
            Some(b'B') => BISHOP,
            Some(b'R') => ROOK,
            Some(b'Q') => QUEEN,
            _ => return Move::NONE,
        };
        (&s[..eq_idx], pr)
    } else {
        (s.as_str(), 0)
    };

    if main_part.len() < i0 + 2 {
        return Move::NONE;
    }
    let mb = main_part.as_bytes();
    let len = mb.len();
    let f_ch = mb[len - 2];
    let r_ch = mb[len - 1];
    if !(b'a'..=b'h').contains(&f_ch) || !(b'1'..=b'8').contains(&r_ch) {
        return Move::NONE;
    }
    let to = ((r_ch - b'1') as usize) * 8 + ((f_ch - b'a') as usize);

    let mut df: Option<usize> = None;
    let mut dr: Option<usize> = None;
    for &ch in &mb[i0..len - 2] {
        if (b'a'..=b'h').contains(&ch) {
            df = Some((ch - b'a') as usize);
        } else if (b'1'..=b'8').contains(&ch) {
            dr = Some((ch - b'1') as usize);
        }
    }

    for i in 0..list.n {
        let mv = list.m[i];
        let from = mv.from();
        if mv.to() != to || ptype(p.b[from]) != pt || mv.promo() != promo {
            continue;
        }
        if let Some(f) = df {
            if (from & 7) != f {
                continue;
            }
        }
        if let Some(r) = dr {
            if (from >> 3) != r {
                continue;
            }
        }
        return mv;
    }
    Move::NONE
}

impl Book {
    pub fn build(verbose: bool) -> Self {
        let mut entries: HashMap<u64, Vec<(Move, u32)>> = HashMap::new();
        let mut bp = Pos::default();
        let mut ok = 0usize;
        let mut bad = 0usize;
        let mut total_entries = 0usize;

        for (li, &line) in BOOK_LINES.iter().enumerate() {
            bp.set_fen(START_FEN, None);
            for (ply, tok) in line.split_whitespace().enumerate() {
                let mv = parse_san(&mut bp, tok);
                if mv == Move::NONE {
                    if verbose {
                        println!("BOOK line {}: bad token '{}' at ply {}", li, tok, ply);
                    }
                    bad += 1;
                    break;
                }
                let vec = entries.entry(bp.hash).or_default();
                if let Some(item) = vec.iter_mut().find(|(m, _)| *m == mv) {
                    item.1 += 1;
                } else {
                    vec.push((mv, 1));
                }
                total_entries += 1;
                bp.make(mv, None);
            }
            ok += 1;
        }

        if verbose {
            println!("book: {} lines, {} entries, {} bad", ok, total_entries, bad);
        }
        Self { entries }
    }

    pub fn probe(&self, p: &mut Pos, rng: &mut Rng) -> Move {
        let Some(cand) = self.entries.get(&p.hash) else {
            return Move::NONE;
        };
        let mut legal = MoveList::new();
        legal_moves(p, &mut legal);

        let mut valid: Vec<(Move, u32)> = Vec::new();
        let mut tot = 0u32;
        for &(mv, w) in cand {
            if legal.m[..legal.n].contains(&mv) {
                valid.push((mv, w));
                tot += w;
            }
        }
        if tot == 0 {
            return Move::NONE;
        }
        let mut r = (rng.next() % (tot as u64)) as u32;
        for (mv, w) in valid {
            if r < w {
                return mv;
            }
            r -= w;
        }
        Move::NONE
    }
}