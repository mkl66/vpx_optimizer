//! Lists the images of a .vpx table with their stored file name: cargo run --release --example images -- table.vpx
use std::io::Read;
fn main() {
    let path = std::env::args().nth(1).expect("table");
    let mut comp = cfb::open(&path).unwrap();
    let paths: Vec<_> = comp.walk().filter(|e| e.is_stream() && e.name().starts_with("Image")).map(|e| e.path().to_path_buf()).collect();
    for p in paths {
        let mut d = Vec::new();
        comp.open_stream(&p).unwrap().read_to_end(&mut d).unwrap();
        let (mut name, mut file) = (String::new(), String::new());
        let mut pos = 0;
        while pos + 8 <= d.len() {
            let size = i32::from_le_bytes(d[pos..pos + 4].try_into().unwrap()) as usize;
            let tag = &d[pos + 4..pos + 8];
            let body = &d[pos + 8..(pos + 4 + size).min(d.len())];
            let string = || {
                let len = body.get(..4).map(|l| i32::from_le_bytes(l.try_into().unwrap()) as usize).unwrap_or(0);
                String::from_utf8_lossy(body.get(4..4 + len).unwrap_or(&[])).into_owned()
            };
            match tag {
                b"NAME" => name = string(),
                b"PATH" => file = string(),
                b"ENDB" | b"JPEG" | b"BITS" => break,
                _ => {}
            }
            pos += 4 + size;
        }
        println!("{name}\t{file}");
    }
}
