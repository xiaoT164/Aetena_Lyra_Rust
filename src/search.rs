use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::thread;
use std::time::Instant;

use crate::board::{legal_moves, Pos};
use crate::hce::{evaluate, PawnEntry, PAWN_TAB_SZ};
use crate::nnue::NnueNet;
use crate::see::see;
use crate::tables::stab;
use crate::tt::{from_tt, to_tt, TranspositionTable, TT_EXACT, TT_LOWER, TT_UPPER};
use crate::types::*;

static EPOCH: OnceLock<Instant> = OnceLock::new();

#[inline(always)]
pub fn now_ms() -> i64 {
    let start = EPOCH.get_or_init(Instant::now);
    Instant::now().duration_since(*start).as_millis() as i64
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub depth: i32,
    pub movetime: i64,
    pub wtime: i64,
    pub btime: i64,
    pub winc: i64,
    pub binc: i64,
    pub nodes: u64,
    pub movestogo: i32,
    pub infinite: bool,
    pub ponder: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: 64,
            movetime: -1,
            wtime: -1,
            btime: -1,
            winc: 0,
            binc: 0,
            nodes: 0,
            movestogo: 0,
            infinite: false,
            ponder: false,
        }
    }
}

pub struct SearchResult {
    pub best_move: Move,
    pub score: i32,
    pub nodes: u64,
}

pub struct SearchControl {
    pub stopped: AtomicBool,
    pub infinite: AtomicBool,
    pub stop_req: AtomicBool,
    pub main_completed_depth: AtomicI32,
    pub soft_limit: AtomicI64,
    pub hard_limit: AtomicI64,
    pub t0: AtomicI64,
}

impl SearchControl {
    pub fn new() -> Self {
        Self {
            stopped: AtomicBool::new(false),
            infinite: AtomicBool::new(false),
            stop_req: AtomicBool::new(false),
            main_completed_depth: AtomicI32::new(0),
            soft_limit: AtomicI64::new(-1),
            hard_limit: AtomicI64::new(-1),
            t0: AtomicI64::new(0),
        }
    }

    #[inline(always)]
    pub fn elapsed_ms(&self) -> i64 {
        (now_ms() - self.t0.load(Ordering::Relaxed)).max(0)
    }

    pub fn compute_limits(&self, lim: &Limits, side: usize, move_overhead: i64) {
        let mut soft = -1i64;
        let mut hard = -1i64;
        if lim.movetime > 0 {
            soft = (lim.movetime - move_overhead).max(1);
            hard = soft;
        } else if lim.wtime >= 0 || lim.btime >= 0 {
            let rem = if side == WHITE { lim.wtime } else { lim.btime }.max(0);
            let inc = if side == WHITE { lim.winc } else { lim.binc }.max(0);
            let mtg = if lim.movestogo > 0 {
                lim.movestogo.min(40) as i64
            } else if rem < 5000 {
                10
            } else {
                24
            };
            let base = rem / mtg + inc * 3 / 4;
            soft = base.min(rem * 55 / 100);
            hard = (base * 3).min(rem * 40 / 100);
            let ov = move_overhead.min(rem / 20);
            soft = (soft - ov).max(2);
            hard = (hard - ov).max(soft);
        }
        self.soft_limit.store(soft, Ordering::Relaxed);
        self.hard_limit.store(hard, Ordering::Relaxed);
    }
}

pub struct Worker {
    pub id: usize,
    pub pos: Pos,
    pub nodes: u64,
    pub killers: [[Move; 2]; MAX_PLY],
    pub counter_moves: [[Move; 64]; 64],
    pub hist: [[[i32; 64]; 64]; 2],
    pub eval_stack: [i32; MAX_PLY],
    pub pv_table: [[Move; MAX_PLY]; MAX_PLY],
    pub pv_len: [usize; MAX_PLY],
    pub pawn_tab: Vec<PawnEntry>,
}

impl Worker {
    pub fn new(id: usize) -> Box<Self> {
        Box::new(Self {
            id,
            pos: Pos::default(),
            nodes: 0,
            killers: [[Move::NONE; 2]; MAX_PLY],
            counter_moves: [[Move::NONE; 64]; 64],
            hist: [[[0; 64]; 64]; 2],
            eval_stack: [-INF; MAX_PLY],
            pv_table: [[Move::NONE; MAX_PLY]; MAX_PLY],
            pv_len: [0; MAX_PLY],
            pawn_tab: vec![PawnEntry::default(); PAWN_TAB_SZ],
        })
    }

    pub fn clear_history(&mut self) {
        self.hist = [[[0; 64]; 64]; 2];
        self.counter_moves = [[Move::NONE; 64]; 64];
        self.killers = [[Move::NONE; 2]; MAX_PLY];
    }

    pub fn prepare(&mut self, pos: &Pos) {
        self.pos = pos.clone();
        self.nodes = 0;
        self.killers = [[Move::NONE; 2]; MAX_PLY];
        self.pv_table = [[Move::NONE; MAX_PLY]; MAX_PLY];
        self.pv_len = [0; MAX_PLY];
        self.eval_stack = [-INF; MAX_PLY];
    }
}

struct SearchCtx<'a> {
    tt: &'a TranspositionTable,
    ctrl: &'a SearchControl,
    net: Option<&'a NnueNet>,
    node_limit: u64,
    tt_age: u8,
    node_counters: &'a [AtomicU64],
}

#[inline(always)]
fn check_time(w: &Worker, ctx: &SearchCtx) {
    if w.id != 0 || ctx.ctrl.infinite.load(Ordering::Relaxed) {
        return;
    }
    if ctx.node_limit > 0 && w.nodes >= ctx.node_limit {
        ctx.ctrl.stopped.store(true, Ordering::Relaxed);
        return;
    }
    let hard = ctx.ctrl.hard_limit.load(Ordering::Relaxed);
    if hard > 0
        && ctx.ctrl.main_completed_depth.load(Ordering::Relaxed) >= 1
        && ctx.ctrl.elapsed_ms() >= hard
    {
        ctx.ctrl.stopped.store(true, Ordering::Relaxed);
    }
}

fn score_moves(w: &Worker, list: &mut MoveList, tt_move: Move, prev_move: Move, ply: usize) {
    let pos = &w.pos;
    let cm = if prev_move != Move::NONE {
        w.counter_moves[prev_move.from()][prev_move.to()]
    } else {
        Move::NONE
    };

    for i in 0..list.n {
        let mv = list.m[i];
        let s = if mv == tt_move {
            3_000_000
        } else {
            let mut base = if mv.is_cap() {
                let victim = if mv.is_ep() { PAWN } else { ptype(pos.b[mv.to()]) };
                let att = ptype(pos.b[mv.from()]);
                let mut cs = 1_000_000 + (victim as i32) * 16 - (att as i32);
                if SEE_VAL[att] > SEE_VAL[victim] && see(pos, mv) < 0 {
                    cs -= 600_000;
                }
                cs
            } else if mv == w.killers[ply][0] {
                900_000
            } else if mv == w.killers[ply][1] {
                800_000
            } else if mv == cm {
                750_000
            } else {
                w.hist[pos.side][mv.from()][mv.to()]
            };

            let pr = mv.promo();
            if pr != 0 {
                base = if pr == QUEEN {
                    base + 1_200_000
                } else {
                    -100_000 + (pr as i32)
                };
            }
            base
        };
        list.sc[i] = s;
    }
}

fn qsearch(w: &mut Worker, ctx: &SearchCtx, mut alpha: i32, beta: i32, ply: usize) -> i32 {
    w.nodes += 1;
    ctx.node_counters[w.id].store(w.nodes, Ordering::Relaxed);
    if (w.nodes & 2047) == 0 {
        check_time(w, ctx);
    }
    if ctx.ctrl.stopped.load(Ordering::Relaxed) {
        return 0;
    }

    w.pv_len[ply] = ply;
    if ply > 0 && w.pos.half >= 4 && w.pos.is_repetition() {
        return 0;
    }
    if ply >= MAX_PLY - 2 {
        return evaluate(&w.pos, &mut w.pawn_tab, ctx.net);
    }

    let pv_node = beta - alpha > 1;
    let in_chk = w.pos.in_check();
    let mut tt_move = Move::NONE;
    if let Some((tm, ts, _, tf)) = ctx.tt.probe(w.pos.hash) {
        tt_move = tm;
        if !pv_node {
            let s = from_tt(ts, ply as i32);
            if tf == TT_EXACT || (tf == TT_LOWER && s >= beta) || (tf == TT_UPPER && s <= alpha) {
                return s;
            }
        }
    }

    let orig_alpha = alpha;
    let mut best = -INF;
    let mut stand_pat = -INF;
    if !in_chk {
        stand_pat = evaluate(&w.pos, &mut w.pawn_tab, ctx.net);
        best = stand_pat;
        if best >= beta {
            return best;
        }
        if best > alpha {
            alpha = best;
        }
    }

    let mut list = MoveList::new();
    w.pos.gen(&mut list, !in_chk);
    score_moves(w, &mut list, tt_move, Move::NONE, ply);

    let mut legal = 0;
    let mut best_move = Move::NONE;

    for i in 0..list.n {
        list.pick_move(i);
        let mv = list.m[i];
        let promo = mv.promo() != 0;
        if !in_chk && !promo {
            let victim = if mv.is_cap() {
                if mv.is_ep() { PAWN } else { ptype(w.pos.b[mv.to()]) }
            } else {
                0
            };
            if stand_pat + SEE_VAL[victim] + 200 < alpha {
                continue;
            }
            if SEE_VAL[ptype(w.pos.b[mv.from()])] > SEE_VAL[victim] && see(&w.pos, mv) < 0 {
                continue;
            }
        }

        w.pos.make(mv, ctx.net);
        if w.pos.attacked(w.pos.ksq[w.pos.side ^ 1], w.pos.side) {
            w.pos.unmake(ctx.net);
            continue;
        }
        legal += 1;
        let sc = -qsearch(w, ctx, -beta, -alpha, ply + 1);
        w.pos.unmake(ctx.net);

        if ctx.ctrl.stopped.load(Ordering::Relaxed) {
            return 0;
        }
        if sc > best {
            best = sc;
            best_move = mv;
            if sc > alpha {
                alpha = sc;
                if alpha >= beta {
                    break;
                }
            }
        }
    }

    if in_chk && legal == 0 {
        return -MATE + (ply as i32);
    }
    let flag = if best >= beta {
        TT_LOWER
    } else if best > orig_alpha {
        TT_EXACT
    } else {
        TT_UPPER
    };
    ctx.tt.store(w.pos.hash, best_move, to_tt(best, ply as i32), 0, flag, ctx.tt_age);
    best
}

fn search(
    w: &mut Worker,
    ctx: &SearchCtx,
    mut depth: i32,
    mut alpha: i32,
    mut beta: i32,
    ply: usize,
    allow_null: bool,
    prev_move: Move,
) -> i32 {
    w.pv_len[ply] = ply;
    let pv_node = beta - alpha > 1;

    if ply > 0 && (w.pos.is_repetition() || (w.pos.half >= 100 && !w.pos.in_check())) {
        let ev = evaluate(&w.pos, &mut w.pawn_tab, ctx.net);
        if ev > 80 {
            return -20;
        }
        if ev < -80 {
            return 25;
        }
        return 0;
    }
    if ply >= MAX_PLY - 2 {
        return evaluate(&w.pos, &mut w.pawn_tab, ctx.net);
    }

    let in_chk = w.pos.in_check();
    if in_chk {
        depth += 1;
    }
    if depth <= 0 {
        return qsearch(w, ctx, alpha, beta, ply);
    }

    w.nodes += 1;
    ctx.node_counters[w.id].store(w.nodes, Ordering::Relaxed);
    if (w.nodes & 2047) == 0 {
        check_time(w, ctx);
    }
    if ctx.ctrl.stopped.load(Ordering::Relaxed) {
        return 0;
    }

    if ply > 0 {
        alpha = alpha.max(-MATE + (ply as i32));
        beta = beta.min(MATE - (ply as i32) - 1);
        if alpha >= beta {
            return alpha;
        }
    }

    let mut tt_move = Move::NONE;
    if let Some((tm, ts, td, tf)) = ctx.tt.probe(w.pos.hash) {
        tt_move = tm;
        if ply > 0 && !pv_node && td >= depth {
            let s = from_tt(ts, ply as i32);
            if tf == TT_EXACT || (tf == TT_LOWER && s >= beta) || (tf == TT_UPPER && s <= alpha) {
                return s;
            }
        }
    }
    if tt_move == Move::NONE && depth >= 4 {
        depth -= 1;
    }

    let static_eval = if in_chk {
        -INF
    } else {
        evaluate(&w.pos, &mut w.pawn_tab, ctx.net)
    };
    w.eval_stack[ply] = static_eval;
    let improving = !in_chk && ply >= 2 && w.eval_stack[ply - 2] != -INF && static_eval > w.eval_stack[ply - 2];

    if !pv_node && !in_chk {
        let rfp_margin = if improving { 70 } else { 90 } * depth;
        if depth <= 6 && beta.abs() < MATE_BOUND && static_eval - rfp_margin >= beta {
            return static_eval - rfp_margin;
        }
        if depth <= 2 && static_eval + 260 + 160 * (depth - 1) <= alpha {
            let v = qsearch(w, ctx, alpha, beta, ply);
            if v <= alpha {
                return v;
            }
            if ctx.ctrl.stopped.load(Ordering::Relaxed) {
                return 0;
            }
        }
        if allow_null && depth >= 3 && w.pos.npm[w.pos.side] > 0 && static_eval >= beta {
            let r = 3 + depth / 4 + ((static_eval - beta) / 200).min(3);
            w.pos.make_null();
            let s = -search(w, ctx, depth - 1 - r, -beta, -beta + 1, ply + 1, false, Move::NONE);
            w.pos.unmake_null();
            if ctx.ctrl.stopped.load(Ordering::Relaxed) {
                return 0;
            }
            if s >= beta {
                return if s >= MATE_BOUND { beta } else { s };
            }
        }
    }

    let mut list = MoveList::new();
    w.pos.gen(&mut list, false);
    score_moves(w, &mut list, tt_move, prev_move, ply);

    let orig_alpha = alpha;
    let mut best = -INF;
    let mut legal = 0usize;
    let mut quiet_cnt = 0i32;
    let mut best_move = Move::NONE;
    let mut quiets = [Move::NONE; 64];
    let mut nq = 0usize;

    let can_futility =
        !pv_node && !in_chk && depth <= 3 && alpha.abs() < MATE_BOUND && static_eval + 120 * depth <= alpha;
    let lmp_limit = (3 + depth * depth) / if improving { 1 } else { 2 };
    let lmr = &stab().lmr;
    let us = w.pos.side;

    for i in 0..list.n {
        list.pick_move(i);
        let mv = list.m[i];
        let quiet = mv.is_quiet();
        if quiet {
            quiet_cnt += 1;
        }

        if !pv_node && !in_chk && legal > 0 && best > -MATE_BOUND {
            if quiet {
                if depth <= 6
                    && quiet_cnt > lmp_limit
                    && mv != w.killers[ply][0]
                    && mv != w.killers[ply][1]
                {
                    continue;
                }
                if depth <= 6 && see(&w.pos, mv) < -25 * depth {
                    continue;
                }
            } else if depth <= 5 && mv.promo() == 0 && see(&w.pos, mv) < -90 * depth {
                continue;
            }
        }

        w.pos.make(mv, ctx.net);
        if w.pos.attacked(w.pos.ksq[w.pos.side ^ 1], w.pos.side) {
            w.pos.unmake(ctx.net);
            continue;
        }
        legal += 1;
        let chk = w.pos.in_check();
        if can_futility && legal > 1 && quiet && !chk && mv != w.killers[ply][0] {
            w.pos.unmake(ctx.net);
            continue;
        }

        let nd = depth - 1;
        let sc = if legal == 1 {
            -search(w, ctx, nd, -beta, -alpha, ply + 1, true, mv)
        } else {
            let mut red = 0;
            if depth >= 3 && legal > 2 && quiet && !in_chk {
                red = lmr[(depth as usize).min(63)][legal.min(63)];
                if !improving {
                    red += 1;
                }
                if pv_node {
                    red -= 1;
                }
                if chk {
                    red -= 1;
                }
                if mv == w.killers[ply][0] || mv == w.killers[ply][1] {
                    red -= 1;
                }
                red -= w.hist[us][mv.from()][mv.to()] / 6000;
                red = red.clamp(0, (nd - 1).max(0));
            }
            let mut s = -search(w, ctx, nd - red, -alpha - 1, -alpha, ply + 1, true, mv);
            if s > alpha && red > 0 {
                s = -search(w, ctx, nd, -alpha - 1, -alpha, ply + 1, true, mv);
            }
            if s > alpha && s < beta {
                s = -search(w, ctx, nd, -beta, -alpha, ply + 1, true, mv);
            }
            s
        };

        w.pos.unmake(ctx.net);
        if ctx.ctrl.stopped.load(Ordering::Relaxed) {
            return 0;
        }

        if sc > best {
            best = sc;
            best_move = mv;
            if sc > alpha {
                alpha = sc;
                w.pv_table[ply][ply] = mv;
                let child_len = w.pv_len[ply + 1];
                for j in (ply + 1)..child_len {
                    w.pv_table[ply][j] = w.pv_table[ply + 1][j];
                }
                w.pv_len[ply] = (ply + 1).max(child_len);

                if alpha >= beta {
                    if quiet {
                        if w.killers[ply][0] != mv {
                            w.killers[ply][1] = w.killers[ply][0];
                            w.killers[ply][0] = mv;
                        }
                        if prev_move != Move::NONE {
                            w.counter_moves[prev_move.from()][prev_move.to()] = mv;
                        }
                        let bonus = (depth * depth).min(400);
                        let h = &mut w.hist[us][mv.from()][mv.to()];
                        *h += bonus - *h * bonus / 16384;
                        for k in 0..nq {
                            let qm = quiets[k];
                            let hh = &mut w.hist[us][qm.from()][qm.to()];
                            *hh -= bonus + *hh * bonus / 16384;
                        }
                    }
                    break;
                }
            }
        }
        if quiet && nq < 64 {
            quiets[nq] = mv;
            nq += 1;
        }
    }

    if legal == 0 {
        return if in_chk { -MATE + (ply as i32) } else { 0 };
    }
    let flag = if best >= beta {
        TT_LOWER
    } else if best > orig_alpha {
        TT_EXACT
    } else {
        TT_UPPER
    };
    ctx.tt.store(w.pos.hash, best_move, to_tt(best, ply as i32), depth, flag, ctx.tt_age);
    best
}

pub fn think(
    tt: &TranspositionTable,
    tt_age: &mut u8,
    workers: &mut [Box<Worker>],
    ctrl: &SearchControl,
    root_pos: &Pos,
    lim: &Limits,
    net: Option<&NnueNet>,
    move_overhead: i64,
    num_threads: usize,
    bench_mode: bool,
    opt_ponder: bool,
    print_bestmove: bool,
) -> SearchResult {
    *tt_age = tt_age.wrapping_add(1);
    let age = *tt_age;

    ctrl.t0.store(now_ms(), Ordering::Relaxed);
    ctrl.stopped.store(false, Ordering::Relaxed);
    ctrl.main_completed_depth.store(0, Ordering::Relaxed);
    ctrl.infinite.store(lim.infinite || lim.ponder, Ordering::Relaxed);
    ctrl.compute_limits(lim, root_pos.side, move_overhead);

    let lim_depth = lim.depth.min((MAX_PLY as i32) - 5);
    let mut pos_copy = root_pos.clone();
    let mut root_moves = MoveList::new();
    legal_moves(&mut pos_copy, &mut root_moves);
    if root_moves.n == 0 {
        if print_bestmove && !bench_mode {
            println!("bestmove 0000");
            let _ = io::stdout().flush();
        }
        return SearchResult {
            best_move: Move::NONE,
            score: 0,
            nodes: 0,
        };
    }

    let nt = num_threads.clamp(1, workers.len().min(16));
    for i in 0..nt {
        workers[i].prepare(root_pos);
    }

    let node_counters: Vec<AtomicU64> = (0..nt).map(|_| AtomicU64::new(0)).collect();
    let ctx = SearchCtx {
        tt,
        ctrl,
        net,
        node_limit: lim.nodes,
        tt_age: age,
        node_counters: &node_counters,
    };

    let (main_slice, helper_slice) = workers[..nt].split_at_mut(1);
    let mw = &mut main_slice[0];

    let mut best_move = root_moves.m[0];
    let mut root_pv = [Move::NONE; MAX_PLY];
    let mut root_pv_len = 0usize;
    let mut prev_score = 0i32;
    let mut prev_best = Move::NONE;
    let mut stable_cnt = 0i32;

    thread::scope(|scope| {
        for hw in helper_slice.iter_mut() {
            let ctx_ref = &ctx;
            thread::Builder::new()
                .stack_size(8 << 20)
                .spawn_scoped(scope, move || {
                    for d in 1..=lim_depth {
                        if d >= (MAX_PLY as i32) - 4 || ctx_ref.ctrl.stopped.load(Ordering::Relaxed) {
                            break;
                        }
                        if d > 1 && ((d + hw.id as i32) % 3 == 0) {
                            continue;
                        }
                        search(hw, ctx_ref, d, -INF, INF, 0, true, Move::NONE);
                    }
                })
                .expect("Failed to spawn helper thread");
        }

        for d in 1..=lim_depth {
            let mut alpha = -INF;
            let mut beta = INF;
            let mut delta = 20i32;
            let mut sc;
            if d >= 5 {
                alpha = (-INF).max(prev_score - delta);
                beta = INF.min(prev_score + delta);
            }
            loop {
                sc = search(mw, &ctx, d, alpha, beta, 0, true, Move::NONE);
                if ctrl.stopped.load(Ordering::Relaxed) {
                    break;
                }
                if sc <= alpha && alpha > -INF {
                    beta = (alpha + beta) / 2;
                    alpha = (-INF).max(sc - delta);
                } else if sc >= beta && beta < INF {
                    beta = INF.min(sc + delta);
                } else {
                    break;
                }
                delta += delta / 2;
                if delta > 600 {
                    alpha = -INF;
                    beta = INF;
                }
            }

            if ctrl.stopped.load(Ordering::Relaxed) {
                if d > 1 && mw.pv_table[0][0] != Move::NONE {
                    best_move = mw.pv_table[0][0];
                }
                break;
            }

            if mw.pv_table[0][0] != Move::NONE {
                best_move = mw.pv_table[0][0];
            }
            root_pv_len = mw.pv_len[0].min(MAX_PLY - 1);
            root_pv[..root_pv_len].copy_from_slice(&mw.pv_table[0][..root_pv_len]);
            ctrl.main_completed_depth.store(d, Ordering::Relaxed);

            let ms = ctrl.elapsed_ms();
            let total: u64 = node_counters.iter().map(|c| c.load(Ordering::Relaxed)).sum();
            if !bench_mode {
                let sc_str = if sc.abs() >= MATE_BOUND {
                    let m_in = if sc > 0 {
                        (MATE - sc + 1) / 2
                    } else {
                        -(MATE + sc) / 2
                    };
                    format!("mate {}", m_in)
                } else {
                    format!("cp {}", sc)
                };
                let nps = if ms > 0 {
                    (total as i64) * 1000 / ms
                } else {
                    (total as i64) * 1000
                };
                print!(
                    "info depth {} score {} nodes {} nps {} hashfull {} time {} pv",
                    d, sc_str, total, nps, tt.hashfull(age), ms
                );
                for &pmv in &root_pv[..root_pv_len] {
                    print!(" {}", pmv.to_uci());
                }
                println!();
                let _ = io::stdout().flush();
            }

            let stable = best_move == prev_best && (sc - prev_score).abs() < 25;
            stable_cnt = if stable { stable_cnt + 1 } else { 0 };
            let falling = d >= 6 && sc < prev_score - 30;
            prev_best = best_move;
            prev_score = sc;

            if !ctrl.infinite.load(Ordering::Relaxed) {
                let sl = ctrl.soft_limit.load(Ordering::Relaxed);
                if sl > 0 {
                    let f = if lim.movetime > 0 {
                        0.8
                    } else if falling {
                        1.0
                    } else if stable_cnt >= 3 {
                        0.5
                    } else {
                        0.8
                    };
                    if ms > ((sl as f64) * f) as i64 && (d >= 12 || ms > sl) {
                        break;
                    }
                    if root_moves.n == 1 && d >= 4 {
                        break;
                    }
                    if sc > MATE_BOUND && d >= 8 {
                        break;
                    }
                }
            }
        }

        while !ctrl.stop_req.load(Ordering::Relaxed) && ctrl.infinite.load(Ordering::Relaxed) {
            thread::sleep(std::time::Duration::from_millis(1));
        }
        ctrl.stopped.store(true, Ordering::Relaxed);
    });

    let total_nodes: u64 = node_counters.iter().map(|c| c.load(Ordering::Relaxed)).sum();
    if print_bestmove && !bench_mode {
        if opt_ponder && root_pv_len > 1 && root_pv[0] == best_move {
            println!("bestmove {} ponder {}", best_move.to_uci(), root_pv[1].to_uci());
        } else {
            println!("bestmove {}", best_move.to_uci());
        }
        let _ = io::stdout().flush();
    }

    SearchResult {
        best_move,
        score: prev_score,
        nodes: total_nodes,
    }
}