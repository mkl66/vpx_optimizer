//! The integrity hash of a table ('GameStg/MAC'), as VPX computes it while loading
//! (PinTable::LoadGameFromFilename, TableHash, BiffReader of VPX master, November 2026).
//!
//! MD2 over: the key "Visual Pinball", the file version, the TableInfo streams (without save date
//! and save revision), the screenshot, the custom info tags and their values, the GameData records
//! and the collections. From file version 1000 on, game items, sounds, images and fonts are not part
//! of it. Tables older than that are not supported here (their game items are part of the hash).

use crate::vpx::VpxFile;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// RFC 1319 MD2
pub struct Md2 {
    state: [u8; 48],
    checksum: [u8; 16],
    buffer: Vec<u8>,
}

const S: [u8; 256] = [
    41, 46, 67, 201, 162, 216, 124, 1, 61, 54, 84, 161, 236, 240, 6, 19, 98, 167, 5, 243, 192, 199, 115, 140, 152, 147, 43, 217, 188, 76, 130, 202, 30, 155, 87, 60, 253,
    212, 224, 22, 103, 66, 111, 24, 138, 23, 229, 18, 190, 78, 196, 214, 218, 158, 222, 73, 160, 251, 245, 142, 187, 47, 238, 122, 169, 104, 121, 145, 21, 178, 7, 63, 148,
    194, 16, 137, 11, 34, 95, 33, 128, 127, 93, 154, 90, 144, 50, 39, 53, 62, 204, 231, 191, 247, 151, 3, 255, 25, 48, 179, 72, 165, 181, 209, 215, 94, 146, 42, 172, 86,
    170, 198, 79, 184, 56, 210, 150, 164, 125, 182, 118, 252, 107, 226, 156, 116, 4, 241, 69, 157, 112, 89, 100, 113, 135, 32, 134, 91, 207, 101, 230, 45, 168, 2, 27, 96,
    37, 173, 174, 176, 185, 246, 28, 70, 97, 105, 52, 64, 126, 15, 85, 71, 163, 35, 221, 81, 175, 58, 195, 92, 249, 206, 186, 197, 234, 38, 44, 83, 13, 110, 133, 40, 132,
    9, 211, 223, 205, 244, 65, 129, 77, 82, 106, 220, 55, 200, 108, 193, 171, 250, 36, 225, 123, 8, 12, 189, 177, 74, 120, 136, 149, 139, 227, 99, 232, 109, 233, 203, 213,
    254, 59, 0, 29, 57, 242, 239, 183, 14, 102, 88, 208, 228, 166, 119, 114, 248, 235, 117, 75, 10, 49, 68, 80, 180, 143, 237, 31, 26, 219, 153, 141, 51, 159, 17, 131, 20,
];

impl Md2 {
    pub fn new() -> Self {
        Self { state: [0; 48], checksum: [0; 16], buffer: Vec::with_capacity(16) }
    }

    fn block(&mut self, block: &[u8]) {
        for i in 0..16 {
            self.state[16 + i] = block[i];
            self.state[32 + i] = self.state[16 + i] ^ self.state[i];
        }
        let mut t = 0u8;
        for j in 0..18u8 {
            for k in 0..48 {
                self.state[k] ^= S[t as usize];
                t = self.state[k];
            }
            t = t.wrapping_add(j);
        }
        let mut l = self.checksum[15];
        for i in 0..16 {
            self.checksum[i] ^= S[(block[i] ^ l) as usize];
            l = self.checksum[i];
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        if !self.buffer.is_empty() {
            let n = (16 - self.buffer.len()).min(data.len());
            self.buffer.extend_from_slice(&data[..n]);
            data = &data[n..];
            if self.buffer.len() < 16 {
                return;
            }
            let b = std::mem::take(&mut self.buffer);
            self.block(&b);
        }
        let mut chunks = data.chunks_exact(16);
        for c in &mut chunks {
            self.block(c);
        }
        self.buffer.extend_from_slice(chunks.remainder());
    }

    pub fn finish(mut self) -> [u8; 16] {
        let pad = 16 - self.buffer.len();
        self.update(&vec![pad as u8; pad]);
        let checksum = self.checksum;
        self.block(&checksum);
        self.state[..16].try_into().unwrap()
    }
}

fn i32_at(d: &[u8], p: usize) -> Option<i32> {
    d.get(p..p + 4).map(|b| i32::from_le_bytes(b.try_into().unwrap()))
}

/// Feeds a BIFF object read with BiffReader::AsObject (not skippable): every tag and record
/// content, not the record sizes; the script's length is not hashed either
fn hash_object(md2: &mut Md2, data: &[u8]) -> Option<()> {
    const CODE: i32 = i32::from_le_bytes(*b"CODE");
    const ENDB: i32 = i32::from_le_bytes(*b"ENDB");
    let mut pos = 0;
    loop {
        let size = i32_at(data, pos)?;
        let tag = i32_at(data, pos + 4)?;
        md2.update(&data[pos + 4..pos + 8]);
        if tag == ENDB {
            return Some(());
        }
        let end = pos + 4 + usize::try_from(size).ok()?;
        md2.update(data.get(pos + 8..end)?);
        pos = end;
        if tag == CODE {
            let len = usize::try_from(i32_at(data, pos)?).ok()?;
            md2.update(data.get(pos + 4..pos + 4 + len)?);
            pos += 4 + len;
        }
    }
}

/// The MAC of the table, with 'game_data' in place of its GameData stream and the collections in
/// 'replaced' (by stream path) in place of the ones of the file.
/// None if the table cannot be hashed (too old, or a stream does not parse)
pub fn compute(file: &VpxFile, game_data: &[u8], replaced: &HashMap<PathBuf, Vec<u8>>) -> Option<[u8; 16]> {
    let version = file.file_version();
    if version < 1000 {
        return None;
    }
    let mut md2 = Md2::new();
    md2.update(b"Visual Pinball");
    md2.update(file.stream("/GameStg/Version")?.get(..4)?);
    for name in ["TableName", "AuthorName", "TableVersion", "ReleaseDate", "AuthorEmail", "AuthorWebSite", "TableBlurb", "TableDescription", "TableRules", "Screenshot"] {
        if let Some(d) = file.stream(&format!("/TableInfo/{name}")) {
            md2.update(d);
        }
    }
    if let Some(tags) = file.stream("/GameStg/CustomInfoTags") {
        hash_object(&mut md2, tags)?;
        // Then the value of each custom tag ('CUST' records)
        let mut pos = 0;
        while let (Some(size), Some(tag)) = (i32_at(tags, pos), i32_at(tags, pos + 4)) {
            if tag == i32::from_le_bytes(*b"ENDB") {
                break;
            }
            let end = pos + 4 + usize::try_from(size).ok()?;
            if tag == i32::from_le_bytes(*b"CUST") {
                let len = usize::try_from(i32_at(tags, pos + 8)?).ok()?;
                let name = String::from_utf8_lossy(tags.get(pos + 12..pos + 12 + len)?);
                if let Some(d) = file.stream(&format!("/TableInfo/{name}")) {
                    md2.update(d);
                }
            }
            pos = end;
        }
    }
    hash_object(&mut md2, game_data)?;
    let collections = {
        let mut pos = 0;
        let mut count = 0;
        while let (Some(size), Some(tag)) = (i32_at(game_data, pos), i32_at(game_data, pos + 4)) {
            if tag == i32::from_le_bytes(*b"ENDB") {
                break;
            }
            if tag == i32::from_le_bytes(*b"SCOL") {
                count = i32_at(game_data, pos + 8)?;
            }
            pos += 4 + usize::try_from(size).ok()?;
            if tag == i32::from_le_bytes(*b"CODE") {
                pos += 4 + usize::try_from(i32_at(game_data, pos)?).ok()?;
            }
        }
        count
    };
    for i in 0..collections {
        let path = format!("/GameStg/Collection{i}");
        if let Some(d) = replaced.get(Path::new(&path)).map(Vec::as_slice).or_else(|| file.stream(&path)) {
            hash_object(&mut md2, d)?;
        }
    }
    Some(md2.finish())
}

#[cfg(test)]
mod tests {
    use super::Md2;

    #[test]
    fn rfc1319_vectors() {
        let vectors = [
            ("", "8350e5a3e24c153df2275c9f80692773"),
            ("a", "32ec01ec4a6dac72c0ab96fb34c0b5d1"),
            ("abc", "da853b0d3f88d99b30283a69e6ded6bb"),
            ("message digest", "ab4f496bfb2a530b219ff33031fe06b0"),
            ("abcdefghijklmnopqrstuvwxyz", "4e8ddff3650292ab5a4108c3aa47940b"),
            ("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789", "da33def2a42df13975352846c30338cd"),
            ("12345678901234567890123456789012345678901234567890123456789012345678901234567890", "d5976f79d83d3a0dc9806c3c66f3efd8"),
        ];
        for (msg, digest) in vectors {
            let mut md2 = Md2::new();
            // Fed in uneven pieces to exercise the buffering
            for piece in msg.as_bytes().chunks(7) {
                md2.update(piece);
            }
            let hex: String = md2.finish().iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hex, digest, "{msg}");
        }
    }
}
