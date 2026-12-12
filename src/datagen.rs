use std::fs::OpenOptions;
use std::io::{self, BufWriter, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;

use crate::board::{legal_moves, Pos, START_FEN};
use crate::hce::insufficient_material;
use crate::nnue::{load_net_mem, NnueNet, NN_FILE_SIZE};
use crate::search::{now_ms, think, Limits, SearchControl, Worker};
use crate::tables::Rng;
use crate::tt::TranspositionTable;
use crate::types::*;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DataRec {
    pub occ: u64,
    pub pcs: [u8; 16],
    pub score: i16,
    pub wdl: u8,
    pub stm: u8,
    pub pad: [u8; 4],
}

const _: () = assert!(std::mem::size_of::<DataRec>() == 32);

impl Default for DataRec {
    fn default() -> Self {
        Self {
            occ: 0,
            pcs: [0; 16],
            score: 0,
            wdl: 0,
            stm: 0,
            pad: [0; 4],
        }
    }
}

fn pack_pos(p: &Pos, white_score: i32) -> DataRec {
    let mut r = DataRec::default();
    r.occ = p.all.0;
    for (i, sq) in p.all.enumerate() {
        let pc = p.b[sq];
        let code = (ptype(pc) - 1) + 6 * pcol(pc);
        r.pcs[i >> 1] |= (code as u8) << ((i & 1) * 4);
    }
    r.score = white_score.clamp(-32000, 32000) as i16;
    r.stm = p.side as u8;
    r
}

fn as_bytes(recs: &[DataRec]) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            recs.as_ptr() as *const u8,
            std::mem::size_of_val(recs),
        )
    }
}

/// Использование: datagen games=1000 nodes=5000 out=data.bin seed=1 rand=8 maxscore=2000 threads=1 [evalfile=net.nnue]
pub fn cmd_datagen(args: &str) {
    let mut games: u64 = 100;
    let mut nodes: u64 = 5000;
    let mut seed: u64 = 1;
    let mut rand_plies: usize = 8;
    let mut max_score: i32 = 2000;
    let mut threads: usize = 1;
    let mut out_path = String::from("data.bin");
    let mut eval_path = String::new();

    for tok in args.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=') {
            match k {
                "games" => games = v.parse().unwrap_or(100),
                "nodes" => nodes = v.parse().unwrap_or(5000),
                "seed" => seed = v.parse().unwrap_or(1),
                "rand" => rand_plies = v.parse().unwrap_or(8),
                "maxscore" => max_score = v.parse().unwrap_or(2000),
                "threads" => threads = v.parse().unwrap_or(1).clamp(1, 64),
                "out" => out_path = v.to_string(),
                "evalfile" => eval_path = v.to_string(),
                _ => {}
            }
        }
    }

    // Загружаем локальную сеть (если указан evalfile), иначе чистый HCE
    let local_net: Option<NnueNet> = if !eval_path.is_empty() {
        match std::fs::read(&eval_path) {
            Ok(bytes) if bytes.len() == NN_FILE_SIZE && load_net_mem(&bytes) => {
                println!("datagen: using net {}", eval_path);
                crate::nnue::get_net().map(|a| *a)
            }
            _ => {
                println!("datagen: cannot load net {}", eval_path);
                return;
            }
        }
    } else {
        None
    };

    let file = match OpenOptions::new().create(true).append(true).open(&out_path) {
        Ok(f) => f,
        Err(_) => {
            println!("datagen: cannot open {}", out_path);
            return;
        }
    };
    let writer = Mutex::new(BufWriter::new(file));

    let done_cnt = AtomicU64::new(0);
    let total_pos = AtomicU64::new(0);
    let wins = AtomicU64::new(0);
    let draws = AtomicU64::new(0);
    let losses = AtomicU64::new(0);
    let t_start = now_ms();

    thread::scope(|scope| {
        for tid in 0..threads {
            let writer_ref = &writer;
            let done_ref = &done_cnt;
            let pos_ref = &total_pos;
            let wins_ref = &wins;
            let draws_ref = &draws;
            let losses_ref = &losses;
            let net_ref = local_net.as_ref();

            thread::Builder::new()
                .stack_size(8 << 20)
                .spawn_scoped(scope, move || {
                    let s = seed
                        .wrapping_add(tid as u64)
                        .wrapping_mul(0x9E3779B97F4A7C15)
                        .wrapping_add(0x1234567);
                    let mut rng = Rng::new(s);
                    for _ in 0..20 {
                        rng.next();
                    }

                    let tt = TranspositionTable::new(16);
                    let mut tt_age = 0u8;
                    let mut workers = vec![Worker::new(0)];
                    let ctrl = SearchControl::new();
                    let mut pos = Pos::default();
                    let mut buf: Vec<DataRec> = Vec::with_capacity(512);

                    loop {
                        if done_ref.load(Ordering::Relaxed) >= games {
                            break;
                        }

                        tt.clear();
                        workers[0].clear_history();
                        pos.set_fen(START_FEN, net_ref);

                        let rp = rand_plies + (rng.next() % 2) as usize;
                        let mut bad = false;
                        for _ in 0..rp {
                            let mut list = MoveList::new();
                            legal_moves(&mut pos, &mut list);
                            if list.n == 0 {
                                bad = true;
                                break;
                            }
                            let mv = list.m[(rng.next() % (list.n as u64)) as usize];
                            pos.make(mv, net_ref);
                        }
                        if bad {
                            continue;
                        }

                        {
                            let mut list = MoveList::new();
                            legal_moves(&mut pos, &mut list);
                            if list.n == 0 {
                                continue;
                            }
                            let mut lim = Limits::default();
                            lim.nodes = nodes * 2;
                            let res = think(
                                &tt,
                                &mut tt_age,
                                &mut workers,
                                &ctrl,
                                &pos,
                                &lim,
                                net_ref,
                                30,
                                1,
                                true,
                                false,
                                false,
                            );
                            if res.score.abs() > 400 {
                                continue;
                            }
                        }

                        buf.clear();
                        let mut result: u8 = 1;
                        let mut win_cnt: i32 = 0;
                        let mut draw_cnt: i32 = 0;
                        let mut ply_cnt: i32 = 0;

                        loop {
                            let mut list = MoveList::new();
                            legal_moves(&mut pos, &mut list);
                            if list.n == 0 {
                                result = if pos.in_check() {
                                    if pos.side == WHITE { 0 } else { 2 }
                                } else {
                                    1
                                };
                                break;
                            }
                            if pos.half >= 100
                                || pos.is_repetition()
                                || insufficient_material(&pos)
                                || ply_cnt >= 400
                            {
                                result = 1;
                                break;
                            }

                            let mut lim = Limits::default();
                            lim.nodes = nodes;
                            let res = think(
                                &tt,
                                &mut tt_age,
                                &mut workers,
                                &ctrl,
                                &pos,
                                &lim,
                                net_ref,
                                30,
                                1,
                                true,
                                false,
                                false,
                            );

                            let sc = res.score;
                            let bm = res.best_move;
                            let ws = if pos.side == WHITE { sc } else { -sc };

                            if !pos.in_check()
                                && bm.is_quiet()
                                && sc.abs() < max_score
                                && sc.abs() < MATE_BOUND
                            {
                                buf.push(pack_pos(&pos, ws));
                            }

                            if sc.abs() >= MATE_BOUND {
                                result = if ws > 0 { 2 } else { 0 };
                                break;
                            }
                            if ws.abs() >= 1000 {
                                let sgn = if ws > 0 { 1 } else { -1 };
                                win_cnt = if win_cnt * sgn > 0 { win_cnt + sgn } else { sgn };
                                if win_cnt.abs() >= 5 {
                                    result = if ws > 0 { 2 } else { 0 };
                                    break;
                                }
                            } else {
                                win_cnt = 0;
                            }
                            if ply_cnt > 80 && ws.abs() <= 10 {
                                draw_cnt += 1;
                                if draw_cnt >= 12 {
                                    result = 1;
                                    break;
                                }
                            } else {
                                draw_cnt = 0;
                            }

                            pos.make(bm, net_ref);
                            ply_cnt += 1;
                        }

                        for rec in &mut buf {
                            rec.wdl = result;
                        }

                        let d = done_ref.fetch_add(1, Ordering::Relaxed) + 1;
                        if d > games {
                            done_ref.fetch_sub(1, Ordering::Relaxed);
                            break;
                        }

                        if !buf.is_empty() {
                            let mut w = writer_ref.lock().unwrap();
                            let _ = w.write_all(as_bytes(&buf));
                            let _ = w.flush();
                        }

                        let tp = pos_ref.fetch_add(buf.len() as u64, Ordering::Relaxed) + buf.len() as u64;
                        let (wc, dc, lc) = match result {
                            2 => (wins_ref.fetch_add(1, Ordering::Relaxed) + 1, draws_ref.load(Ordering::Relaxed), losses_ref.load(Ordering::Relaxed)),
                            0 => (wins_ref.load(Ordering::Relaxed), draws_ref.load(Ordering::Relaxed), losses_ref.fetch_add(1, Ordering::Relaxed) + 1),
                            _ => (wins_ref.load(Ordering::Relaxed), draws_ref.fetch_add(1, Ordering::Relaxed) + 1, losses_ref.load(Ordering::Relaxed)),
                        };

                        if d % 10 == 0 || d == games {
                            let ms = (now_ms() - t_start).max(1);
                            println!(
                                "datagen: games {}/{}  positions {}  (W {} D {} L {})  {:.1} pos/s",
                                d,
                                games,
                                tp,
                                wc,
                                dc,
                                lc,
                                (tp as f64) * 1000.0 / (ms as f64)
                            );
                            let _ = io::stdout().flush();
                        }
                    }
                })
                .expect("Failed to spawn datagen thread");
        }
    });

    println!(
        "datagen: finished, {} positions written to {}",
        total_pos.load(Ordering::Relaxed),
        out_path
    );
    let _ = io::stdout().flush();
}

pub fn cmd_nnue_check() {
    let net_arc = match crate::nnue::get_net() {
        Some(n) => n,
        None => {
            println!("nnuecheck: no net loaded (setoption name EvalFile value <path>)");
            let _ = io::stdout().flush();
            return;
        }
    };
    let net = Some(net_arc.as_ref());

    const FENS: [&str; 5] = [
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
        "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
    ];

    let mut p = Pos::default();
    let mut rng = Rng::new(0x123456789ABCDEF0);
    let mut checks = 0u64;
    let mut bad = 0u64;

    for g in 0..200 {
        p.set_fen(FENS[g % 5], net);
        for _ply in 0..120 {
            let mut list = MoveList::new();
            legal_moves(&mut p, &mut list);
            if list.n == 0 {
                break;
            }
            let mv = list.m[(rng.next() % (list.n as u64)) as usize];
            let before = p.acc;
            p.make(mv, net);
            let inc = p.acc;
            p.refresh_acc(net);
            if inc != p.acc {
                bad += 1;
            }
            checks += 1;

            p.unmake(net);
            if before != p.acc {
                bad += 1;
                p.refresh_acc(net);
            }
            checks += 1;

            p.make(mv, net);
            if p.st.len() > 900 {
                break;
            }
        }
    }

    println!(
        "nnuecheck: {} checks, {} mismatches -> {}",
        checks,
        bad,
        if bad != 0 { "FAIL" } else { "OK" }
    );
    let _ = io::stdout().flush();
}