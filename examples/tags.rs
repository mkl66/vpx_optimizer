//! Lists the BIFF records of the image streams that do not parse: cargo run --release --example tags -- table.vpx
use std::io::Read;
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let mut comp = cfb::open(&path).unwrap();
    let paths: Vec<_> = comp.walk().filter(|e| e.is_stream() && e.name().starts_with("Image")).map(|e| e.path().to_path_buf()).collect();
    for p in paths {
        let mut d = Vec::new();
        comp.open_stream(&p).unwrap().read_to_end(&mut d).unwrap();
        let mut pos = 0;
        let mut tags = Vec::new();
        let mut broken = false;
        while pos + 8 <= d.len() {
            let size = i32::from_le_bytes(d[pos..pos + 4].try_into().unwrap());
            let tag = String::from_utf8_lossy(&d[pos + 4..pos + 8]).to_string();
            if size < 4 || pos + 4 + size as usize > d.len() { broken = true; tags.push(format!("<{size}>")); break; }
            tags.push(format!("{tag}({})", size - 4));
            pos += 4 + size as usize;
            if tag == "ENDB" { break; }
        }
        if broken { println!("{}: {} Bytes: {}", p.display(), d.len(), tags.join(" ")); }
    }
}
