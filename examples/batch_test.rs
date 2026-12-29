//! Runs the analysis and optimization of the GUI without a window: cargo run --release --features gui --example batch_test -- <folder> <threshold MB>
#[path = "../src/gui/batch.rs"]
mod batch;
use std::sync::{Arc, atomic::AtomicBool, mpsc::channel};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    let threshold: f64 = std::env::args().nth(2).unwrap().parse().unwrap();
    let exe = std::path::PathBuf::from("target/release/vpx_optimizer.exe");
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = channel();
    let job = batch::AnalyseJob { any_path: std::env::var_os("ANY_PATH").is_some(), exe: exe.clone(), dir: dir.clone(), recurse: false, include_optimized: false, extra: vec!["--directb2s".into()], comma: true, lang: batch::Lang::German };
    batch::analyse(job, stop.clone(), tx);
    for m in rx.try_iter() {
        match m {
            batch::Msg::Status(s) => println!("status: {s}"),
            batch::Msg::Rows(r) => { println!("rows: {}", r.len()); for x in r { println!("  {} saved {:?} backglass {:?} of {:?} {}", x.name, x.saved.map(|v| v / 1048576.0), x.backglass.map(|v| v / 1048576.0), x.backglass_old.map(|v| v / 1048576.0), x.status); } }
            _ => {}
        }
    }
    for fix in [batch::ScriptFix::NvOffset, batch::ScriptFix::Vbs] {
    let (tx, rx) = channel();
    batch::fix_scripts(batch::ScriptJob { any_path: false, fix, exe: exe.clone(), dir: dir.clone(), recurse: false, comma: true, lang: batch::Lang::German }, stop.clone(), tx);
    for m in rx.try_iter() {
        match m {
            batch::Msg::Status(s) => println!("status: {s}"),
            batch::Msg::Rows(r) => for x in r { println!("  {} nvoffset '{}' vbs '{}'", x.name, x.nvoffset, x.vbs) },
            _ => {}
        }
    }
    }
    let (tx, rx) = channel();
    let backup = std::env::args().nth(3).is_some_and(|a| a == "backup");
    let job = batch::OptimizeJob { any_path: false, exe: exe.clone(), dir: dir.clone(), recurse: false, threshold_mb: threshold, backup, scripts: true, extra: vec!["--directb2s".into()], comma: true, lang: batch::Lang::German };
    batch::optimize(job, stop.clone(), tx);
    let mut last = Vec::new();
    for m in rx.try_iter() {
        match m {
            batch::Msg::Status(s) => println!("status: {s}"),
            batch::Msg::OptRows(r) => last = r,
            _ => {}
        }
    }
    for r in last { println!("opt {} exp {:.1} before {:?} after {:?} {}", r.name, r.expected / 1048576.0, r.before, r.after, r.status); }
    // A second analysis leaves the optimized tables out
    let (tx, rx) = channel();
    let job = batch::AnalyseJob { any_path: std::env::var_os("ANY_PATH").is_some(), exe, dir, recurse: false, include_optimized: false, extra: vec!["--directb2s".into()], comma: true, lang: batch::Lang::German };
    batch::analyse(job, stop, tx);
    let mut rows = Vec::new();
    for m in rx.try_iter() {
        match m {
            batch::Msg::Status(s) => println!("again: {s}"),
            batch::Msg::Rows(r) => rows = r,
            _ => {}
        }
    }
    println!("again rows: {:?}", rows.iter().map(|r| &r.name).collect::<Vec<_>>());
}
