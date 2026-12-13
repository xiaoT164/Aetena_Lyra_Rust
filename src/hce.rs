use std::sync::atomic::Ordering;
use crate::attacks::{bishop_att, queen_att, rook_att, tables};
use crate::board::Pos;
use crate::nnue::{NnueNet, OPT_USE_NNUE};
use crate::types::*;

pub const PAWN_TAB_SZ: usize = 1 << 14;

#[derive(Clone, Copy, Default)]
pub struct PawnEntry {
    pub key: u64,
    pub mg: i32,
    pub eg: i32,
    pub passed: [Bitboard; 2],
}

const PP_MG: [i32; 8] = [0, 5, 10, 18, 34, 60, 100, 0];
const PP_EG: [i32; 8] = [0, 10, 20, 38, 70, 125, 200, 0];

#[inline(always)]
pub fn insufficient_material(pos: &Pos) -> bool {
    (pos.bb[WHITE][PAWN] | pos.bb[BLACK][PAWN]).is_empty()
        && pos.npm[WHITE] <= 330
        && pos.npm[BLACK] <= 330
}

fn eval_pawns(pos: &Pos, pe: &mut PawnEntry) {
    let t = tables();
    let mut mg = 0;
    let mut eg = 0;

    for c in 0..2 {
        let sgn = if c == WHITE { 1 } else { -1 };
        let pawns = pos.bb[c][PAWN];
        let enemy_p = pos.bb[c ^ 1][PAWN];
        let mut cmg = 0;
        let mut ceg = 0;
        let mut passed = Bitboard::EMPTY;

        for f in 0..8 {
            let cnt = (pawns & t.file_bb[f]).popcnt() as i32;
            if cnt == 0 {
                continue;
            }
            if cnt > 1 {
                let pen = 14 * (cnt - 1);
                cmg -= pen;
                ceg -= pen + 4;
            }
            if (pawns & t.adj_files[f]).is_empty() {
                cmg -= 10 * cnt;
                ceg -= 15 * cnt;
            }
        }

        for s in pawns {
            if (enemy_p & t.passed_mask[c][s]).any() || (pawns & t.fwd_file[c][s]).any() {
                continue;
            }
            passed.0 |= 1u64 << s;
            let r = if c == WHITE { s >> 3 } else { 7 - (s >> 3) };
            cmg += PP_MG[r];
            ceg += PP_EG[r];
            let sb = 1u64 << s;
            let nb = ((sb << 1) & !FILE_A) | ((sb >> 1) & !FILE_H);
            if (t.pawn[c ^ 1][s] & pawns).any() || (nb & pawns.0) != 0 {
                cmg += (r as i32) * 5;
                ceg += (r as i32) * 12;
            }
        }

        mg += sgn * cmg;
        eg += sgn * ceg;
        pe.passed[c] = passed;
    }

    pe.mg = mg;
    pe.eg = eg;
}

pub fn evaluate(pos: &Pos, ptab: &mut [PawnEntry], net: Option<&NnueNet>) -> i32 {
    if insufficient_material(pos) {
        return 0;
    }
    if OPT_USE_NNUE.load(Ordering::Relaxed) {
        if let Some(n) = net {
            return pos
                .acc
                .output(n, pos.side, pos.all.popcnt() as usize)
                .clamp(-20000, 20000);
        }
    }

    let t = tables();
    let mut mg = pos.mg;
    let mut eg = pos.eg;

    let pe = &mut ptab[(pos.pawn_key as usize) & (PAWN_TAB_SZ - 1)];
    if pe.key != pos.pawn_key {
        eval_pawns(pos, pe);
        pe.key = pos.pawn_key;
    }
    mg[WHITE] += pe.mg;
    eg[WHITE] += pe.eg;
    let passed_arr = pe.passed;

    let mut atk_units = [0i32; 2];
    let mut atk_cnt = [0i32; 2];
    let mut connected = [false; 2];
    let mut piece_cnt = 0i32;
    let all = pos.all;

    for c in 0..2 {
        let en = c ^ 1;
        let eks = pos.ksq[en];
        let ring = t.king[eks];
        let ep = pos.bb[en][PAWN].0;
        let epa = if en == WHITE {
            ((ep & !FILE_A) << 7) | ((ep & !FILE_H) << 9)
        } else {
            ((ep & !FILE_A) >> 9) | ((ep & !FILE_H) >> 7)
        };
        let area = Bitboard(!(pos.occ[c].0 | epa));
        let own_p = pos.bb[c][PAWN];

        for s in pos.bb[c][KNIGHT] {
            piece_cnt += 1;
            let a = t.knight[s];
            mg[c] += (14 - king_dist(s, eks)) * 2;
            let mb = ((a & area).popcnt() as i32 - 4) * 4;
            mg[c] += mb;
            eg[c] += mb;
            if (a & ring).any() {
                atk_units[c] += 2;
                atk_cnt[c] += 1;
            }
        }

        let bishops = pos.bb[c][BISHOP];
        if bishops.popcnt() >= 2 {
            mg[c] += 28;
            eg[c] += 42;
        }
        for s in bishops {
            piece_cnt += 1;
            let a = bishop_att(s, all);
            mg[c] += 14 - king_dist(s, eks);
            let mb = ((a & area).popcnt() as i32 - 5) * 4;
            mg[c] += mb;
            eg[c] += mb;
            if (a & ring).any() {
                atk_units[c] += 2;
                atk_cnt[c] += 1;
            }
        }

        for s in pos.bb[c][ROOK] {
            piece_cnt += 1;
            let a = rook_att(s, all);
            let f = s & 7;
            let rr = if c == WHITE { s >> 3 } else { 7 - (s >> 3) };
            if (own_p & t.file_bb[f]).is_empty() {
                let bonus = if (pos.bb[en][PAWN] & t.file_bb[f]).any() { 9 } else { 18 };
                mg[c] += bonus;
                eg[c] += bonus;
            }
            if rr == 6 {
                mg[c] += 18;
                eg[c] += 28;
            }
            if (a & pos.bb[c][ROOK]).any() {
                connected[c] = true;
            }
            let mb = (a & area).popcnt() as i32 - 6;
            mg[c] += mb * 3;
            eg[c] += mb * 3 + 1;
            if (a & ring).any() {
                atk_units[c] += 3;
                atk_cnt[c] += 1;
            }
        }

        for s in pos.bb[c][QUEEN] {
            piece_cnt += 1;
            let a = queen_att(s, all);
            mg[c] += (14 - king_dist(s, eks)) * 2;
            let mb = (a & area).popcnt() as i32 - 12;
            mg[c] += mb * 2;
            eg[c] += mb * 2;
            if (a & ring).any() {
                atk_units[c] += 4;
                atk_cnt[c] += 1;
            }
        }

        if connected[c] {
            mg[c] += 15;
            eg[c] += 22;
        }

        let oks = pos.ksq[c];
        for s in passed_arr[c] {
            if (pos.bb[c][ROOK] & t.file_bb[s & 7] & t.fwd_file[c ^ 1][s]).any() {
                eg[c] += 22;
            }
            let r = if c == WHITE { s >> 3 } else { 7 - (s >> 3) };
            if r < 2 {
                continue;
            }
            let stop = if c == WHITE { s + 8 } else { s - 8 };
            if pos.occ[en].contains(stop) {
                mg[c] -= PP_MG[r] / 4;
                eg[c] -= PP_EG[r] / 4;
            } else if pos.occ[c].contains(stop) {
                eg[c] -= PP_EG[r] / 8;
            }
            let d_e = king_dist(eks, stop).min(7);
            let d_o = king_dist(oks, stop).min(7);
            eg[c] += (d_e * 4 - d_o * 2) * (r as i32 - 1) / 2;

            if pos.npm[en] == 0 && (pos.all & t.fwd_file[c][s]).is_empty() {
                let promo = (if c == WHITE { 56 } else { 0 }) + (s & 7);
                let ekd = (((eks >> 3) as i32 - (promo >> 3) as i32).abs())
                    .max(((eks & 7) as i32 - (promo & 7) as i32).abs());
                let tempo = if pos.side == en { 0 } else { 1 };
                if ekd - tempo > 7 - (r as i32) {
                    eg[c] += 350;
                }
            }
        }
    }

    for c in 0..2 {
        let en = c ^ 1;
        let ks = pos.ksq[c];
        let kf = (ks & 7) as isize;
        let kr = if c == WHITE { ks >> 3 } else { 7 - (ks >> 3) };

        if kr <= 1 {
            let own = pos.bb[c][PAWN];
            let opp = pos.bb[en][PAWN];
            for ff in (kf - 1)..=(kf + 1) {
                if !(0..8).contains(&ff) {
                    continue;
                }
                let f = ff as usize;
                let fo = own & t.file_bb[f];
                if fo.is_empty() {
                    mg[c] -= 22;
                } else {
                    let pr = if c == WHITE { fo.lsb() >> 3 } else { 7 - (fo.msb() >> 3) };
                    if pr == 1 {
                        mg[c] += 10;
                    } else if pr == 2 {
                        mg[c] += 4;
                    } else {
                        mg[c] -= 12;
                    }
                }
                let fe = opp & t.file_bb[f];
                if fe.is_empty() {
                    mg[c] -= 10;
                } else {
                    let er = if c == WHITE { fe.lsb() >> 3 } else { 7 - (fe.msb() >> 3) };
                    if er == 2 {
                        mg[c] -= 24;
                    } else if er == 3 {
                        mg[c] -= 12;
                    }
                }
            }
            let c_mask = if c == WHITE { 3 } else { 12 };
            if kr == 0 && (kf == 3 || kf == 4) && (pos.castle & c_mask) == 0 {
                mg[c] -= 35;
            }
        } else if pos.bb[en][QUEEN].any() {
            mg[c] -= 15 + 5 * atk_cnt[en].min(4);
        }

        if atk_cnt[en] >= 2 {
            let u = atk_units[en].min(20);
            mg[c] -= u * u / 2;
        }
    }

    let ph = ((pos.npm[0] + pos.npm[1]) * 256 / 6400).min(256);
    let v_mg = mg[0] - mg[1];
    let v_eg = eg[0] - eg[1];
    let mut v = (v_mg * ph + v_eg * (256 - ph)) / 256;
    if v > 150 || v < -150 {
        let traded = (14 - piece_cnt).max(0);
        v += (if v > 0 { 1 } else { -1 }) * traded * 4;
    }
    (if pos.side == WHITE { v } else { -v }) + 10
            }
