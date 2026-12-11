//! Compares two .vpx files stream by stream: cargo run --release --example compare -- a.vpx b.vpx
use std::io::Read;
fn streams(path: &str) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut comp = cfb::open(path).unwrap();
    let paths: Vec<_> = comp.walk().filter(|e| e.is_stream()).map(|e| e.path().to_path_buf()).collect();
    paths.into_iter().map(|p| { let mut d = Vec::new(); comp.open_stream(&p).unwrap().read_to_end(&mut d).unwrap(); (p.display().to_string(), d) }).collect()
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (a, b) = (streams(&args[1]), streams(&args[2]));
    let mut differ = std::collections::BTreeMap::<String, usize>::new();
    for (p, d) in &a {
        match b.get(p) {
            None => println!("fehlt in B: {p}"),
            Some(e) if e != d => *differ.entry(p.trim_end_matches(|c: char| c.is_ascii_digit()).to_string()).or_default() += 1,
            _ => {}
        }
    }
    for p in b.keys().filter(|p| !a.contains_key(*p)) { println!("neu in B: {p}"); }
    println!("{} Streams, geändert: {differ:?}", a.len());
}
