//! Lists the parts of a .vpx table with an enabled timer: cargo run --release --example timers -- table.vpx
use std::io::Read;
fn main() {
    let path = std::env::args().nth(1).expect("table");
    let mut comp = cfb::open(&path).unwrap();
    let paths: Vec<_> = comp.walk().filter(|e| e.is_stream() && e.name().starts_with("GameItem")).map(|e| e.path().to_path_buf()).collect();
    for p in paths {
        let mut d = Vec::new();
        comp.open_stream(&p).unwrap().read_to_end(&mut d).unwrap();
        let kind = u32::from_le_bytes(d[..4].try_into().unwrap());
        let (mut name, mut on, mut interval) = (String::new(), false, 0);
        let mut pos = 4;
        while pos + 8 <= d.len() {
            let size = i32::from_le_bytes(d[pos..pos + 4].try_into().unwrap()) as usize;
            let tag = &d[pos + 4..pos + 8];
            let body = &d[pos + 8..(pos + 4 + size).min(d.len())];
            match tag {
                b"NAME" => {
                    let len = i32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
                    name = body[4..].chunks(2).take(len).map(|c| c[0] as char).collect();
                }
                b"TMON" => on = body.first().is_some_and(|&b| b != 0),
                b"TMIN" => interval = i32::from_le_bytes(body[..4].try_into().unwrap()),
                b"ENDB" => break,
                _ => {}
            }
            if size < 4 { break; }
            pos += 4 + size;
        }
        if on {
            println!("{interval:>6}  kind {kind:>2}  {name}");
        }
    }
}
