//! Prints the script of a .vpx table (GameData CODE record)
fn main() {
    let path = std::env::args().nth(1).expect("table");
    let mut comp = cfb::open(&path).unwrap();
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut comp.open_stream("/GameStg/GameData").unwrap(), &mut data).unwrap();
    let mut pos = 0;
    while pos + 8 <= data.len() {
        let size = i32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        let tag = &data[pos + 4..pos + 8];
        let end = pos + 4 + size;
        if tag == b"CODE" {
            let len = i32::from_le_bytes(data[end..end + 4].try_into().unwrap()) as usize;
            std::io::Write::write_all(&mut std::io::stdout(), &data[end + 4..end + 4 + len]).unwrap();
            return;
        }
        pos = end;
    }
}
