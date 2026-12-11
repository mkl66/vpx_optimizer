//! Lists the sounds of a .vpx table with format, size: cargo run --release --example sounds -- table.vpx
use std::io::Read;
fn main() {
    let path = std::env::args().nth(1).expect("table");
    let mut comp = cfb::open(&path).unwrap();
    let paths: Vec<_> = comp.walk().filter(|e| e.is_stream() && e.name().starts_with("Sound")).map(|e| e.path().to_path_buf()).collect();
    let mut stats: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    for p in paths {
        let mut d = Vec::new();
        comp.open_stream(&p).unwrap().read_to_end(&mut d).unwrap();
        let rd = |pos: usize| i32::from_le_bytes(d[pos..pos + 4].try_into().unwrap()) as usize;
        let n = rd(0);
        let p2 = 4 + n;
        let path_len = rd(p2);
        let path_s = String::from_utf8_lossy(&d[p2 + 4..p2 + 4 + path_len]).to_lowercase();
        let ext = path_s.rsplit('.').next().unwrap_or("").to_string();
        let e = stats.entry(ext).or_default();
        e.0 += 1;
        e.1 += d.len();
    }
    for (k, (c, s)) in stats { println!("{k}\t{c}\t{:.1} MB", s as f64 / 1048576.0); }
}
