use std::io::{self, BufRead, Write};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crate::board::{legal_moves, perft, Pos, START_FEN};
use crate::book::Book;
use crate::datagen::{cmd_datagen, cmd_nnue_check};
use crate::hce::{evaluate, insufficient_material, PawnEntry, PAWN_TAB_SZ};
use crate::nnue::{get_net, load_net_file, unload_net, OPT_USE_NNUE};
use crate::search::{now_ms, think, Limits, SearchControl, Worker};
use crate::tables::Rng;
use crate::tt::TranspositionTable;
use crate::types::MoveList;

const BENCH_FENS: &[&str] = &[
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
    "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
    "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
    "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
    "r1bq1rk1/pp2ppbp/2np1np1/8/3NP3/2N1BP2/PPPQ2PP/R3KB1R w KQ - 0 9",
    "2r2rk1/1p2qppp/p1n1pn2/3p4/3P4/P1N1PN2/1P2QPPP/2RR2K1 w - - 0 16",
    "8/5pk1/6p1/8/5P2/6P1/5K2/8 w - - 0 50",
    "rn1qkb1r/pp2pppp/2p2n2/3p1b2/2PP4/2N2N2/PP2PPPP/R1BQKB1R w KQkq - 2 5",
];

pub struct Engine {
    tt: Arc<TranspositionTable>,
    tt_age: u8,
    ctrl: Arc<SearchControl>,
    workers: Vec<Box<Worker>>,
    root_pos: Pos,
    book: Book,
    rng: Rng,
    move_overhead: i64,
    num_threads: usize,
    opt_ponder: bool,
    opt_book: bool,
    last_lim: Limits,
    search_thread: Option<JoinHandle<(u8, Vec<Box<Worker>>)>>,
}

impl Engine {
    pub fn new() -> Self {
        let net = get_net();
        let mut root_pos = Pos::default();
        root_pos.set_fen(START_FEN, net.as_deref());

        let workers = (0..16).map(Worker::new).collect();
        let seed = (now_ms() as u64).wrapping_mul(0x9E3779B97F4A7C15) ^ 0x123456789ABCDEF;

        Self {
            tt: Arc::new(TranspositionTable::new(32)),
            tt_age: 0,
            ctrl: Arc::new(SearchControl::new()),
            workers,
            root_pos,
            book: Book::build(false),
            rng: Rng::new(seed),
            move_overhead: 30,
            num_threads: 1,
            opt_ponder: false,
            opt_book: true,
            last_lim: Limits::default(),
            search_thread: None,
        }
    }

    fn stop_search(&mut self) {
        if let Some(handle) = self.search_thread.take() {
            self.ctrl.stop_req.store(true, Ordering::Relaxed);
            self.ctrl.stopped.store(true, Ordering::Relaxed);
            let (age, workers) = handle.join().expect("Search thread panicked");
            self.tt_age = age;
            self.workers = workers;
            self.ctrl.stop_req.store(false, Ordering::Relaxed);
        }
    }

    fn new_game(&mut self) {
        self.stop_search();
        self.tt.clear();
        for w in &mut self.workers {
            w.clear_history();
        }
    }

    fn cmd_position(&mut self, args: &str) {
        self.stop_search();
        let net = get_net();
        let trimmed = args.trim();

        let (pos_part, moves_part) = if let Some(idx) = trimmed.find("moves") {
            (&trimmed[..idx], Some(trimmed[idx + 5..].trim()))
        } else {
            (trimmed, None)
        };

        let p = pos_part.trim();
        if p.starts_with("startpos") {
            self.root_pos.set_fen(START_FEN, net.as_deref());
        } else if let Some(fen_str) = p.strip_prefix("fen") {
            if !self.root_pos.set_fen(fen_str.trim(), net.as_deref()) {
                self.root_pos.set_fen(START_FEN, net.as_deref());
            }
        } else {
            self.root_pos.set_fen(START_FEN, net.as_deref());
        }

        if let Some(mvs) = moves_part {
            for tok in mvs.split_whitespace() {
                let mut list = MoveList::new();
                legal_moves(&mut self.root_pos, &mut list);
                let mut found = false;
                for i in 0..list.n {
                    if list.m[i].to_uci() == tok {
                        self.root_pos.make(list.m[i], net.as_deref());
                        found = true;
                        break;
                    }
                }
                if !found {
                    break;
                }
                if self.root_pos.half == 0 {
                    self.root_pos.st.clear();
                }
            }
        }
    }

    fn cmd_go(&mut self, args: &str) {
        self.stop_search();
        let mut lim = Limits::default();
        let mut is_perft = false;
        let mut perft_depth = 0i32;

        let mut it = args.split_whitespace();
        while let Some(tok) = it.next() {
            match tok {
                "infinite" => lim.infinite = true,
                "ponder" => lim.ponder = true,
                "depth" => {
                    if let Some(v) = it.next() {
                        lim.depth = v.parse().unwrap_or(64).max(1);
                    }
                }
                "movetime" => {
                    if let Some(v) = it.next() {
                        lim.movetime = v.parse().unwrap_or(-1);
                    }
                }
                "wtime" => {
                    if let Some(v) = it.next() {
                        lim.wtime = v.parse().unwrap_or(-1);
                    }
                }
                "btime" => {
                    if let Some(v) = it.next() {
                        lim.btime = v.parse().unwrap_or(-1);
                    }
                }
                "winc" => {
                    if let Some(v) = it.next() {
                        lim.winc = v.parse().unwrap_or(0);
                    }
                }
                "binc" => {
                    if let Some(v) = it.next() {
                        lim.binc = v.parse().unwrap_or(0);
                    }
                }
                "movestogo" => {
                    if let Some(v) = it.next() {
                        lim.movestogo = v.parse().unwrap_or(0);
                    }
                }
                "nodes" => {
                    if let Some(v) = it.next() {
                        lim.nodes = v.parse().unwrap_or(0);
                    }
                }
                "perft" => {
                    if let Some(v) = it.next() {
                        is_perft = true;
                        perft_depth = v.parse().unwrap_or(1);
                    }
                }
                _ => {}
            }
        }

        if is_perft {
            let t = now_ms();
            let mut list = MoveList::new();
            legal_moves(&mut self.root_pos, &mut list);
            let mut total = 0u64;
            for i in 0..list.n {
                let mv = list.m[i];
                self.root_pos.make(mv, None);
                let n = if perft_depth <= 1 {
                    1
                } else {
                    perft(&mut self.root_pos, perft_depth - 1)
                };
                self.root_pos.unmake(None);
                println!("{}: {}", mv.to_uci(), n);
                total += n;
            }
            let ms = (now_ms() - t).max(1);
            println!("\nNodes searched: {} ({} ms, {} knps)", total, ms, (total as i64) / ms);
            let _ = io::stdout().flush();
            return;
        }

        let timed_game = (lim.wtime >= 0 || lim.btime >= 0 || lim.movetime > 0)
            && !lim.infinite
            && !lim.ponder
            && lim.depth == 64
            && lim.nodes == 0;

        if self.opt_book && timed_game {
            let bm = self.book.probe(&mut self.root_pos, &mut self.rng);
            if bm != crate::types::Move::NONE {
                println!("info string book move\nbestmove {}", bm.to_uci());
                let _ = io::stdout().flush();
                return;
            }
        }

        self.last_lim = lim;
        self.ctrl.stop_req.store(false, Ordering::Relaxed);

        let tt = Arc::clone(&self.tt);
        let ctrl = Arc::clone(&self.ctrl);
        let mut tt_age = self.tt_age;
        let mut workers = std::mem::take(&mut self.workers);
        let root_pos = self.root_pos.clone();
        let net = get_net();
        let move_overhead = self.move_overhead;
        let num_threads = self.num_threads;
        let opt_ponder = self.opt_ponder;

        let handle = thread::Builder::new()
            .stack_size(8 << 20)
            .spawn(move || {
                think(
                    &tt,
                    &mut tt_age,
                    &mut workers,
                    &ctrl,
                    &root_pos,
                    &lim,
                    net.as_deref(),
                    move_overhead,
                    num_threads,
                    false,
                    opt_ponder,
                    true,
                );
                (tt_age, workers)
            })
            .expect("Failed to spawn search thread");

        self.search_thread = Some(handle);
    }

    fn cmd_ponderhit(&self) {
        if self.search_thread.is_none() {
            return;
        }
        self.ctrl.t0.store(now_ms(), Ordering::Relaxed);
        self.ctrl
            .compute_limits(&self.last_lim, self.root_pos.side, self.move_overhead);
        self.ctrl.infinite.store(false, Ordering::Relaxed);
    }

    fn cmd_setoption(&mut self, line: &str) {
        let Some(name_idx) = line.find("name") else {
            return;
        };
        let after_name = line[name_idx + 4..].trim_start();
        let (raw_name, val) = if let Some(val_idx) = after_name.find("value") {
            (
                after_name[..val_idx].trim().to_ascii_lowercase(),
                after_name[val_idx + 5..].trim(),
            )
        } else {
            (after_name.trim().to_ascii_lowercase(), "")
        };

        self.stop_search();
        let iv: i64 = val.parse().unwrap_or(0);
        let bv = val.starts_with("true");

        match raw_name.as_str() {
            "hash" => {
                if let Some(tt) = Arc::get_mut(&mut self.tt) {
                    tt.resize(iv.clamp(1, 4096) as usize);
                }
            }
            "threads" => self.num_threads = iv.clamp(1, 16) as usize,
            "move overhead" => self.move_overhead = iv.clamp(0, 5000),
            "ponder" => self.opt_ponder = bv,
            "ownbook" => self.opt_book = bv,
            "clear hash" => self.tt.clear(),
            "usennue" => OPT_USE_NNUE.store(bv, Ordering::Relaxed),
            "evalfile" => {
                if val.is_empty() {
                    unload_net();
                    self.root_pos.refresh_acc(None);
                    println!("info string NNUE unloaded, using HCE");
                } else if load_net_file(val) {
                    let net = get_net();
                    self.root_pos.refresh_acc(net.as_deref());
                    println!("info string NNUE loaded: {}", val);
                } else {
                    println!(
                        "info string NNUE load FAILED: {} (wrong size/magic or file missing)",
                        val
                    );
                }
                let _ = io::stdout().flush();
            }
            _ => {}
        }
    }

    pub fn cmd_bench(&mut self, depth: i32) {
        let mut total_nodes = 0u64;
        let net = get_net();
        let t = now_ms();

        for &fen in BENCH_FENS {
            self.new_game();
            self.root_pos.set_fen(fen, net.as_deref());
            let mut lim = Limits::default();
            lim.depth = depth;
            let res = think(
                &self.tt,
                &mut self.tt_age,
                &mut self.workers,
                &self.ctrl,
                &self.root_pos,
                &lim,
                net.as_deref(),
                self.move_overhead,
                self.num_threads,
                true,
                false,
                false,
            );
            total_nodes += res.nodes;
        }

        let ms = (now_ms() - t).max(1);
        println!(
            "Nodes searched: {}\nTime: {} ms\nNPS: {}",
            total_nodes,
            ms,
            (total_nodes as i64) * 1000 / ms
        );
        let _ = io::stdout().flush();
    }

    pub fn uci_loop(&mut self) {
        let stdin = io::stdin();
        for line_res in stdin.lock().lines() {
            let Ok(line) = line_res else {
                break;
            };
            let cmd = line.trim();
            if cmd.is_empty() {
                continue;
            }

            if cmd == "uci" {
                println!("id name Aeterna Lyra 2.0");
                println!("id author Aeterna");
                println!("option name Hash type spin default 32 min 1 max 4096");
                println!("option name Threads type spin default 1 min 1 max 16");
                println!("option name Move Overhead type spin default 30 min 0 max 5000");
                println!("option name Ponder type check default false");
                println!("option name OwnBook type check default true");
                println!("option name Clear Hash type button");
                println!("option name UseNNUE type check default true");
                println!("option name EvalFile type string default <empty>");
                println!("uciok");
                let _ = io::stdout().flush();
            } else if cmd == "isready" {
                println!("readyok");
                let _ = io::stdout().flush();
            } else if cmd == "ucinewgame" {
                self.new_game();
            } else if cmd.starts_with("setoption") {
                self.cmd_setoption(cmd);
            } else if let Some(rest) = cmd.strip_prefix("position") {
                self.cmd_position(rest);
            } else if cmd == "go" || cmd.starts_with("go ") {
                let rest = cmd.strip_prefix("go").unwrap_or("");
                self.cmd_go(rest);
            } else if cmd == "ponderhit" {
                self.cmd_ponderhit();
            } else if cmd == "stop" {
                self.stop_search();
            } else if cmd == "quit" {
                self.stop_search();
                break;
            } else if let Some(rest) = cmd.strip_prefix("bench") {
                let d: i32 = rest.trim().parse().unwrap_or(13);
                self.cmd_bench(if d > 0 { d } else { 13 });
            } else if cmd == "bookcheck" {
                Book::build(true);
            } else if let Some(rest) = cmd.strip_prefix("datagen") {
                self.stop_search();
                cmd_datagen(rest);
            } else if cmd == "nnuecheck" {
                self.stop_search();
                cmd_nnue_check();
            } else if cmd == "eval" {
                let net = get_net();
                let mut ptab = vec![PawnEntry::default(); PAWN_TAB_SZ];
                let ev = evaluate(&self.root_pos, &mut ptab, net.as_deref());
                println!("eval {} (side to move)", ev);
                let _ = io::stdout().flush();
            } else if cmd == "status" {
                let mut list = MoveList::new();
                legal_moves(&mut self.root_pos, &mut list);
                let insuff = if insufficient_material(&self.root_pos) { 1 } else { 0 };
                let chk = if self.root_pos.in_check() { 1 } else { 0 };
                println!(
                    "status legal {} check {} half {} insuff {} hash {}",
                    list.n, chk, self.root_pos.half, insuff, self.root_pos.hash
                );
                let _ = io::stdout().flush();
            }
        }
        self.stop_search();
    }
}