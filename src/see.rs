use crate::attacks::{bishop_att, rook_att};
use crate::board::Pos;
use crate::types::*;

pub fn see(pos: &Pos, mv: Move) -> i32 {
    let from = mv.from();
    let to = mv.to();
    let promo = mv.promo();

    let mut gain = [0i32; 32];
    let mut d = 0usize;
    let mut occ = pos.all;

    let victim = if mv.is_ep() { PAWN } else { ptype(pos.b[to]) };
    gain[0] = SEE_VAL[victim];
    if mv.is_ep() {
        let ep_cap = if pos.side == WHITE { to - 8 } else { to + 8 };
        occ.0 ^= 1u64 << ep_cap;
    }

    let mut attacker = ptype(pos.b[from]);
    if promo != 0 {
        gain[0] += SEE_VAL[promo] - SEE_VAL[PAWN];
        attacker = promo;
    }
    occ.0 ^= 1u64 << from;

    let mut att = pos.attackers_to(to, occ) & occ;
    let bq = pos.bb[0][BISHOP] | pos.bb[1][BISHOP] | pos.bb[0][QUEEN] | pos.bb[1][QUEEN];
    let rq = pos.bb[0][ROOK] | pos.bb[1][ROOK] | pos.bb[0][QUEEN] | pos.bb[1][QUEEN];
    let mut stm = pos.side ^ 1;

    while d < 30 {
        let mine = att & pos.occ[stm];
        if mine.is_empty() {
            break;
        }
        let mut next_att = 0;
        let mut sub = Bitboard::EMPTY;
        for pt in PAWN..=KING {
            sub = mine & pos.bb[stm][pt];
            if sub.any() {
                next_att = pt;
                break;
            }
        }
        d += 1;
        gain[d] = SEE_VAL[attacker] - gain[d - 1];
        if (-gain[d - 1]).max(gain[d]) < 0 {
            break;
        }
        occ.0 ^= sub.0 & sub.0.wrapping_neg();
        if next_att == PAWN || next_att == BISHOP || next_att == QUEEN {
            att |= bishop_att(to, occ) & bq;
        }
        if next_att == ROOK || next_att == QUEEN {
            att |= rook_att(to, occ) & rq;
        }
        att &= occ;
        attacker = next_att;
        stm ^= 1;
    }

    while d > 0 {
        d -= 1;
        gain[d] = -((-gain[d]).max(gain[d + 1]));
    }
    gain[0]
}