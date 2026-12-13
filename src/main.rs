mod attacks;
mod board;
mod book;
mod datagen;
mod hce;
mod nnue;
mod search;
mod see;
mod tables;
mod tt;
mod types;
mod uci;

use std::env;

const EMBEDDED_NET: &[u8] = include_bytes!("../nets/aeterna.nnue");

fn main() {
    tables::init_tables();

    nnue::load_net_mem(EMBEDDED_NET);
    if nnue::get_net().is_none() {
        nnue::load_net_file("aeterna.nnue");
    }

    let args: Vec<String> = env::args().collect();
    if args.len() > 1 {
        if args[1] == "datagen" {
            let joined = args[2..].join(" ");
            datagen::cmd_datagen(&joined);
            return;
        }
        if args[1] == "bench" {
            let depth = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(13);
            let mut engine = uci::Engine::new();
            engine.cmd_bench(depth);
            return;
        }
    }

    let mut engine = uci::Engine::new();
    engine.uci_loop();
}
