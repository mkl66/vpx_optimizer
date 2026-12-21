//! Sounds and images the table does not use, and assets stored more than once.
//!
//! An asset counts as used when its name is in any record of the table, its parts or its collections,
//! when the script (or the .vbs file next to the table) contains it, or when the script may put the name
//! together at run time ("bump" & n). A duplicate is only merged into another asset when the script
//! does not use its name and every record that refers to it is a known reference to such an asset.

use crate::audit::{Change, FlexDmdImages, records};
use crate::sound::SoundStream;
use crate::texture::ImageStream;
use crate::vpx::VpxFile;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const GAME_DATA: &str = "/GameStg/GameData";

/// Record tags that refer to an image
const IMAGE_REFERENCES: [&[u8; 4]; 15] =
    [b"IMAG", b"IMAB", b"IMG1", b"IMGF", b"SIMG", b"NRMA", b"BLIM", b"BLIF", b"BIMG", b"BIMF", b"BIMS", b"BIMN", b"EIMG", b"IMCG", b"SSHT"];
/// Record tags that refer to a sound
const SOUND_REFERENCES: [&[u8; 4]; 1] = [b"SOUN"];
/// Records whose text is something else, even when it equals an asset name
const OTHER_TEXTS: [&[u8; 4]; 17] =
    [b"NAME", b"TEXT", b"LANR", b"GRUP", b"ITEM", b"MATR", b"SIMA", b"TOMA", b"SLMA", b"RUMA", b"BAMA", b"RIMA", b"SKMA", b"PLMA", b"MAPH", b"BPAT", b"SURF"];

/// A record with a text
struct Reference {
    stream: String,
    tag: u32,
    pos: usize,
    len: usize,
    wide: bool,
}

/// A string of the script, and whether something is joined to its front and its end with '&'
struct Literal {
    text: String,
    front: bool,
    end: bool,
}

pub struct Usage {
    references: HashMap<String, Vec<Reference>>,
    script: String,
    literals: Vec<Literal>,
}

fn literals(script: &str) -> Vec<Literal> {
    let mut out = Vec::new();
    for line in script.lines() {
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'\'' {
                break;
            }
            if b[i] != b'"' {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while j < b.len() && !(b[j] == b'"' && b.get(j + 1) != Some(&b'"')) {
                j += if b[j] == b'"' { 2 } else { 1 };
            }
            let j = j.min(b.len());
            let mut text = &line[i + 1..j];
            // FlexDMD loads table images as "VPX.name&options"
            if let Some(image) = text.strip_prefix("vpx.") {
                text = image.split('&').next().unwrap_or("");
            }
            let text = text.to_string();
            let front = line[..i].trim_end().ends_with('&');
            let end = line.get(j + 1..).is_some_and(|r| r.trim_start().starts_with('&'));
            if !text.is_empty() {
                out.push(Literal { text, front, end });
            }
            i = j + 1;
        }
    }
    out
}

impl Usage {
    /// None when the table's script cannot be read, so that nothing can be said about it
    pub fn read(file: &VpxFile, sidecar: Option<&[u8]>) -> Option<Usage> {
        let game_data = file.stream(GAME_DATA)?;
        let code = records(game_data, 0).into_iter().find(|r| &r.tag.to_le_bytes() == b"CODE").map(|r| r.data)?;
        let protected = records(game_data, 0)
            .into_iter()
            .find(|r| &r.tag.to_le_bytes() == b"SECB")
            .and_then(|r| r.data.get(32..36))
            .map(|f| u32::from_le_bytes(f.try_into().unwrap()))
            .is_some_and(|flags| flags & 0x8000_0000 != 0 || flags & 2 != 0);
        if protected {
            return None;
        }
        let mut script = String::from_utf8_lossy(code).to_lowercase();
        if let Some(s) = sidecar {
            script.push('\n');
            script.push_str(&String::from_utf8_lossy(s).to_lowercase());
        }
        let mut references: HashMap<String, Vec<Reference>> = HashMap::new();
        for (path, data) in &file.streams {
            if path.parent() != Some(Path::new("/GameStg")) {
                continue;
            }
            let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let start = if file_name.starts_with("GameItem") {
                4
            } else if file_name == "GameData" || file_name.starts_with("Collection") {
                0
            } else {
                continue;
            };
            for r in records(data, start) {
                if &r.tag.to_le_bytes() == b"CODE" {
                    continue;
                }
                let Some((text, wide)) = r.text() else { continue };
                references.entry(text.to_lowercase()).or_default().push(Reference { stream: format!("/GameStg/{file_name}"), tag: r.tag, pos: r.pos, len: r.len, wide });
            }
        }
        let literals = literals(&script);
        Some(Usage { references, script, literals })
    }

    /// Whether the script contains the name or may put it together at run time (lower case name)
    fn in_script(&self, name: &str) -> bool {
        self.script.contains(name)
            || self.literals.iter().any(|l| match (l.front, l.end) {
                (true, true) => name.contains(&l.text),
                (false, true) => name.starts_with(&l.text),
                (true, false) => name.ends_with(&l.text),
                (false, false) => false,
            })
    }

    pub fn used(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        name.is_empty() || self.references.contains_key(&name) || self.in_script(&name)
    }

    /// The changes that let every reference to 'from' point to 'to'; None when that is not safe
    fn redirect(&self, from: &str, to: &str, known: &[&[u8; 4]]) -> Option<Vec<Change>> {
        let from = from.to_lowercase();
        // A name that is not UTF-8 cannot be written back byte by byte
        if to.contains(char::REPLACEMENT_CHARACTER) || self.in_script(&from) {
            return None;
        }
        let mut changes = Vec::new();
        for r in self.references.get(&from).map(Vec::as_slice).unwrap_or_default() {
            let tag = r.tag.to_le_bytes();
            if known.iter().any(|k| **k == tag) {
                let text: Vec<u8> = if r.wide { to.encode_utf16().flat_map(u16::to_le_bytes).collect() } else { to.as_bytes().to_vec() };
                let mut bytes = (text.len() as i32 + 8).to_le_bytes().to_vec();
                bytes.extend_from_slice(&tag);
                bytes.extend_from_slice(&(text.len() as i32).to_le_bytes());
                bytes.extend_from_slice(&text);
                changes.push(Change::Patch { stream: r.stream.clone(), offset: r.pos, len: r.len, bytes });
            } else if !OTHER_TEXTS.iter().any(|k| **k == tag) {
                return None;
            }
        }
        Some(changes)
    }
}

/// An asset that leaves the table
pub struct Removed {
    pub path: PathBuf,
    pub name: String,
    pub sound: bool,
    pub bytes: usize,
    /// The asset it is merged into; None for an unused one
    pub into: Option<String>,
}

#[derive(Default)]
pub struct Plan {
    pub removed: Vec<Removed>,
    /// Redirected references and the new asset counts in GameData
    pub changes: Vec<Change>,
}

struct Asset<'a> {
    path: &'a Path,
    name: String,
    /// Everything but the name and the path: equal keys are the same asset
    key: Vec<u8>,
}

/// What to remove from the table: unused assets and / or duplicates
pub fn plan(file: &VpxFile, usage: &Usage, version: i32, sounds: &[(&PathBuf, &[u8])], images: &[(&PathBuf, &[u8])], unused: bool, duplicates: bool, flexdmd: &FlexDmdImages) -> Plan {
    let mut plan = Plan::default();
    let sound_assets: Vec<Asset> = sounds
        .iter()
        .filter_map(|(path, data)| {
            let s = SoundStream::parse(data, version).ok()?;
            Some(Asset { path: path.as_path(), name: s.display_name(), key: s.content_key() })
        })
        .collect();
    let image_assets: Vec<Asset> = images
        .iter()
        .filter_map(|(path, data)| {
            let i = ImageStream::parse(data).ok()?;
            if i.is_linked() {
                return None;
            }
            Some(Asset { path: path.as_path(), name: String::from_utf8_lossy(&i.name()).into_owned(), key: i.content_key() })
        })
        .collect();
    for (is_sound, assets, known, count_tag, total) in
        [(true, sound_assets, &SOUND_REFERENCES[..], b"SSND", sounds.len()), (false, image_assets, &IMAGE_REFERENCES[..], b"SIMG", images.len())]
    {
        let before = plan.removed.len();
        let mut names = HashSet::new();
        // Assets sharing a name are left alone: a reference cannot tell them apart
        let ambiguous: HashSet<String> = assets.iter().map(|a| a.name.to_lowercase()).filter(|n| !names.insert(n.clone())).collect();
        let mut groups: HashMap<&[u8], Vec<&Asset>> = HashMap::new();
        for a in &assets {
            if ambiguous.contains(&a.name.to_lowercase()) {
                continue;
            }
            if unused && !usage.used(&a.name) && (is_sound || !flexdmd.contains(&a.name)) {
                plan.removed.push(Removed { path: a.path.to_path_buf(), name: a.name.clone(), sound: is_sound, bytes: a.key.len(), into: None });
            } else if duplicates {
                groups.entry(&a.key).or_default().push(a);
            }
        }
        if duplicates {
            let mut groups: Vec<Vec<&Asset>> = groups.into_values().filter(|g| g.len() > 1).collect();
            groups.sort_by(|a, b| a[0].path.cmp(b[0].path));
            for group in groups {
                // Keep the one the script uses, else the first
                let keep = group.iter().find(|a| usage.in_script(&a.name.to_lowercase())).copied().unwrap_or(group[0]);
                for a in group.into_iter().filter(|a| a.path != keep.path) {
                    if let Some(changes) = usage.redirect(&a.name, &keep.name, known) {
                        plan.changes.extend(changes);
                        plan.removed.push(Removed { path: a.path.to_path_buf(), name: a.name.clone(), sound: is_sound, bytes: a.key.len(), into: Some(keep.name.clone()) });
                    }
                }
            }
        }
        let gone = plan.removed.len() - before;
        if gone > 0 {
            let count = file.stream(GAME_DATA).and_then(|gd| records(gd, 0).into_iter().find(|r| &r.tag.to_le_bytes() == count_tag).map(|r| (r.offset, r.data.to_vec())));
            match count {
                // Only when the stored count matches the streams, so that VPX finds all of them afterwards
                Some((offset, data)) if data == (total as i32).to_le_bytes() => {
                    plan.changes.push(Change::Patch { stream: GAME_DATA.to_string(), offset, len: 4, bytes: ((total - gone) as i32).to_le_bytes().to_vec() });
                }
                _ => plan.removed.truncate(before),
            }
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(script: &str) -> Usage {
        let script = script.to_lowercase();
        let literals = literals(&script);
        Usage { references: HashMap::new(), script, literals }
    }

    #[test]
    fn names_put_together_count_as_used() {
        let u = usage("PlaySound \"fx_ball\" & n\nx = n & \"_hit\"\ny = a & \"_roll_\" & b ' \"nothing\" & z\nPlaySound \"knocker\"\nd = \"VPX.dig\" & n\n");
        for name in ["fx_ball3", "wall_hit", "ball_roll_2", "Knocker", "dig7"] {
            assert!(u.used(name), "{name}");
        }
        for name in ["fx_other", "nothing_1", "hitter"] {
            assert!(!u.used(name), "{name}");
        }
    }
}
