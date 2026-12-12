use std::sync::OnceLock;
use crate::types::*;

#[derive(Clone, Copy, Default)]
pub struct Magic {
    pub mask: u64,
    pub magic: u64,
    pub shift: u32,
    pub offset: usize,
}

pub struct AttackTables {
    pub knight: [Bitboard; 64],
    pub king: [Bitboard; 64],
    pub pawn: [[Bitboard; 64]; 2],
    pub file_bb: [Bitboard; 8],
    pub adj_files: [Bitboard; 8],
    pub passed_mask: [[Bitboard; 64]; 2],
    pub fwd_file: [[Bitboard; 64]; 2],
    pub r_magic: [Magic; 64],
    pub b_magic: [Magic; 64],
    pub rook_table: Vec<Bitboard>,
    pub bishop_table: Vec<Bitboard>,
}

static ATTACKS: OnceLock<AttackTables> = OnceLock::new();

#[inline(always)]
pub fn tables() -> &'static AttackTables {
    ATTACKS.get().expect("Attack tables not initialized")
}

#[inline(always)]
pub fn rook_att(sq: usize, occ: Bitboard) -> Bitboard {
    let t = tables();
    let m = &t.r_magic[sq];
    let idx = ((occ.0 & m.mask).wrapping_mul(m.magic)) >> m.shift;
    t.rook_table[m.offset + idx as usize]
}

#[inline(always)]
pub fn bishop_att(sq: usize, occ: Bitboard) -> Bitboard {
    let t = tables();
    let m = &t.b_magic[sq];
    let idx = ((occ.0 & m.mask).wrapping_mul(m.magic)) >> m.shift;
    t.bishop_table[m.offset + idx as usize]
}

#[inline(always)]
pub fn queen_att(sq: usize, occ: Bitboard) -> Bitboard {
    rook_att(sq, occ) | bishop_att(sq, occ)
}

const ROOK_MAGICS: [u64; 64] = [
    0x008000908064c000, 0x0040200040001000, 0x0180100080a0010a, 0x8880041000800800,
    0x1200100201200804, 0x0200020004011008, 0x2180010000800600, 0x0200005088210204,
    0x0400800040008021, 0x0400400020005000, 0x8240801000200080, 0x8611001004200900,
    0x008180800c001800, 0x0100800200800400, 0x0a02000102000408, 0x8020802300104280,
    0x0080004000402000, 0xe010104000402000, 0x0800808010002000, 0xa280210008100100,
    0x0001818014000800, 0xa002010100080400, 0x0080240001020870, 0x0001020004048845,
    0x0081826280004004, 0x2020810900284000, 0x0200100080802000, 0x0200080080100080,
    0x8083080100100500, 0x4406000901000400, 0x0005020080800100, 0x0090204200008114,
    0x0010400094800420, 0x0900804000802002, 0x0201001841002000, 0x4100080080801000,
    0x4540040080800800, 0x0002001004040020, 0x0281195814001002, 0x1240800040800100,
    0x0880042000524004, 0x02c080410206002c, 0x0801200241050010, 0x8400080010008080,
    0x0008000500090010, 0x0082009084020008, 0x4012000108020004, 0x9000104d08860004,
    0x2004204114800100, 0x0148802112400300, 0x0202842000100880, 0x001b080080900080,
    0x001a002008100600, 0x0004008004020080, 0x5181000600040300, 0x0000044401128a00,
    0x8044110480002441, 0x2008110084402202, 0x90806005090010c1, 0x000420310a004a42,
    0x0023001004020801, 0x0882001008040102, 0x000230088118020c, 0x0000019025040042,
];

const BISHOP_MAGICS: [u64; 64] = [
    0x0045010808008680, 0x2002080204004898, 0x0210009a10400006, 0x0824050200810200,
    0x0006061105004090, 0x00010108c0000000, 0x0814040282104004, 0x0012012201106800,
    0x10823014100c1040, 0x0080c2088802808c, 0x0281108410404000, 0x0101212041826200,
    0x0020141028221058, 0x2201020202200202, 0x000082a801482000, 0x0000008401411044,
    0x0007103014300404, 0x0002091110010100, 0x42140012040c0808, 0x0800808802004020,
    0x90c4004210140000, 0x0800200900a01000, 0x00d0400201108810, 0x80820183814412a0,
    0x00a01008202202b4, 0x01c2021a09500402, 0x0084440208042400, 0x800400400c090100,
    0xba10040010802100, 0xd182009006005000, 0x5011021001009004, 0x0020420200510400,
    0x0292104000468800, 0x00043009091c0500, 0x0280441000020025, 0x0042820080080080,
    0x0440101010010040, 0x1000900100808080, 0x0108108120089800, 0x0044010200012682,
    0xc002500420900400, 0x0040482210710800, 0x0002060024000200, 0x0281020a44000800,
    0xa0021200a4000200, 0x0001301000840840, 0x2868500108444220, 0x0004111041000200,
    0x8044020842080200, 0x0000220104210200, 0x0000021201044000, 0x0000280884040028,
    0x4012114010858003, 0x0000081004082b88, 0x3892700508208002, 0x00220a041b060400,
    0x0812020284014881, 0x010434a282103100, 0x0490400824020800, 0x4a20002c00208800,
    0x000000a011020200, 0x4002940a02482202, 0x5100100202140406, 0x02102000840540c1,
];

fn slide_att(sq: usize, occ: u64, rook: bool) -> u64 {
    const RD: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    const BD: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
    let dirs = if rook { &RD } else { &BD };
    let mut a = 0u64;
    for &(dr, df) in dirs {
        let mut r = (sq >> 3) as i32 + dr;
        let mut f = (sq & 7) as i32 + df;
        while (0..8).contains(&r) && (0..8).contains(&f) {
            let s = (r * 8 + f) as usize;
            a |= 1u64 << s;
            if (occ & (1u64 << s)) != 0 {
                break;
            }
            r += dr;
            f += df;
        }
    }
    a
}

fn init_magics(magics_arr: &[u64; 64], rook: bool, table_size: usize) -> ([Magic; 64], Vec<Bitboard>) {
    let mut m_out = [Magic::default(); 64];
    let mut table = vec![Bitboard::EMPTY; table_size];
    let mut offset = 0usize;

    for sq in 0..64 {
        let rk = sq >> 3;
        let fl = sq & 7;
        let edges = ((RANK_1 | RANK_8) & !(RANK_1 << (8 * rk))) | ((FILE_A | FILE_H) & !(FILE_A << fl));
        let mask = slide_att(sq, 0, rook) & !edges;
        let shift = 64 - mask.count_ones();
        let magic = magics_arr[sq];

        m_out[sq] = Magic { mask, magic, shift, offset };

        let mut b = 0u64;
        let mut size = 0usize;
        loop {
            let idx = (b.wrapping_mul(magic) >> shift) as usize;
            table[offset + idx] = Bitboard(slide_att(sq, b, rook));
            size += 1;
            b = b.wrapping_sub(mask) & mask;
            if b == 0 {
                break;
            }
        }
        offset += size;
    }
    (m_out, table)
}

pub fn init_attacks() {
    ATTACKS.get_or_init(|| {
        const ND: [(i32, i32); 8] = [(2, 1), (2, -1), (-2, 1), (-2, -1), (1, 2), (1, -2), (-1, 2), (-1, -2)];
        const KD: [(i32, i32); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

        let mut knight = [Bitboard::EMPTY; 64];
        let mut king = [Bitboard::EMPTY; 64];
        let mut pawn = [[Bitboard::EMPTY; 64]; 2];

        for sq in 0..64 {
            let r = (sq >> 3) as i32;
            let f = (sq & 7) as i32;
            for i in 0..8 {
                let (rr, ff) = (r + ND[i].0, f + ND[i].1);
                if (0..8).contains(&rr) && (0..8).contains(&ff) {
                    knight[sq].0 |= 1u64 << (rr * 8 + ff);
                }
                let (rr, ff) = (r + KD[i].0, f + KD[i].1);
                if (0..8).contains(&rr) && (0..8).contains(&ff) {
                    king[sq].0 |= 1u64 << (rr * 8 + ff);
                }
            }
            for df in [-1i32, 1i32] {
                if !(0..8).contains(&(f + df)) {
                    continue;
                }
                if r < 7 {
                    pawn[WHITE][sq].0 |= 1u64 << ((r + 1) * 8 + f + df);
                }
                if r > 0 {
                    pawn[BLACK][sq].0 |= 1u64 << ((r - 1) * 8 + f + df);
                }
            }
        }

        let mut file_bb = [Bitboard::EMPTY; 8];
        let mut adj_files = [Bitboard::EMPTY; 8];
        for f in 0..8 {
            file_bb[f] = Bitboard(FILE_A << f);
            let left = if f > 0 { FILE_A << (f - 1) } else { 0 };
            let right = if f < 7 { FILE_A << (f + 1) } else { 0 };
            adj_files[f] = Bitboard(left | right);
        }

        let mut passed_mask = [[Bitboard::EMPTY; 64]; 2];
        let mut fwd_file = [[Bitboard::EMPTY; 64]; 2];
        for sq in 0..64 {
            let r = sq >> 3;
            let f = sq & 7;
            for rr in (r + 1)..8 {
                fwd_file[WHITE][sq].0 |= 1u64 << (rr * 8 + f);
                for ff in f.saturating_sub(1)..=(f + 1).min(7) {
                    passed_mask[WHITE][sq].0 |= 1u64 << (rr * 8 + ff);
                }
            }
            for rr in 0..r {
                fwd_file[BLACK][sq].0 |= 1u64 << (rr * 8 + f);
                for ff in f.saturating_sub(1)..=(f + 1).min(7) {
                    passed_mask[BLACK][sq].0 |= 1u64 << (rr * 8 + ff);
                }
            }
        }

        let (r_magic, rook_table) = init_magics(&ROOK_MAGICS, true, 102400);
        let (b_magic, bishop_table) = init_magics(&BISHOP_MAGICS, false, 5248);

        AttackTables {
            knight,
            king,
            pawn,
            file_bb,
            adj_files,
            passed_mask,
            fwd_file,
            r_magic,
            b_magic,
            rook_table,
            bishop_table,
        }
    });
}