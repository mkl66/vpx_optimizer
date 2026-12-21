//! Port of the table audit of Visual Pinball X (`TableAudit::Run` in src/core/TableAudit.cpp, master
//! of November 2026), for the checks that only need the table file: script, table settings, parts,
//! materials and backdrop images. The sound and image checks live in main.rs, next to their fixes.
//!
//! The messages are VPX's own (English) texts, so they can be compared with VPX's log.

use crate::vpx::VpxFile;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// A change of the table that fixes an audit finding (the fix VPX's audit offers for it)
#[derive(Clone, Debug)]
pub enum Change {
    /// Replace 'len' bytes at 'offset' of a stream by 'bytes'
    Patch { stream: String, offset: usize, len: usize, bytes: Vec<u8> },
    /// Add an enabled timer with this name (as VPX's 'Create timer' fix)
    CreateTimer(String),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub severity: Severity,
    pub text: String,
    /// The changes that fix it (empty: VPX has no fix for it)
    pub fix: Vec<Change>,
}

impl Item {
    pub fn new(severity: Severity, text: impl Into<String>) -> Self {
        Self { severity, text: text.into(), fix: Vec::new() }
    }
    pub fn with_fix(mut self, fix: Vec<Change>) -> Self {
        self.fix = fix;
        self
    }
    /// The line as VPX writes it to its log
    pub fn format(&self) -> String {
        match self.severity {
            Severity::Error => format!(". Error: {}", self.text),
            Severity::Warning => format!(". Warning: {}", self.text),
            Severity::Info => format!(". {}", self.text),
        }
    }
}

const fn fid(t: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*t)
}

const ENDB: u32 = fid(b"ENDB");
const CODE: u32 = fid(b"CODE");
const FONT: u32 = fid(b"FONT");
const DPNT: u32 = fid(b"DPNT");
const JPEG: u32 = fid(b"JPEG");

/// One BIFF record: [i32 size][u32 tag][size - 4 bytes]
pub struct Record<'a> {
    pub tag: u32,
    pub data: &'a [u8],
    /// Offsets in the stream of the record (its size field) and of its content, and its length
    pub pos: usize,
    pub offset: usize,
    pub len: usize,
}

impl Record<'_> {
    /// The text of a string record ([length][text], ANSI or UTF-16), and whether it is UTF-16
    pub fn text(&self) -> Option<(String, bool)> {
        let length = self.i32()?;
        if length <= 0 || self.len != self.data.len() + 8 || length as usize != self.data.len() - 4 {
            return None;
        }
        let wide = length % 2 == 0 && self.data[4..].chunks_exact(2).all(|c| c[1] == 0);
        Some((if wide { self.wide_string() } else { self.string() }, wide))
    }
    fn f32(&self) -> Option<f32> {
        self.data.get(..4).map(|b| f32::from_le_bytes(b.try_into().unwrap()))
    }
    fn i32(&self) -> Option<i32> {
        self.data.get(..4).map(|b| i32::from_le_bytes(b.try_into().unwrap()))
    }
    fn bool(&self) -> Option<bool> {
        self.i32().map(|v| v != 0)
    }
    fn string(&self) -> String {
        let s = self.data.get(4..).unwrap_or(&[]);
        let len = self.i32().unwrap_or(0).clamp(0, s.len() as i32) as usize;
        text_from_bytes(&s[..len])
    }
    fn wide_string(&self) -> String {
        let s = self.data.get(4..).unwrap_or(&[]);
        let len = self.i32().unwrap_or(0).clamp(0, s.len() as i32) as usize;
        let units: Vec<u16> = s[..len].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units).trim_end_matches('\0').to_string()
    }
}

/// UTF-8, or legacy ANSI (cp1252, approximated by Latin-1) like VPX's string_from_utf8_or_cp1252
fn text_from_bytes(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

/// The top level records of a BIFF stream starting at 'pos' (sub objects are skipped, the script
/// and font blobs that do not follow the record format are handled like BiffReader does)
pub fn records(data: &[u8], mut pos: usize) -> Vec<Record<'_>> {
    let mut out = Vec::new();
    let mut depth = 0;
    let read_i32 = |p: usize| data.get(p..p + 4).map(|b| i32::from_le_bytes(b.try_into().unwrap()));
    while let (Some(size), Some(tag)) = (read_i32(pos), read_i32(pos + 4)) {
        let tag = tag as u32;
        if size < 4 || pos + 4 + size as usize > data.len() {
            break; // Damaged: keep what was read
        }
        let start = pos;
        let mut end = pos + 4 + size as usize;
        let mut payload = &data[pos + 8..end];
        let mut payload_offset = pos + 8;
        if tag == CODE {
            // [i32 length][script], outside of the record size
            let Some(len) = read_i32(end) else { break };
            let len = len.max(0) as usize;
            payload = data.get(end + 4..end + 4 + len).unwrap_or(&[]);
            payload_offset = end + 4;
            end = (end + 4 + len).min(data.len());
        } else if tag == FONT && size == 4 {
            // Font descriptor: version, charset, attributes, weight, size, then a counted name
            let Some(&name_len) = data.get(end + 10) else { break };
            end = (end + 11 + name_len as usize).min(data.len());
        }
        pos = end;
        if (tag == DPNT || tag == JPEG) && size == 4 {
            depth += 1; // Legacy sub object: its records follow, up to its own ENDB
            continue;
        }
        if tag == ENDB {
            if depth == 0 {
                break;
            }
            depth -= 1;
            continue;
        }
        if depth == 0 {
            out.push(Record { tag, data: payload, pos: start, offset: payload_offset, len: end - start });
        }
    }
    out
}

/// Overwrites the content of a fixed size record (float, int, bool)
fn set_value(stream: &str, r: &Record, bytes: [u8; 4]) -> Change {
    Change::Patch { stream: stream.to_string(), offset: r.offset, len: 4, bytes: bytes.to_vec() }
}

/// Replaces a string record by an empty string
fn clear_string(stream: &str, r: &Record) -> Change {
    let mut rec = 8i32.to_le_bytes().to_vec();
    rec.extend_from_slice(&r.tag.to_le_bytes());
    rec.extend_from_slice(&0i32.to_le_bytes());
    Change::Patch { stream: stream.to_string(), offset: r.pos, len: r.len, bytes: rec }
}

fn find<'a, 'b>(recs: &'b [Record<'a>], tag: &[u8; 4]) -> Option<&'b Record<'a>> {
    recs.iter().find(|r| r.tag == fid(tag))
}

// Part types (ItemTypeEnum of VPX)
const SURFACE: u32 = 0;
const FLIPPER: u32 = 1;
const TIMER: u32 = 2;
const PLUNGER: u32 = 3;
const TEXTBOX: u32 = 4;
const BUMPER: u32 = 5;
const TRIGGER: u32 = 6;
const LIGHT: u32 = 7;
const KICKER: u32 = 8;
const GATE: u32 = 10;
const SPINNER: u32 = 11;
const RAMP: u32 = 12;
const DISPREEL: u32 = 17;
const LIGHTSEQ: u32 = 18;
const PRIMITIVE: u32 = 19;
const FLASHER: u32 = 20;
const RUBBER: u32 = 21;
const HITTARGET: u32 = 22;
const BALL: u32 = 23;
const PARTGROUP: u32 = 24;

struct Part {
    stream: String,
    /// Offsets of the content of the fields that fixes change
    friction_at: Option<usize>,
    dilb_at: Option<usize>,
    intensity_at: Option<usize>,
    interval_at: Option<usize>,
    kind: u32,
    name: String,
    timer_enabled: bool,
    timer_interval: i32,
    friction: Option<f32>,
    // Primitive
    static_rendering: bool,
    visible: bool,
    disable_lighting_below: f32,
    material: String,
    image: String,
    // Light
    intensity: f32,
    // Textbox
    is_dmd: bool,
    text: String,
}

impl Part {
    fn parse(path: String, stream: &[u8]) -> Option<Self> {
        let kind = u32::from_le_bytes(stream.get(..4)?.try_into().unwrap());
        let recs = records(stream, 4);
        let friction_tag: Option<&[u8; 4]> = match kind {
            FLIPPER => Some(b"FRIC"),
            GATE => Some(b"GFRC"),
            HITTARGET | PRIMITIVE | RAMP | RUBBER => Some(b"RFCT"),
            SURFACE => Some(b"WFCT"),
            _ => None,
        };
        let friction = friction_tag.and_then(|t| find(&recs, t));
        Some(Self {
            stream: path,
            friction_at: friction.map(|r| r.offset),
            dilb_at: find(&recs, b"DILB").map(|r| r.offset),
            intensity_at: find(&recs, b"BWTH").map(|r| r.offset),
            interval_at: find(&recs, b"TMIN").map(|r| r.offset),
            kind,
            name: find(&recs, b"NAME").map(|r| r.wide_string()).unwrap_or_default(),
            timer_enabled: find(&recs, b"TMON").and_then(|r| r.bool()).unwrap_or(false),
            timer_interval: find(&recs, b"TMIN").and_then(|r| r.i32()).unwrap_or(100),
            friction: friction.and_then(|r| r.f32()),
            static_rendering: find(&recs, b"STRE").and_then(|r| r.bool()).unwrap_or(true),
            visible: find(&recs, b"TVIS").and_then(|r| r.bool()).unwrap_or(true),
            disable_lighting_below: find(&recs, b"DILB").and_then(|r| r.f32()).unwrap_or(1.0),
            material: find(&recs, b"MATR").map(|r| r.string()).unwrap_or_default(),
            image: find(&recs, b"IMAG").map(|r| r.string()).unwrap_or_default(),
            intensity: find(&recs, b"BWTH").and_then(|r| r.f32()).unwrap_or(1.0),
            is_dmd: find(&recs, b"IDMD").and_then(|r| r.bool()).unwrap_or(false),
            text: find(&recs, b"TEXT").map(|r| r.string()).unwrap_or_default(),
        })
    }
}

struct Material {
    friction_at: Option<usize>,
    name: String,
    opacity_active: bool,
    opacity: f32,
    friction: f32,
}

/// Materials of the table: the MATR records (10.8+), else the legacy MATE/PHMA arrays
fn materials(game_data: &[Record], version: i32) -> Vec<Material> {
    let count = find(game_data, b"MASI").and_then(|r| r.i32()).unwrap_or(0).max(0) as usize;
    let mut legacy: Vec<Material> = Vec::new();
    if let Some(mate) = find(game_data, b"MATE") {
        for m in mate.data.chunks_exact(76).take(count) {
            legacy.push(Material {
                friction_at: None,
                name: text_from_bytes(&m[..32].split(|&c| c == 0).next().unwrap_or(&[])),
                opacity: f32::from_le_bytes(m[68..72].try_into().unwrap()),
                opacity_active: m[72] & 1 != 0,
                friction: 0.0,
            });
        }
    }
    if let Some(phma) = find(game_data, b"PHMA") {
        let by_index = legacy.len() == count;
        for (i, p) in phma.data.chunks_exact(48).take(count).enumerate() {
            let friction = f32::from_le_bytes(p[40..44].try_into().unwrap());
            let name = text_from_bytes(&p[..32].split(|&c| c == 0).next().unwrap_or(&[]));
            let target = if by_index { legacy.get_mut(i) } else { legacy.iter_mut().find(|m| m.name == name) };
            if let Some(m) = target {
                m.friction = friction;
                m.friction_at = Some(phma.offset + i * 48 + 40);
            }
        }
    }
    let modern: Vec<Material> = game_data
        .iter()
        .filter(|r| r.tag == fid(b"MATR"))
        .map(|r| {
            let sub = records(r.data, 0);
            Material {
                friction_at: find(&sub, b"FRIC").map(|f| r.offset + f.offset),
                name: find(&sub, b"NAME").map(|r| r.string()).unwrap_or_default(),
                opacity_active: find(&sub, b"EOPA").and_then(|r| r.bool()).unwrap_or(false),
                opacity: find(&sub, b"OPAC").and_then(|r| r.f32()).unwrap_or(1.0),
                friction: find(&sub, b"FRIC").and_then(|r| r.f32()).unwrap_or(0.3),
            }
        })
        .collect();
    if modern.is_empty() || version < 1080 { legacy } else { modern }
}

/// Name and opacity flag of an image stream (OPAQ, as computed by VPX when the image was imported)
pub fn image_info(stream: &[u8]) -> Option<(String, bool)> {
    let recs = records(stream, 0);
    let name = find(&recs, b"NAME")?.string();
    Some((name, find(&recs, b"OPAQ").and_then(|r| r.bool()).unwrap_or(true)))
}

/// A function or sub declaration of the script
struct Declaration {
    /// '<class>.<name>' (lower case, class empty outside of classes)
    full: String,
    /// The name (lower case), its line (counted like VPX) and byte position
    name: String,
    line: i32,
    pos: usize,
}

/// Port of PinTable::ParseScript: the (lower case) identifiers of the script and its function
/// declarations, in script order
fn parse_script(script: &[u8]) -> (Vec<String>, Vec<Declaration>) {
    let mut functions: Vec<Declaration> = Vec::new();
    let mut identifiers: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut in_class = String::new();
    let (mut next_is_func, mut next_is_end, mut next_is_class, mut in_string, mut in_comment) = (false, false, false, false, false);
    let mut word_start: Option<usize> = None;
    let mut line = 0;
    for (pos, &c) in script.iter().enumerate() {
        if c == 0 {
            break;
        }
        if in_comment {
        } else if c == b'"' {
            in_string = !in_string;
        } else if !in_string {
            if c == b'\'' {
                in_comment = true;
            } else if matches!(c, b' ' | b'\r' | b'\t' | b'\n' | b'.' | b':' | b'(' | b')' | b'[' | b']') {
                if let Some(start) = word_start {
                    let word = text_from_bytes(&script[start..pos]).to_ascii_lowercase();
                    match word.as_str() {
                        "end" | "exit" => {
                            next_is_func = false;
                            next_is_end = true;
                        }
                        "class" => {
                            if next_is_end {
                                in_class.clear();
                            }
                            next_is_class = !next_is_end;
                            next_is_end = false;
                        }
                        "function" | "sub" => {
                            next_is_func = !next_is_end;
                            next_is_end = false;
                        }
                        _ => {
                            if word.as_bytes()[0].is_ascii_lowercase() {
                                if next_is_class {
                                    in_class = word.clone();
                                } else if next_is_func {
                                    let full = format!("{in_class}.{word}");
                                    functions.push(Declaration { full, name: word.clone(), line, pos: start });
                                } else if seen.insert(word.clone()) {
                                    identifiers.push(word);
                                }
                            }
                            next_is_func = false;
                            next_is_end = false;
                            next_is_class = false;
                        }
                    }
                }
                word_start = None;
            } else if word_start.is_none() {
                word_start = Some(pos);
            }
        }
        if c == b'\n' {
            in_comment = false;
            line += 1;
        }
    }
    (identifiers, functions)
}

/// The words of a script line outside of strings and comments (lower case)
fn code_words(line: &[u8]) -> (Vec<String>, bool) {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_string = false;
    let mut commented = false;
    for &c in line {
        if c == b'"' {
            in_string = !in_string;
        } else if !in_string && c == b'\'' {
            commented = true;
            break;
        }
        if !in_string && (c.is_ascii_alphanumeric() || c == b'_') {
            word.push(c.to_ascii_lowercase() as char);
        } else {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            if !in_string && c == b':' {
                words.push(":".into());
            } else if !in_string && !c.is_ascii_whitespace() && c != b'"' {
                words.push((c as char).to_string());
            }
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    (words, commented)
}

/// The line range (start of the first line, end of the last line) of the declaration at 'pos':
/// from its 'Sub' / 'Function' line to its 'End Sub' / 'End Function' line. None when other
/// statements share these lines, so that commenting them out would remove more than the declaration
fn declaration_lines(script: &[u8], pos: usize) -> Option<(usize, usize)> {
    let start = script[..pos].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1);
    let line_end = |from: usize| script[from..].iter().position(|&c| c == b'\n').map_or(script.len(), |p| from + p);
    // Before the name: only [Public|Private] [Default] Sub|Function
    let (head, _) = code_words(&script[start..pos]);
    let head: Vec<&str> = head.iter().map(String::as_str).collect();
    let keyword = match head.as_slice() {
        [k] | ["public" | "private", k] | ["public", "default", k] => *k,
        _ => return None,
    };
    if keyword != "sub" && keyword != "function" {
        return None;
    }
    let mut line_start = start;
    let mut from = pos;
    loop {
        let end = line_end(line_start);
        let (words, _) = code_words(&script[from..end]);
        if let Some(i) = words.windows(2).position(|w| w[0] == "end" && w[1] == keyword) {
            // Nothing may follow on the same line
            return (i + 2 == words.len()).then_some((start, end));
        }
        if end >= script.len() {
            return None;
        }
        line_start = end + 1;
        from = line_start;
    }
}

/// The script with the given declarations commented out (line by line, so that the line numbers
/// stay the same)
fn comment_out(script: &[u8], blocks: &[(usize, usize)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(script.len() + blocks.len() * 64);
    let mut last = 0;
    let mut blocks = blocks.to_vec();
    blocks.sort();
    for (start, end) in blocks {
        if start < last {
            continue;
        }
        out.extend_from_slice(&script[last..start]);
        out.extend_from_slice(b"'DUPLICATE, superseded by the later declaration (VPX Optimizer): ");
        for (i, line) in script[start..end].split(|&c| c == b'\n').enumerate() {
            if i > 0 {
                out.extend_from_slice(b"\n'");
            }
            out.extend_from_slice(line);
        }
        last = end;
    }
    out.extend_from_slice(&script[last..]);
    out
}

/// The name of the cache function of the FlexDMD fix
const FLEX_CACHE: &str = "VPXOptFlexBitmap";

/// Script lines that create a FlexDMD image only for its bitmap ('FlexDMD.NewImage("", id).Bitmap',
/// as JP's DMD code does for every character at every update) use a cache instead: every new image
/// object stays alive in FlexDMD, so the table gets slower and slower.
/// Returns the new script and the number of replaced places.
fn flexdmd_cache(script: &[u8]) -> Option<(Vec<u8>, usize)> {
    let lower = script.to_ascii_lowercase();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = Vec::with_capacity(script.len() + 1024);
    let mut last = 0;
    let mut count = 0;
    let mut object: Option<Vec<u8>> = None;
    let mut from = 0;
    while let Some(found) = find_bytes(&lower[from..], b".newimage(") {
        let dot = from + found;
        from = dot + 1;
        // The FlexDMD object in front of it
        let mut start = dot;
        while start > 0 && ident(script[start - 1]) {
            start -= 1;
        }
        if start == dot || (start > 0 && script[start - 1] == b'.') {
            continue;
        }
        let name = &script[start..dot];
        // Not in a comment or a string: an even number of quotes before it on its line, no comment mark
        let line_start = script[..start].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1);
        let before = &script[line_start..start];
        if before.iter().filter(|&&c| c == b'"').count() % 2 != 0 || code_comment(before) {
            continue;
        }
        // The arguments: the name of the image, then its id, up to the closing parenthesis
        let args_start = dot + b".newimage(".len();
        let Some((comma, close)) = arguments(script, args_start) else { continue };
        let Some(comma) = comma else { continue };
        let id = &script[comma + 1..close];
        let mut after = close + 1;
        while after < script.len() && (script[after] == b' ' || script[after] == b'\t') {
            after += 1;
        }
        if !lower[after..].starts_with(b".bitmap") || lower.get(after + 7).is_some_and(|&c| ident(c)) {
            continue;
        }
        match &object {
            Some(o) if !o.eq_ignore_ascii_case(name) => return None, // two different FlexDMD objects
            Some(_) => {}
            None => object = Some(name.to_vec()),
        }
        out.extend_from_slice(&script[last..start]);
        out.extend_from_slice(FLEX_CACHE.as_bytes());
        out.push(b'(');
        out.extend_from_slice(id.trim_ascii());
        out.push(b')');
        last = after + 7;
        from = last;
        count += 1;
    }
    let object = String::from_utf8_lossy(&object?).into_owned();
    out.extend_from_slice(&script[last..]);
    let helper = [
        "' VPX Optimizer: FlexDMD bitmaps are created once and then reused (a new image at every DMD update slows the table down)".to_string(),
        "Dim VPXOptFlexImages, VPXOptFlexBitmaps, VPXOptFlexOwner".to_string(),
        format!("Function {FLEX_CACHE}(id)"),
        format!("    If IsEmpty(VPXOptFlexOwner) Then Set VPXOptFlexOwner = Nothing"),
        format!("    If Not VPXOptFlexOwner Is {object} Then"),
        "        Set VPXOptFlexImages = CreateObject(\"Scripting.Dictionary\")".to_string(),
        "        Set VPXOptFlexBitmaps = CreateObject(\"Scripting.Dictionary\")".to_string(),
        format!("        Set VPXOptFlexOwner = {object}"),
        "    End If".to_string(),
        "    If Not VPXOptFlexBitmaps.Exists(id) Then".to_string(),
        format!("        VPXOptFlexImages.Add id, {object}.NewImage(\"\", id)"),
        "        VPXOptFlexBitmaps.Add id, VPXOptFlexImages(id).Bitmap".to_string(),
        "    End If".to_string(),
        format!("    Set {FLEX_CACHE} = VPXOptFlexBitmaps(id)"),
        "End Function".to_string(),
    ];
    let helper: Vec<&str> = helper.iter().map(String::as_str).collect();
    append_lines(&mut out, script, &helper);
    Some((out, count))
}

/// The lines of a script, each with its line end
fn script_lines(script: &[u8]) -> Vec<&[u8]> {
    script.split_inclusive(|&c| c == b'\n').collect()
}

/// A line without its line end, and the line end
fn split_line_end(line: &[u8]) -> (&[u8], &[u8]) {
    let n = line.iter().rev().take_while(|&&c| c == b'\n' || c == b'\r').count();
    line.split_at(line.len() - n)
}

/// The code part of a line (before a comment mark outside of strings)
fn code_part(line: &[u8]) -> &[u8] {
    let mut in_string = false;
    for (i, &c) in line.iter().enumerate() {
        match c {
            b'"' => in_string = !in_string,
            b'\'' if !in_string => return &line[..i],
            _ => {}
        }
    }
    line
}

fn ends_with_ci(s: &[u8], end: &[u8]) -> bool {
    s.len() >= end.len() && s[s.len() - end.len()..].eq_ignore_ascii_case(end)
}

/// After the bitmap cache: '<scene>.GetImage(<name>).Bitmap = VPXOptFlexBitmap(<id>)' only sets the
/// bitmap when the image shows a different one (JP's DMD sets all 40 characters at every update,
/// also the unchanged ones). Only done if the script sets no FlexDMD bitmap in another way.
/// Returns the new script and the number of replaced places.
fn flexdmd_skip_unchanged(script: &[u8]) -> Option<(Vec<u8>, usize)> {
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let cache = FLEX_CACHE.as_bytes();
    let mut out = Vec::with_capacity(script.len() + 1024);
    let mut count = 0;
    let mut scene_name: Option<Vec<u8>> = None;
    for line in script_lines(script) {
        let (text, line_end) = split_line_end(line);
        let code = code_part(text);
        let lower = code.to_ascii_lowercase();
        // Any other assignment of a bitmap: leave everything as it is
        let assignments = (0..lower.len())
            .filter(|&i| lower[i..].starts_with(b".bitmap") && lower[i + 7..].iter().find(|&&c| c != b' ' && c != b'\t') == Some(&b'='))
            .count();
        if assignments == 0 {
            out.extend_from_slice(line);
            continue;
        }
        let mut call_text = cache.to_ascii_lowercase();
        call_text.push(b'(');
        let call = find_bytes(&lower, &call_text)?;
        if assignments != 1 {
            return None;
        }
        let rewrite = (|| {
            let left = code[..call].trim_ascii_end();
            let left = left.strip_suffix(b"=")?.trim_ascii_end();
            if !ends_with_ci(left, b".bitmap") {
                return None;
            }
            let left = left[..left.len() - 7].trim_ascii_end().strip_suffix(b")")?;
            // The opening parenthesis of GetImage(...)
            let mut depth = 0;
            let mut open = None;
            for i in (0..left.len()).rev() {
                match left[i] {
                    b')' => depth += 1,
                    b'(' if depth == 0 => {
                        open = Some(i);
                        break;
                    }
                    b'(' => depth -= 1,
                    _ => {}
                }
            }
            let open = open?;
            let name = left[open + 1..].trim_ascii();
            let before = &left[..open];
            if !ends_with_ci(before, b".getimage") {
                return None;
            }
            let scene_end = before.len() - 9;
            let mut scene_start = scene_end;
            while scene_start > 0 && ident(before[scene_start - 1]) {
                scene_start -= 1;
            }
            if scene_start == scene_end || (scene_start > 0 && !matches!(before[scene_start - 1], b' ' | b'\t' | b':')) {
                return None;
            }
            let scene = &before[scene_start..scene_end];
            let (comma, close) = arguments(code, call + cache.len() + 1)?;
            if comma.is_some() {
                return None;
            }
            let id = code[call + cache.len() + 1..close].trim_ascii();
            let rest = &text[close + 1..];
            if !(rest.trim_ascii().is_empty() || rest.trim_ascii_start().starts_with(b":") || rest.trim_ascii_start().starts_with(b"'")) {
                return None;
            }
            let mut new = text[..scene_start].to_vec();
            new.extend_from_slice(b"VPXOptFlexSet ");
            new.extend_from_slice(scene);
            new.extend_from_slice(b", ");
            new.extend_from_slice(name);
            new.extend_from_slice(b", ");
            new.extend_from_slice(id);
            new.extend_from_slice(rest);
            Some((new, scene.to_vec()))
        })();
        let (new, scene) = rewrite?;
        match &scene_name {
            Some(s) if !s.eq_ignore_ascii_case(&scene) => return None,
            Some(_) => {}
            None => scene_name = Some(scene),
        }
        out.extend_from_slice(&new);
        out.extend_from_slice(line_end);
        count += 1;
    }
    scene_name?;
    append_lines(
        &mut out,
        script,
        &[
            "' VPX Optimizer: a DMD image only gets a new bitmap when it shows a different one",
            "Dim VPXOptFlexShown, VPXOptFlexScene",
            "Sub VPXOptFlexSet(scene, name, id)",
            "    If IsEmpty(VPXOptFlexScene) Then Set VPXOptFlexScene = Nothing",
            "    If Not VPXOptFlexScene Is scene Then",
            "        Set VPXOptFlexShown = CreateObject(\"Scripting.Dictionary\")",
            "        Set VPXOptFlexScene = scene",
            "    End If",
            "    If VPXOptFlexShown.Exists(name) Then",
            "        If VPXOptFlexShown(name) = id Then Exit Sub",
            "    End If",
            &format!("    scene.GetImage(name).Bitmap = {FLEX_CACHE}(id)"),
            "    VPXOptFlexShown(name) = id",
            "End Sub",
        ],
    );
    Some((out, count))
}

/// 'ExecuteGlobal "Sub " & name & "<always the same code>"' (as in JP's FlashForMs) compiles the same
/// Sub again at every call, which makes the table stutter: it is only done the first time for a name.
/// Returns the new script and the number of changed places.
fn execute_once(script: &[u8]) -> Option<(Vec<u8>, usize)> {
    let mut out = Vec::with_capacity(script.len() + 512);
    let mut count = 0;
    for line in script_lines(script) {
        let (text, line_end) = split_line_end(line);
        let code = code_part(text);
        let indent = code.len() - code.trim_ascii_start().len();
        let statement = code.trim_ascii();
        let lower = statement.to_ascii_lowercase();
        let rewritten = (|| {
            let rest = lower.strip_prefix(b"executeglobal")?.trim_ascii_start();
            let rest = rest.strip_prefix(b"\"sub \"")?.trim_ascii_start();
            let rest = rest.strip_prefix(b"&")?;
            // The name expression, up to the next '&' outside of strings and parentheses
            let name_start = statement.len() - rest.len();
            let mut depth = 0;
            let mut in_string = false;
            let mut name_end = None;
            for (i, &c) in statement.iter().enumerate().skip(name_start) {
                match c {
                    b'"' => in_string = !in_string,
                    _ if in_string => {}
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    b'&' if depth == 0 => {
                        name_end = Some(i);
                        break;
                    }
                    b':' if depth == 0 => return None,
                    _ => {}
                }
            }
            let name_end = name_end?;
            let name = statement[name_start..name_end].trim_ascii();
            // The rest: only string literals joined with '&' (the same code at every call)
            let mut tail = statement[name_end..].trim_ascii();
            while !tail.is_empty() {
                tail = tail.strip_prefix(b"&")?.trim_ascii_start();
                tail = tail.strip_prefix(b"\"")?;
                let mut i = 0;
                loop {
                    match tail.get(i) {
                        None => return None,
                        Some(b'"') if tail.get(i + 1) == Some(&b'"') => i += 2,
                        Some(b'"') => break,
                        Some(_) => i += 1,
                    }
                }
                tail = tail[i + 1..].trim_ascii_start();
            }
            if name.is_empty() {
                return None;
            }
            let mut new = code[..indent].to_vec();
            new.extend_from_slice(b"If VPXOptFirstDefinition(");
            new.extend_from_slice(name);
            new.extend_from_slice(b") Then ");
            new.extend_from_slice(&text[indent..]);
            Some(new)
        })();
        match rewritten {
            Some(new) => {
                out.extend_from_slice(&new);
                out.extend_from_slice(line_end);
                count += 1;
            }
            None => out.extend_from_slice(line),
        }
    }
    if count == 0 {
        return None;
    }
    append_lines(
        &mut out,
        script,
        &[
            "' VPX Optimizer: a Sub that is always the same is only compiled (ExecuteGlobal) the first time",
            "Dim VPXOptDefinedSubs",
            "Function VPXOptFirstDefinition(name)",
            "    If IsEmpty(VPXOptDefinedSubs) Then Set VPXOptDefinedSubs = CreateObject(\"Scripting.Dictionary\")",
            "    VPXOptFirstDefinition = Not VPXOptDefinedSubs.Exists(LCase(name))",
            "    If VPXOptFirstDefinition Then VPXOptDefinedSubs.Add LCase(name), True",
            "End Function",
        ],
    );
    Some((out, count))
}

/// The name of the helper of the registry fix
const REG_READ: &str = "VPXOptRegRead";

/// '<shell>.RegRead(<key>)' stops the table with a script error when the key does not exist, e.g.
/// the nvram directory of Visual PinMAME ('HKCU\Software\Freeware\Visual PinMame\globals\...') when
/// VPinMAME is not installed or not set up in the registry (VPX with its PinMAME plugin). Such calls
/// go through 'VPXOptRegRead(<shell>, <key>)', which returns "" for a missing key. Calls under 'On
/// Error Resume Next' are left alone: the script handles the error itself (and may check 'Err').
/// Returns the new script and the number of replaced places.
fn safe_reg_read(script: &[u8]) -> Option<(Vec<u8>, usize)> {
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = Vec::with_capacity(script.len() + 512);
    let mut count = 0;
    // 'On Error Resume Next' active in the current procedure, and at global level
    let mut resume = false;
    let mut global_resume = false;
    let mut in_procedure = false;
    for line in script_lines(script) {
        let (text, _) = split_line_end(line);
        let code = code_part(text);
        let lower = code.to_ascii_lowercase();
        // The statements of the line (split at ':' outside of strings)
        let mut statements = Vec::new();
        let mut in_string = false;
        let mut start = 0;
        for (i, &c) in lower.iter().enumerate() {
            match c {
                b'"' => in_string = !in_string,
                b':' if !in_string => {
                    statements.push((start, i));
                    start = i + 1;
                }
                _ => {}
            }
        }
        statements.push((start, lower.len()));
        let mut last = 0;
        for (s, e) in statements {
            let words: Vec<&[u8]> = lower[s..e].split(|c| c.is_ascii_whitespace()).filter(|w| !w.is_empty()).collect();
            let mut w = words.as_slice();
            if let [b"public" | b"private", rest @ ..] = w {
                w = rest;
            }
            let proc_word = |x: &[u8]| matches!(x, b"sub" | b"function" | b"property");
            match w {
                [first, ..] if proc_word(first) => {
                    if !in_procedure {
                        global_resume = resume;
                    }
                    in_procedure = true;
                    resume = false;
                }
                [b"end", second, ..] if proc_word(second) => {
                    in_procedure = false;
                    resume = global_resume;
                }
                _ => {}
            }
            let joined = words.join(&b' ');
            if find_bytes(&joined, b"on error resume next").is_some() {
                resume = true;
            } else if find_bytes(&joined, b"on error goto 0").is_some() {
                resume = false;
            }
            if resume {
                continue;
            }
            // '<identifier>.RegRead(' in this statement, outside of strings
            let mut in_string = false;
            let mut i = s;
            while i < e {
                let c = lower[i];
                if c == b'"' {
                    in_string = !in_string;
                } else if !in_string && c == b'.' && lower[i..e].starts_with(b".regread") {
                    let mut after = i + b".regread".len();
                    while after < e && (lower[after] == b' ' || lower[after] == b'\t') {
                        after += 1;
                    }
                    let mut obj = i;
                    while obj > s && ident(code[obj - 1]) {
                        obj -= 1;
                    }
                    let plain = obj < i && !code[obj].is_ascii_digit() && (obj == 0 || code[obj - 1] != b'.');
                    if plain && after < e && lower[after] == b'(' {
                        out.extend_from_slice(&text[last..obj]);
                        out.extend_from_slice(REG_READ.as_bytes());
                        out.push(b'(');
                        out.extend_from_slice(&code[obj..i]);
                        out.extend_from_slice(b", ");
                        last = after + 1;
                        count += 1;
                        i = after;
                    }
                }
                i += 1;
            }
        }
        out.extend_from_slice(&line[last..]);
    }
    if count == 0 {
        return None;
    }
    let helper = [
        "' VPX Optimizer: a registry key that does not exist (e.g. Visual PinMAME not installed) gives \"\" instead of a script error".to_string(),
        format!("Function {REG_READ}(shell, key)"),
        format!("    {REG_READ} = \"\""),
        "    On Error Resume Next".to_string(),
        format!("    {REG_READ} = shell.RegRead(key)"),
        "    Err.Clear".to_string(),
        "End Function".to_string(),
    ];
    let helper: Vec<&str> = helper.iter().map(String::as_str).collect();
    append_lines(&mut out, script, &helper);
    Some((out, count))
}

/// The note appended to a line whose 'NVOffset' call is commented out
const NVOFFSET_NOTE: &str = " ' NVOffset is not supported by VPX 10.9 (VPX Optimizer)";

/// 'NVOffset (n)' (a separate nvram file per table of the same ROM) is no longer supported by
/// VPX 10.9 and stops the table with a script error: the call is commented out (as the last
/// statement of a line, also as the only action of a one-line 'If ... Then'), or removed when other
/// statements follow it on the line ('a : : b' is valid VBScript). Not done when the script defines
/// its own 'NVOffset'. Returns the new script and the number of changed places.
fn nvoffset_off(script: &[u8]) -> Option<(Vec<u8>, usize)> {
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    // The words of a statement, lower case
    let words = |s: &[u8]| -> Vec<Vec<u8>> {
        s.to_ascii_lowercase().split(|&c| !ident(c)).filter(|w| !w.is_empty()).map(<[u8]>::to_vec).collect()
    };
    let is_call = |w: &[Vec<u8>]| -> bool {
        let w = if w.first().is_some_and(|f| f == b"call") { &w[1..] } else { w };
        w.first().is_some_and(|f| f == b"nvoffset")
    };
    // The script's own NVOffset
    for line in script_lines(script) {
        let w = words(code_part(split_line_end(line).0));
        let w = if w.first().is_some_and(|f| f == b"public" || f == b"private") { &w[1..] } else { &w[..] };
        if w.len() >= 2 && (w[0] == b"sub" || w[0] == b"function") && w[1] == b"nvoffset" {
            return None;
        }
    }
    let mut out = Vec::with_capacity(script.len() + 256);
    let mut count = 0;
    for line in script_lines(script) {
        let (text, line_end) = split_line_end(line);
        let code = code_part(text);
        // The statements of the line (split at ':' outside of strings)
        let mut statements = Vec::new();
        let mut in_string = false;
        let mut start = 0;
        for (i, &c) in code.iter().enumerate() {
            match c {
                b'"' => in_string = !in_string,
                b':' if !in_string => {
                    statements.push((start, i));
                    start = i + 1;
                }
                _ => {}
            }
        }
        statements.push((start, code.len()));
        let last = statements.len() - 1;
        let mut new = text.to_vec();
        let mut commented = None;
        let mut removed = Vec::new();
        for (n, &(s, e)) in statements.iter().enumerate() {
            let w = words(&code[s..e]);
            // A one-line If whose action is the call
            let then = w.iter().position(|x| x == b"then");
            let call_in_if = w.first().is_some_and(|f| f == b"if") && then.is_some_and(|t| is_call(&w[t + 1..]) && !w[t + 1..].iter().any(|x| x == b"else"));
            if is_call(&w) || (call_in_if && n == last) {
                let indent = code[s..e].len() - code[s..e].trim_ascii_start().len();
                if n == last {
                    commented = Some(s + indent);
                } else {
                    removed.push((s + indent, e));
                }
            }
        }
        if commented.is_none() && removed.is_empty() {
            out.extend_from_slice(line);
            continue;
        }
        count += 1;
        if let Some(at) = commented {
            new.insert(at, b'\'');
            new.extend_from_slice(NVOFFSET_NOTE.as_bytes());
        }
        for &(s, e) in removed.iter().rev() {
            new.splice(s..e, std::iter::once(b' '));
        }
        if commented.is_none() {
            new.extend_from_slice(if code.len() < text.len() { b" -" } else { b" '" });
            new.extend_from_slice(NVOFFSET_NOTE.trim_start().trim_start_matches('\'').as_bytes());
        }
        out.extend_from_slice(&new);
        out.extend_from_slice(line_end);
    }
    (count > 0).then_some((out, count))
}

/// The state of the script regarding 'NVOffset'
pub enum NvOffset {
    Unused,
    /// Already commented out by VPX Optimizer
    Removed,
    /// Number of calls and the change that comments them out
    Found(usize, Change),
}

/// Only the 'NVOffset' fix of the audit, for '--nvoffset-only'
pub fn nvoffset(file: &VpxFile) -> NvOffset {
    let game_data = file.stream(GD).map(|d| records(d, 0)).unwrap_or_default();
    let Some(r) = find(&game_data, b"CODE") else { return NvOffset::Unused };
    if let Some((script, places)) = nvoffset_off(r.data) {
        let mut bytes = (script.len() as i32).to_le_bytes().to_vec();
        bytes.extend_from_slice(&script);
        return NvOffset::Found(places, Change::Patch { stream: GD.to_string(), offset: r.offset - 4, len: 4 + r.data.len(), bytes });
    }
    let note = NVOFFSET_NOTE.trim_start().trim_start_matches('\'').trim_start().as_bytes();
    if r.data.windows(note.len()).any(|w| w == note) { NvOffset::Removed } else { NvOffset::Unused }
}

/// The change that makes 'script' the table's script, for '--embed-vbs'.
/// None if the table has no script record; Some(None) if it holds this script already
pub fn replace_script(file: &VpxFile, script: &[u8]) -> Option<Option<Change>> {
    let game_data = file.stream(GD).map(|d| records(d, 0)).unwrap_or_default();
    let r = find(&game_data, b"CODE")?;
    if r.data == script {
        return Some(None);
    }
    let mut bytes = (script.len() as i32).to_le_bytes().to_vec();
    bytes.extend_from_slice(script);
    Some(Some(Change::Patch { stream: GD.to_string(), offset: r.offset - 4, len: 4 + r.data.len(), bytes }))
}

/// What a timer Sub does, when it does not change the game
#[derive(Clone, Copy, Debug, PartialEq)]
enum TimerUse {
    /// Only moves or shows objects (ball shadows, flipper shadows): once per frame is enough
    Visual,
    /// Only copies the FlexDMD picture to VPX's DMD (DMDColoredPixels = FlexDMD.DmdColoredPixels):
    /// FlexDMD renders at most 60 pictures per second
    DmdCopy,
}

/// The interval for a DMD copy timer: just above 60 times per second
const DMD_COPY_INTERVAL: i32 = 17;

/// What the Sub '<name>_Timer' does, if it surely does not change the game: then it may run once per
/// frame (or 60 times per second for the DMD copy) instead of every millisecond. Only local variables
/// may be assigned, and object properties of position, rotation and visibility that do not build on
/// their own value (or the DMD pixels); no Sub of the script and no sound may be called. The script must
/// not change the interval of the timer itself.
fn timer_use(script: &[u8], name: &str) -> Option<TimerUse> {
    let visible = &script[..script.iter().position(|&c| c == 0).unwrap_or(script.len())];
    let text = String::from_utf8_lossy(visible).to_lowercase();
    let name = name.to_lowercase();
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let words = |s: &str| -> Vec<String> { s.split(|c: char| !ident(c)).filter(|w| !w.is_empty()).map(String::from).collect() };
    // Code of each line without comments and strings
    let code = |line: &str| -> String {
        let mut out = String::new();
        let mut in_string = false;
        for c in line.chars() {
            match c {
                '"' => in_string = !in_string,
                '\'' if !in_string => break,
                _ if in_string => {}
                _ => out.push(c),
            }
        }
        out
    };
    let lines: Vec<String> = text.lines().map(code).collect();
    // The script changes the interval: leave it
    if lines.iter().any(|l| l.contains(&format!("{name}.interval")) || l.contains(&format!("{name}.timerinterval"))) {
        return None;
    }
    // Subs and Functions of the script
    let mut procedures = std::collections::HashSet::new();
    for l in &lines {
        let w = words(l);
        let start = w.iter().position(|x| x != "public" && x != "private" && x != "default").unwrap_or(w.len());
        if let (Some(kind), Some(n)) = (w.get(start), w.get(start + 1))
            && (kind == "sub" || kind == "function")
        {
            procedures.insert(n.clone());
        }
    }
    // The body of the timer Sub
    let timer_sub = format!("{name}_timer");
    let header = |l: &str| {
        let w = words(l);
        let start = w.iter().position(|x| x != "public" && x != "private").unwrap_or(w.len());
        w.get(start).map(String::as_str) == Some("sub") && w.get(start + 1) == Some(&timer_sub)
    };
    if lines.iter().filter(|l| header(l)).count() != 1 {
        return None;
    }
    let first = lines.iter().position(|l| header(l))?;
    let mut body = Vec::new();
    for l in &lines[first + 1..] {
        let w = words(l);
        if w.first().map(String::as_str) == Some("end") && w.get(1).map(String::as_str) == Some("sub") {
            break;
        }
        body.extend(l.split(':').map(|s| s.trim().to_string()));
    }
    let locals: std::collections::HashSet<String> = body.iter().filter(|s| s.starts_with("dim ")).flat_map(|s| words(&s[4..])).collect();
    // An expression may read anything but must not call a Sub of the script or something with side effects
    let pure = |e: &str| words(e).iter().all(|w| !procedures.contains(w) && !SIDE_EFFECTS.contains(&w.as_str()));
    if body.iter().all(|s| s.is_empty()) {
        return None;
    }
    // Object properties of position, rotation and visibility, set from something other than their own value
    let visual = |lhs: &str, rhs: &str| {
        lhs.rfind('.').is_some_and(|dot| VISUAL_PROPERTIES.contains(&&lhs[dot + 1..])) && !rhs.replace(' ', "").contains(&lhs.replace(' ', ""))
    };
    if body.iter().all(|s| timer_statement(s, &locals, &pure, &visual)) {
        return Some(TimerUse::Visual);
    }
    let dmd = |lhs: &str, _: &str| DMD_TARGETS.contains(&lhs);
    let reads_dmd = body.iter().any(|s| s.contains(".dmdpixels") || s.contains(".dmdcoloredpixels"));
    (reads_dmd && body.iter().all(|s| timer_statement(s, &locals, &pure, &dmd))).then_some(TimerUse::DmdCopy)
}

/// What a DMD copy timer may set
const DMD_TARGETS: [&str; 4] = ["dmdwidth", "dmdheight", "dmdpixels", "dmdcoloredpixels"];

const VISUAL_PROPERTIES: [&str; 16] =
    ["x", "y", "z", "visible", "rotx", "roty", "rotz", "transx", "transy", "transz", "objrotx", "objroty", "objrotz", "size_x", "size_y", "size_z"];
const SIDE_EFFECTS: [&str; 12] =
    ["playsound", "stopsound", "playmusic", "execute", "executeglobal", "eval", "msgbox", "createobject", "createball", "createsizedball", "destroyball", "kick"];

/// One statement of a timer Sub that does not change the game (lower case, without comments and
/// strings): 'target' says which assignments besides local variables are allowed
fn timer_statement(s: &str, locals: &std::collections::HashSet<String>, pure: &dyn Fn(&str) -> bool, target: &dyn Fn(&str, &str) -> bool) -> bool {
    let s = s.trim();
    let first = s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
    match first {
        "" => return s.is_empty(),
        "dim" => return true,
        "next" => return true,
        "else" => return s == "else",
        "end" => return s == "end if",
        "exit" => return s == "exit sub" || s == "exit for",
        "for" => return pure(s),
        "if" | "elseif" => {
            let Some(t) = s.find(" then") else { return false };
            let (condition, rest) = (&s[..t], s[t + 5..].trim());
            if !pure(condition) {
                return false;
            }
            // Single line If: the statements after Then (and Else)
            return rest.is_empty() || rest.split(" else ").all(|r| timer_statement(r.trim().trim_end_matches("end if").trim(), locals, pure, target));
        }
        _ => {}
    }
    let Some((lhs, rhs)) = s.split_once('=') else { return false };
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    if !pure(rhs) || !pure(lhs) {
        return false;
    }
    locals.contains(lhs) || target(lhs, rhs)
}

/// Appends lines at the end of the script, after an empty line, with the script's line ends

fn append_lines(out: &mut Vec<u8>, script: &[u8], lines: &[&str]) {
    let nl: &[u8] = if script.windows(2).any(|w| w == b"\r\n") { b"\r\n" } else { b"\n" };
    // VBScript only reads the script up to the first NUL byte (some tables end with one):
    // the lines go in before it, otherwise they would not exist for VBScript
    let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    let tail = out.split_off(end);
    if !out.is_empty() && !out.ends_with(b"\n") {
        out.extend_from_slice(nl);
    }
    out.extend_from_slice(nl);
    for line in lines {
        out.extend_from_slice(line.as_bytes());
        out.extend_from_slice(nl);
    }
    out.extend_from_slice(&tail);
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Whether the code of a line up to here contains a comment mark ('), outside of strings
fn code_comment(line: &[u8]) -> bool {
    let mut in_string = false;
    for &c in line {
        match c {
            b'"' => in_string = !in_string,
            b'\'' if !in_string => return true,
            _ => {}
        }
    }
    false
}

/// The position of the first top level comma (if any) and of the closing parenthesis of the
/// arguments starting at 'pos', on the same line
fn arguments(script: &[u8], pos: usize) -> Option<(Option<usize>, usize)> {
    let mut depth = 0;
    let mut in_string = false;
    let mut comma = None;
    for (i, &c) in script.iter().enumerate().skip(pos) {
        match c {
            b'"' => in_string = !in_string,
            _ if in_string => {}
            b'\n' | b'\'' => return None,
            b'(' => depth += 1,
            b')' if depth == 0 => return Some((comma, i)),
            b')' => depth -= 1,
            b',' if depth == 0 && comma.is_none() => comma = Some(i),
            _ => {}
        }
    }
    None
}

/// The images the script loads with FlexDMD straight from the table file ("VPX.<name>").
/// FlexDMD decodes them with .NET's System.Drawing, which cannot read WebP or EXR, so they must
/// stay in their format.
#[derive(Default, Debug)]
pub struct FlexDmdImages {
    /// Lower case names, and whether the name is complete (or only the start of names the script
    /// builds at run time; "" then means every image)
    names: Vec<(String, bool)>,
    /// Names that surely are FlexDMD images: strings on lines that load FlexDMD images
    sure: Vec<(String, bool)>,
}

impl FlexDmdImages {
    pub fn read(file: &VpxFile) -> Self {
        let game_data = file.stream(GD).map(|d| records(d, 0)).unwrap_or_default();
        find(&game_data, b"CODE").map(|r| Self::from_script(r.data)).unwrap_or_default()
    }

    pub fn from_script(script: &[u8]) -> Self {
        let text = String::from_utf8_lossy(script).to_lowercase();
        // Variables that hold "VPX." (FlexPath = "VPX.")
        let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let path_variables: Vec<&str> = text
            .lines()
            .filter_map(|l| {
                let (left, right) = l.split_once('=')?;
                let name = left.trim().trim_start_matches("set ").trim();
                (right.trim().starts_with("\"vpx.\"") && !name.is_empty() && name.chars().all(ident)).then_some(name)
            })
            .collect();
        let has_word = |line: &str, word: &str| {
            line.match_indices(word).any(|(i, _)| {
                !line[..i].chars().next_back().is_some_and(ident) && !line[i + word.len()..].chars().next().is_some_and(ident)
            })
        };
        // Lines that load FlexDMD images
        let loads_images = |line: &str| {
            let code = line.split('\'').next().unwrap_or("");
            code.contains("vpx.") || code.contains("flexdmd") || code.contains("newimage") || path_variables.iter().any(|v| has_word(code, v))
        };
        // The string literals of the script (without comments), whether '&' follows them, and
        // whether their line loads FlexDMD images
        let mut literals: Vec<(&str, bool, bool)> = Vec::new();
        for line in text.lines() {
            let sure = loads_images(line);
            let mut rest = line;
            while let Some(q) = rest.find(['"', '\'']) {
                if rest.as_bytes()[q] == b'\'' {
                    break; // comment
                }
                let body = &rest[q + 1..];
                // "" inside a literal is a quote
                let mut end = 0;
                let b = body.as_bytes();
                while end < b.len() && !(b[end] == b'"' && b.get(end + 1) != Some(&b'"')) {
                    end += if b[end] == b'"' { 2 } else { 1 };
                }
                let literal = &body[..end.min(body.len())];
                rest = body.get(end + 1..).unwrap_or("");
                literals.push((literal, rest.trim_start().starts_with('&'), sure));
            }
        }
        // The name part of "VPX.<name>&<options>"
        let name_of = |s: &str| s.split('&').next().unwrap_or("").trim().to_string();
        let mut names = Vec::new();
        let mut sure = Vec::new();
        let mut dynamic = false;
        for (literal, continued, _) in &literals {
            if let Some(image) = literal.strip_prefix("vpx.") {
                if image.trim().is_empty() {
                    // "VPX." on its own: the name is added at run time, here or later through a
                    // variable (FlexPath = "VPX." ... FlexPath & "background")
                    dynamic = true;
                } else if *continued && !image.contains('&') {
                    // The name goes on at run time
                    if image.trim().is_empty() {
                        dynamic = true;
                    } else {
                        names.push((name_of(image), false));
                    }
                } else {
                    names.push((name_of(image), true));
                }
            }
        }
        // Names written after "VPX." are surely FlexDMD images
        sure.extend(names.iter().filter(|(n, _)| !n.is_empty()).cloned());
        if dynamic {
            // "VPX." & name: the name comes from somewhere in the script, so every image whose name
            // is a string of the script stays (and the start of names that are put together)
            for (literal, continued, on_image_line) in &literals {
                let name = name_of(literal);
                if !name.is_empty() {
                    let mut found = vec![(name.clone(), true)];
                    // "1&region=..." already ends the name; "dig_" & n only starts it
                    if *continued && !literal.contains('&') {
                        found.push((name, false));
                    }
                    if *on_image_line {
                        sure.extend(found.iter().cloned());
                    }
                    names.extend(found);
                }
            }
        }
        Self { names, sure }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn contains(&self, name: &str) -> bool {
        Self::matches(&self.names, name)
    }

    /// Whether the image surely is loaded by FlexDMD (not only a string somewhere in the script)
    pub fn surely_contains(&self, name: &str) -> bool {
        Self::matches(&self.sure, name)
    }

    fn matches(names: &[(String, bool)], name: &str) -> bool {
        let name = name.to_lowercase();
        names.iter().any(|(n, complete)| if *complete { *n == name } else { name.starts_with(n.as_str()) })
    }
}

/// The script (CODE record) of a GameData stream
pub fn script_of(game_data: &[u8]) -> Option<&[u8]> {
    let recs = records(game_data, 0);
    find(&recs, b"CODE").map(|r| r.data)
}

/// A changed line of the script
pub struct ScriptChange {
    /// Line number (1 based)
    pub line: usize,
    pub before: String,
    pub after: String,
}

/// The changes between two versions of a script: the changed lines (the fixes keep the line
/// numbers), and the lines appended at the end
pub fn script_changes(before: &[u8], after: &[u8]) -> (Vec<ScriptChange>, Vec<String>) {
    // Scripts are stored in the Windows code page; Latin-1 is close enough for showing them
    let text = |l: &[u8]| -> String { split_line_end(l).0.iter().map(|&c| c as char).collect() };
    // Only the part VBScript reads, up to a NUL byte
    let visible = |s: &[u8]| -> usize { s.iter().position(|&c| c == 0).unwrap_or(s.len()) };
    let old = script_lines(&before[..visible(before)]);
    let new = script_lines(&after[..visible(after)]);
    let mut changes = Vec::new();
    for (i, (o, n)) in old.iter().zip(&new).enumerate() {
        if split_line_end(o).0 != split_line_end(n).0 {
            changes.push(ScriptChange { line: i + 1, before: text(o), after: text(n) });
        }
    }
    let appended = new.iter().skip(old.len()).map(|l| text(l)).collect();
    (changes, appended)
}

/// The functions of VBScript (and its 'Err' object), lower case
const VBSCRIPT_FUNCTIONS: [&str; 98] = [
    "abs", "array", "asc", "ascw", "atn", "cbool", "cbyte", "ccur", "cdate", "cdbl", "chr", "chrw", "cint", "clng", "cos", "createobject", "csng", "cstr", "date", "dateadd",
    "datediff", "datepart", "dateserial", "datevalue", "day", "err", "escape", "eval", "exp", "filter", "fix", "formatcurrency", "formatdatetime", "formatnumber", "formatpercent",
    "getlocale", "getobject", "getref", "hex", "hour", "inputbox", "instr", "instrrev", "int", "isarray", "isdate", "isempty", "isnull", "isnumeric", "isobject", "join", "lbound",
    "lcase", "left", "len", "loadpicture", "log", "ltrim", "mid", "minute", "month", "monthname", "msgbox", "now", "oct", "replace", "rgb", "right", "rnd", "round", "rtrim",
    "second", "setlocale", "sgn", "sin", "space", "split", "sqr", "strcomp", "string", "strreverse", "tan", "time", "timer", "timeserial", "timevalue", "trim", "typename",
    "ubound", "ucase", "unescape", "vartype", "weekday", "weekdayname", "year", "execute", "executeglobal", "randomize",
];

/// Whether the script may use the object 'name' (lower case), which has the name of a VBScript
/// function: the name outside of comments, also in strings (Eval("InstR")), without a '(' after it
/// (that is a call of the function), or as the start of a Sub name (InstR_Hit)
fn uses_object(script: &[u8], name: &str) -> bool {
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let name = name.as_bytes();
    let script = &script[..script.iter().position(|&c| c == 0).unwrap_or(script.len())];
    script_lines(script).into_iter().any(|line| {
        let code = code_part(split_line_end(line).0).to_ascii_lowercase();
        (0..code.len()).any(|i| {
            if !code[i..].starts_with(name) || (i > 0 && ident(code[i - 1])) {
                return false;
            }
            match code.get(i + name.len()) {
                Some(b'_') => true,
                Some(&c) if ident(c) => false,
                _ => code[i + name.len()..].trim_ascii_start().first() != Some(&b'('),
            }
        })
    })
}

/// The changes that rename a part: its name, and the records of other parts and of collections that
/// refer to it (a surface, a part group, a member of a collection)
fn rename_part(file: &VpxFile, part: &str, old: &str, new: &str) -> Vec<Change> {
    let wide: Vec<u8> = new.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let mut changes = Vec::new();
    for (prefix, start) in [("GameItem", 4), ("Collection", 0)] {
        for i in 0.. {
            let path = format!("/GameStg/{prefix}{i}");
            let Some(stream) = file.stream(&path) else { break };
            for r in records(stream, start) {
                // The own name only in the part itself, no texts of text boxes
                let is_reference = if r.tag == fid(b"NAME") { path == part } else { r.tag != fid(b"TEXT") };
                // An exact [length][UTF-16 text] record
                let is_string = r.len == r.data.len() + 8 && r.i32() == Some(r.data.len() as i32 - 4);
                if is_reference && is_string && r.wide_string().eq_ignore_ascii_case(old) {
                    let mut bytes = (wide.len() as i32 + 8).to_le_bytes().to_vec();
                    bytes.extend_from_slice(&r.tag.to_le_bytes());
                    bytes.extend_from_slice(&(wide.len() as i32).to_le_bytes());
                    bytes.extend_from_slice(&wide);
                    changes.push(Change::Patch { stream: path.clone(), offset: r.pos, len: r.len, bytes });
                }
            }
        }
    }
    changes
}

/// Options of the audit
pub struct Options {
    /// Offer the fix of the legacy ball mapping (it changes how the ball looks)
    pub ball_mapping: bool,
    /// A script file next to the table replaces the script in the table
    pub sidecar_script: bool,
}

const GD: &str = "/GameStg/GameData";

/// A 4 byte patch at 'offset' of 'stream', if the field is in the file
fn patch_at(stream: &str, offset: Option<usize>, value: f32) -> Vec<Change> {
    offset.map(|offset| Change::Patch { stream: stream.to_string(), offset, len: 4, bytes: value.to_le_bytes().to_vec() }).into_iter().collect()
}

/// The audit of the table, without the sound and image format checks.
/// Returns the items VPX lists before the sounds, and the ones it lists after the images.
/// The fixes of the items are the ones VPX's audit offers.
pub fn run(file: &VpxFile, version: i32, options: &Options) -> (Vec<Item>, Vec<Item>) {
    let mut items = Vec::new();
    let mut add = |severity, text: String, fix: Vec<Change>| items.push(Item::new(severity, text).with_fix(fix));

    let game_data = file.stream(GD).map(|d| records(d, 0)).unwrap_or_default();
    let protected = find(&game_data, b"SECB")
        .and_then(|r| r.data.get(32..36))
        .map(|f| u32::from_le_bytes(f.try_into().unwrap()))
        .is_some_and(|flags| flags & 0x8000_0000 != 0 || flags & 2 != 0);
    let script: &[u8] = if protected { &[] } else { find(&game_data, b"CODE").map(|r| r.data).unwrap_or(&[]) };
    let (identifiers, declarations) = parse_script(script);
    // Duplicate declarations: VBScript uses the last one, so the earlier ones are commented out
    // (which does not change what the table does)
    let mut blocks = Vec::new();
    let mut fixable = std::collections::HashSet::new();
    let mut by_name: Vec<(&str, Vec<&Declaration>)> = Vec::new();
    for d in &declarations {
        match by_name.iter_mut().find(|(f, _)| *f == d.full) {
            Some((_, v)) => v.push(d),
            None => by_name.push((&d.full, vec![d])),
        }
    }
    for (full, decls) in by_name.iter().filter(|(_, v)| v.len() > 1) {
        let earlier: Option<Vec<_>> = decls[..decls.len() - 1].iter().map(|d| declaration_lines(script, d.pos)).collect();
        if let Some(earlier) = earlier {
            blocks.extend(earlier);
            fixable.insert(*full);
        }
    }
    // The script changes of VPX Optimizer's own checks, one after the other
    let mut new_script = comment_out(script, &blocks);
    let step = |f: fn(&[u8]) -> Option<(Vec<u8>, usize)>, new_script: &mut Vec<u8>| -> Option<usize> {
        if script.is_empty() {
            return None;
        }
        let (s, places) = f(new_script)?;
        *new_script = s;
        Some(places)
    };
    let flex = step(flexdmd_cache, &mut new_script);
    let flex_unchanged = if flex.is_some() { step(flexdmd_skip_unchanged, &mut new_script) } else { None };
    let execute = step(execute_once, &mut new_script);
    let reg_read = step(safe_reg_read, &mut new_script);
    let nvoffset = step(nvoffset_off, &mut new_script);
    // One change of the whole script for all fixes
    let script_fix: Vec<Change> = match find(&game_data, b"CODE") {
        Some(r) if !blocks.is_empty() || flex.is_some() || execute.is_some() || reg_read.is_some() || nvoffset.is_some() => {
            let mut bytes = (new_script.len() as i32).to_le_bytes().to_vec();
            bytes.extend_from_slice(&new_script);
            vec![Change::Patch { stream: GD.to_string(), offset: r.offset - 4, len: 4 + r.data.len(), bytes }]
        }
        _ => Vec::new(),
    };
    let mut seen = std::collections::HashSet::new();
    for d in &declarations {
        if !seen.insert(&d.full) {
            let fix = if fixable.contains(d.full.as_str()) { script_fix.clone() } else { Vec::new() };
            add(Severity::Error, format!("Duplicate declaration of '{}' in script at line {}", d.name, d.line), fix);
        }
    }
    if let Some(places) = flex {
        add(
            Severity::Warning,
            format!("Script creates a new FlexDMD image for every DMD update ('NewImage(...).Bitmap', {places} places), which slows the table down more and more (check of VPX Optimizer)"),
            script_fix.clone(),
        );
    }
    if let Some(places) = flex_unchanged {
        add(
            Severity::Warning,
            format!("Script sets the bitmap of every FlexDMD image at every DMD update, also of the unchanged ones ({places} places), which costs frame rate (check of VPX Optimizer)"),
            script_fix.clone(),
        );
    }
    if let Some(places) = execute {
        add(
            Severity::Warning,
            format!("Script compiles the same Sub again with 'ExecuteGlobal' at every call ({places} places), which causes stutters (check of VPX Optimizer)"),
            script_fix.clone(),
        );
    }
    if let Some(places) = reg_read {
        add(
            Severity::Error,
            format!("Script reads the registry with 'RegRead' without error handling ({places} places): a missing key (e.g. Visual PinMAME not installed) stops the table with a script error (check of VPX Optimizer)"),
            script_fix.clone(),
        );
    }
    if let Some(places) = nvoffset {
        add(
            Severity::Error,
            format!("Script calls 'NVOffset' ({places} places), which VPX 10.9 no longer supports: the table stops with a script error (check of VPX Optimizer)"),
            script_fix.clone(),
        );
    }
    let has_id = |id: &str| identifiers.iter().any(|i| i == id);

    if has_id("execute") {
        add(Severity::Warning, "Scripts seems to use the 'Execute' command. This command triggers computer security checks and will likely cause stutters during play.".into(), Vec::new());
    }

    let float = |tag, default| find(&game_data, tag).and_then(|r| r.f32()).unwrap_or(default);
    let (glass_top, glass_bottom) = (float(b"GLAS", 210.0), float(b"GLAB", 210.0));
    // Fix: both heights back to the default of a new table
    let glass_fix = || -> Vec<Change> { [b"GLAS", b"GLAB"].into_iter().filter_map(|t| find(&game_data, t)).map(|r| set_value(GD, r, 210f32.to_le_bytes())).collect() };
    if glass_bottom > glass_top {
        add(Severity::Warning, "Glass height seems invalid: bottom is higher than top".into(), glass_fix());
    }
    let two_inches = 2.0 * (50.0 / 1.0625) as f32;
    if glass_bottom < two_inches || glass_top < two_inches {
        add(Severity::Warning, "Glass height seems invalid: glass is below 2\"".into(), glass_fix());
    }
    if let Some(r) = find(&game_data, b"BLSM").filter(|r| r.bool().unwrap_or(false)) {
        let fix = if options.ball_mapping { vec![set_value(GD, r, 0i32.to_le_bytes())] } else { Vec::new() };
        add(
            Severity::Warning,
            "Ball uses legacy 'spherical mapping', it will be rendered like a 2D object and therefore will look bad in VR, stereo or headtracking".into(),
            fix,
        );
    }

    // Parts, in file order
    let mut parts = Vec::new();
    for i in 0.. {
        let path = format!("/GameStg/GameItem{i}");
        let Some(stream) = file.stream(&path) else { break };
        if let Some(p) = Part::parse(path, stream) {
            parts.push(p);
        }
    }
    let mats = materials(&game_data, version);
    let images: Vec<(String, bool)> = (0..)
        .map_while(|i| file.stream(&format!("/GameStg/Image{i}")))
        .filter_map(image_info)
        .collect();

    // Invalid frictions are fixed while loading (PinTable::SanitizePhysicsData) and reported by the audit;
    // the fix is to save that value (0)
    let mut friction_fix = |friction: f32, owner: String, stream: &str, at: Option<usize>| {
        if !(friction >= 0.0) {
            add(
                Severity::Warning,
                format!("{owner} had an invalid friction ({friction}), it was set to 0 (save the table to keep the fix)"),
                patch_at(stream, at, 0.0),
            );
        }
    };
    friction_fix(float(b"FRCT", 0.3), "Playfield".into(), GD, find(&game_data, b"FRCT").map(|r| r.offset));
    for p in &parts {
        if let Some(f) = p.friction {
            friction_fix(f, format!("Part '{}'", p.name), &p.stream, p.friction_at);
        }
    }
    for m in &mats {
        friction_fix(m.friction, format!("Material '{}'", m.name), GD, m.friction_at);
    }

    let (mut has_pulse_timer, mut has_pinmame_timer) = (false, false);
    for p in &parts {
        if p.kind == PRIMITIVE && p.static_rendering && identifiers.iter().any(|i| *i == p.name) {
            add(
                Severity::Warning,
                format!("Primitive '{}' seems to be referenced from the script while it is marked as static (most properties of a static object may not be modified at runtime).", p.name),
                Vec::new(),
            );
        }
        if p.kind == TEXTBOX && (p.is_dmd || p.text.to_lowercase().contains("dmd")) {
            add(Severity::Warning, format!("legacy Textbox '{}' is used for DMD rendering. It should be replaced by a flasher to get better rendering.", p.name), Vec::new());
        }
        if p.kind == TIMER {
            let name = p.name.to_lowercase();
            has_pulse_timer |= name == "pulsetimer";
            has_pinmame_timer |= name == "pinmametimer";
        }
        let timed = matches!(
            p.kind,
            BALL | PARTGROUP | TEXTBOX | DISPREEL | SURFACE | TIMER | LIGHT | RAMP | PLUNGER | SPINNER | TRIGGER | KICKER | RUBBER | FLASHER | LIGHTSEQ | HITTARGET | BUMPER | FLIPPER | GATE
        );
        // Own fixes: a timer that only moves or shows objects (ball shadows) runs once per frame, one
        // that only copies the FlexDMD picture 60 times per second
        let usage = if p.kind == TIMER && p.timer_enabled && !script.is_empty() { timer_use(script, &p.name) } else { None };
        let interval_fix = |interval: i32| -> Vec<Change> {
            p.interval_at.map(|offset| Change::Patch { stream: p.stream.clone(), offset, len: 4, bytes: interval.to_le_bytes().to_vec() }).into_iter().collect()
        };
        if timed && p.timer_enabled && p.timer_interval != -1 && p.timer_interval != -2 && p.timer_interval < 17 {
            let fix = match usage {
                Some(TimerUse::Visual) => interval_fix(-1),
                Some(TimerUse::DmdCopy) => interval_fix(DMD_COPY_INTERVAL),
                None => Vec::new(),
            };
            add(
                Severity::Warning,
                format!(
                    "Part '{}' uses a timer with a very short period of {}ms, below a 60FPS framerate. This will likely cause stutters and the table will not support 'frame pacing'.",
                    p.name, p.timer_interval
                ),
                fix,
            );
        } else if usage == Some(TimerUse::DmdCopy) && (p.timer_interval == -1 || p.timer_interval == -2) {
            add(
                Severity::Warning,
                format!(
                    "Timer '{}' copies the FlexDMD picture at every frame, while FlexDMD renders at most 60 pictures per second; at a higher frame rate this costs time for nothing (check of VPX Optimizer)",
                    p.name
                ),
                interval_fix(DMD_COPY_INTERVAL),
            );
        }
        if p.kind == PRIMITIVE && p.visible && p.disable_lighting_below != 1.0 && !p.static_rendering {
            let mat = if p.material.is_empty() { None } else { mats.iter().find(|m| m.name.eq_ignore_ascii_case(&p.material)) };
            let mat_opaque = mat.is_none_or(|m| !m.opacity_active || m.opacity == 1.0);
            let image = if p.image.is_empty() { None } else { images.iter().find(|(n, _)| n.eq_ignore_ascii_case(&p.image)) };
            if mat_opaque && image.is_none_or(|(_, opaque)| *opaque) {
                // Fix: disable the translucency, which VPX discards anyway (the rendering does not change)
                add(
                    Severity::Warning,
                    format!("Primitive '{}' uses translucency (lighting from below) while it is fully opaque. Translucency will be discarded.", p.name),
                    patch_at(&p.stream, p.dilb_at, 1.0),
                );
            }
        }
        if p.kind == LIGHT && p.intensity < 0.0 {
            add(Severity::Error, format!("Light '{}' has a negative intensity.", p.name), patch_at(&p.stream, p.intensity_at, 0.0));
        }
    }

    if has_id("videocapwidth") || has_id("videocapheight") || has_id("videocapupdate") {
        let lower = String::from_utf8_lossy(script).to_lowercase();
        let mut attributed = false;
        for p in parts.iter().filter(|p| p.kind == FLASHER) {
            let needle = format!("{}.videocap", p.name.to_lowercase());
            let used = lower.match_indices(&needle).any(|(pos, _)| {
                pos == 0 || !lower[..pos].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            });
            if used {
                add(
                    Severity::Error,
                    format!("Flasher '{}' uses the deprecated 'VideoCap' API (VideoCapWidth/VideoCapHeight/VideoCapUpdate). It is superseded by plugins and may be removed in a future version.", p.name),
                    Vec::new(),
                );
                attributed = true;
            }
        }
        if !attributed {
            add(
                Severity::Error,
                "script uses the deprecated Flasher 'VideoCap' API (VideoCapWidth/VideoCapHeight/VideoCapUpdate). It is superseded by plugins and may be removed in a future version.".into(),
                Vec::new(),
            );
        }
    }

    // A created timer needs a name no part or collection has (PinTable::IsNameUnique, case insensitive)
    let mut names: Vec<String> = parts.iter().map(|p| p.name.to_lowercase()).collect();
    for i in 0.. {
        let Some(c) = file.stream(&format!("/GameStg/Collection{i}")) else { break };
        names.extend(find(&records(c, 0), b"NAME").map(|r| r.wide_string().to_lowercase()));
    }
    let create_timer = |name: &str| if names.contains(&name.to_lowercase()) { Vec::new() } else { vec![Change::CreateTimer(name.to_string())] };
    if has_id("loadvpm") || has_id("loadvpmalt") {
        if !has_pinmame_timer {
            add(Severity::Warning, "VPM controller is used but table is missing a Timer object named 'PinMAMETimer'.".into(), create_timer("PinMAMETimer"));
        }
        if !has_id("vpminit") {
            add(Severity::Warning, "VPM controller is used but vpmInit is not called. pause/resume/exit will likely exhibit bugs and physic outputs won't be supported.".into(), Vec::new());
        }
    }
    // VPX looks up "vpmTimer" (mixed case) in the lower case identifiers, so this never triggers there either
    if !has_pulse_timer && has_id("vpmTimer") {
        add(
            Severity::Warning,
            "script uses 'vpmTimer' but table is missing a Timer object named 'PulseTimer'. vpmTimer will not work as expected.".into(),
            create_timer("PulseTimer"),
        );
    }

    // Own check: a part or collection with the name of a VBScript function hides this function in all
    // scripts, also in core.vbs (a wall 'InstR' hides InStr: "Type mismatch" at the first coin).
    // Fix: rename the part, when the script surely does not use it
    for (i, name) in names.iter().enumerate().filter(|(_, n)| VBSCRIPT_FUNCTIONS.contains(&n.as_str())) {
        let part = parts.get(i);
        let fix = match part {
            Some(p) if !script.is_empty() && !options.sidecar_script && !uses_object(script, name) => {
                let lower = String::from_utf8_lossy(script).to_lowercase();
                let free = |n: &String| !names.contains(&n.to_lowercase()) && !lower.contains(&n.to_lowercase());
                let new = std::iter::once(format!("{}Obj", p.name)).chain((2..).map(|k| format!("{}Obj{k}", p.name))).find(free);
                new.map(|new| rename_part(file, &p.stream, &p.name, &new)).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        let (what, shown) = part.map_or(("Collection", name.as_str()), |p| ("Part", p.name.as_str()));
        add(
            Severity::Error,
            format!("{what} '{shown}' has the name of a VBScript function and hides it: a script that calls this function (also core.vbs) stops with an error like 'Type mismatch' (check of VPX Optimizer)"),
            fix,
        );
    }

    // After the images: backdrop images that are not in the table (fix: no backdrop image)
    let mut tail = Vec::new();
    for (tag, view) in [(b"BIMG", "Desktop"), (b"BIMF", "Cabinet"), (b"BIMS", "Full Single Screen")] {
        let Some(r) = find(&game_data, tag) else { continue };
        let bg = r.string();
        if !bg.is_empty() && !bg.eq_ignore_ascii_case("<None>") && !images.iter().any(|(n, _)| n.eq_ignore_ascii_case(&bg)) {
            tail.push(Item::new(Severity::Warning, format!("{view} backdrop image '{bg}' is not present in the table (renders black)")).with_fix(vec![clear_string(GD, r)]));
        }
    }
    (items, tail)
}

/// The stream of a new timer part, as VPX saves the timer its audit fix creates
/// (at the origin, enabled, default interval of 100ms, visible in the editor, not locked)
pub fn timer_stream(name: &str) -> Vec<u8> {
    let mut s = TIMER.to_le_bytes().to_vec();
    let mut rec = |tag: &[u8; 4], data: &[u8]| {
        s.extend_from_slice(&((data.len() + 4) as i32).to_le_bytes());
        s.extend_from_slice(tag);
        s.extend_from_slice(data);
    };
    rec(b"VCEN", &[0u8; 8]);
    rec(b"TMON", &1i32.to_le_bytes());
    rec(b"TMIN", &100i32.to_le_bytes());
    let wide: Vec<u8> = name.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let mut name_data = (wide.len() as i32).to_le_bytes().to_vec();
    name_data.extend_from_slice(&wide);
    rec(b"NAME", &name_data);
    rec(b"BGLS", &0i32.to_le_bytes());
    rec(b"LOCK", &0i32.to_le_bytes());
    rec(b"LVIS", &1i32.to_le_bytes());
    rec(b"ENDB", &[]);
    s
}

/// Offset and value of the part count (SEDT) in a GameData stream
pub fn part_count(game_data: &[u8]) -> Option<(usize, i32)> {
    find(&records(game_data, 0), b"SEDT").and_then(|r| Some((r.offset, r.i32()?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn created_timer_parses_back() {
        let s = timer_stream("PinMAMETimer");
        let p = Part::parse("/GameStg/GameItem0".into(), &s).unwrap();
        assert_eq!((p.kind, p.name.as_str(), p.timer_enabled, p.timer_interval), (TIMER, "PinMAMETimer", true, 100));
        let recs = records(&s, 4);
        assert_eq!(recs.len(), 7);
        assert_eq!(recs.last().map(|r| r.pos + r.len), Some(s.len() - 8)); // followed by ENDB only
    }

    #[test]
    fn cleared_string_is_empty() {
        let mut gd = Vec::new();
        for (tag, v) in [(b"BIMG", &b"Back"[..]), (b"BIMF", &b""[..])] {
            gd.extend_from_slice(&(8 + v.len() as i32).to_le_bytes());
            gd.extend_from_slice(tag);
            gd.extend_from_slice(&(v.len() as i32).to_le_bytes());
            gd.extend_from_slice(v);
        }
        gd.extend_from_slice(&4i32.to_le_bytes());
        gd.extend_from_slice(b"ENDB");
        let recs = records(&gd, 0);
        let Change::Patch { offset, len, bytes, .. } = clear_string("x", &recs[0]) else { panic!() };
        gd.splice(offset..offset + len, bytes);
        let recs = records(&gd, 0);
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].string(), "");
    }
}

#[cfg(test)]
mod script_tests {
    use super::*;

    #[test]
    fn object_hides_function() {
        assert!(!uses_object(b"If InStr(a, \"b\") > 0 Then x = INSTR (c, d) ' InStr\r\nInstrRev = myInstr\r\n", "instr"));
        assert!(uses_object(b"InstR.Visible = 0\r\n", "instr"));
        assert!(uses_object(b"Sub InstR_Hit()\r\n", "instr"));
        assert!(uses_object(b"Eval(\"InstR\").Visible = 0\r\n", "instr"));
        let mut sorted = VBSCRIPT_FUNCTIONS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), VBSCRIPT_FUNCTIONS.len());
    }

    #[test]
    fn renamed_part() {
        let text = |tag: &[u8; 4], s: &str| -> Vec<u8> {
            let wide: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            [&(wide.len() as i32 + 8).to_le_bytes()[..], tag, &(wide.len() as i32).to_le_bytes(), &wide].concat()
        };
        let end = [&4i32.to_le_bytes()[..], b"ENDB"].concat();
        let light = [&LIGHT.to_le_bytes()[..], &text(b"SURF", "instr"), &text(b"NAME", "L1"), &end].concat();
        let collection = [&text(b"NAME", "Cards")[..], &text(b"ITEM", "L1"), &text(b"ITEM", "InstR"), &end].concat();
        let streams = [("/GameStg/GameItem0", timer_stream("InstR")), ("/GameStg/GameItem1", light), ("/GameStg/Collection0", collection)];
        let file = VpxFile {
            version: cfb::Version::V4,
            storages: Vec::new(),
            root_clsid: [0; 16],
            streams: streams.iter().map(|(p, d)| (p.into(), d.clone())).collect(),
        };
        let changes = rename_part(&file, "/GameStg/GameItem0", "InstR", "InstRObj");
        assert_eq!(changes.len(), 3);
        for (c, (path, data)) in changes.iter().zip(&streams) {
            let Change::Patch { stream, offset, len, bytes } = c else { panic!() };
            assert_eq!(stream, path);
            let mut new = data.clone();
            new.splice(*offset..offset + len, bytes.iter().copied());
            let start = if path.contains("Item") { 4 } else { 0 };
            let (old_records, new_records) = (records(data, start), records(&new, start));
            assert_eq!(old_records.len(), new_records.len());
            assert_eq!(new_records.iter().filter(|r| r.wide_string() == "InstRObj").count(), 1);
        }
    }

    #[test]
    fn flexdmd_bitmap_cache() {
        let script = "If UseFlexDMD Then DMDScene.GetImage(\"Back\").Bitmap = FlexDMD.NewImage(\"\", \"VPX.\" & dLine(2) & \"&dmd=2\").Bitmap\r\n\
            ' FlexDMD.NewImage(\"\", x).Bitmap\r\n\
            s = \"FlexDMD.NewImage(\"\"\"\", x).Bitmap\"\r\n\
            DMDScene.AddActor FlexDMD.NewImage(\"Back\", \"VPX.d_border\")\r\n\
            y.Bitmap = flexdmd.NewImage(\"\", Mid(a, 1, 2)) .bitmap\r\n";
        let (new, places) = flexdmd_cache(script.as_bytes()).unwrap();
        let new = String::from_utf8(new).unwrap();
        assert_eq!(places, 2);
        let lines: Vec<&str> = new.split("\r\n").collect();
        assert_eq!(lines[0], "If UseFlexDMD Then DMDScene.GetImage(\"Back\").Bitmap = VPXOptFlexBitmap(\"VPX.\" & dLine(2) & \"&dmd=2\")");
        assert_eq!(lines[1..4], script.split("\r\n").collect::<Vec<_>>()[1..4]);
        assert_eq!(lines[4], "y.Bitmap = VPXOptFlexBitmap(Mid(a, 1, 2))");
        assert!(new.contains("VPXOptFlexImages.Add id, FlexDMD.NewImage(\"\", id)"));
        // Already done: nothing more to do
        assert!(flexdmd_cache(new.as_bytes()).is_none());
    }

    #[test]
    fn flexdmd_skip_unchanged_bitmaps() {
        let script = "Sub DMDDisplayChar(achar, adigit)\r\n\
            \x20   If UseFlexDMD Then DMDScene.GetImage(\"Dig\" & adigit).Bitmap = FlexDMD.NewImage(\"\", \"VPX.\" & Chars(achar) & \"&dmd=2&add\").Bitmap ' x\r\n\
            End Sub\r\n";
        let (cached, _) = flexdmd_cache(script.as_bytes()).unwrap();
        let (new, places) = flexdmd_skip_unchanged(&cached).unwrap();
        let new = String::from_utf8(new).unwrap();
        assert_eq!(places, 1);
        assert_eq!(new.split("\r\n").nth(1).unwrap(), "    If UseFlexDMD Then VPXOptFlexSet DMDScene, \"Dig\" & adigit, \"VPX.\" & Chars(achar) & \"&dmd=2&add\" ' x");
        assert!(new.contains("    scene.GetImage(name).Bitmap = VPXOptFlexBitmap(id)\r\n"));
        // Another bitmap assignment: left alone
        let other = format!("{script}img.Bitmap = something\r\n");
        let (cached, _) = flexdmd_cache(other.as_bytes()).unwrap();
        assert!(flexdmd_skip_unchanged(&cached).is_none());
    }

    #[test]
    fn execute_global_once() {
        let script = "Sub FlashForMs(MyLight)\n\
            \x20       ExecuteGlobal \"Sub \" & MyLight.Name & \"_Timer:\" & \"Dim tmp:Me.Visible = 0:End Sub\"\n\
            ExecuteGlobal \"Sub \" & n & \"_Hit:\" & x & \"End Sub\"\n\
            End Sub\n";
        let (new, places) = execute_once(script.as_bytes()).unwrap();
        let new = String::from_utf8(new).unwrap();
        assert_eq!(places, 1);
        assert_eq!(new.lines().nth(1).unwrap(), "        If VPXOptFirstDefinition(MyLight.Name) Then ExecuteGlobal \"Sub \" & MyLight.Name & \"_Timer:\" & \"Dim tmp:Me.Visible = 0:End Sub\"");
        assert_eq!(new.lines().nth(2).unwrap(), "ExecuteGlobal \"Sub \" & n & \"_Hit:\" & x & \"End Sub\"");
        assert!(execute_once(new.as_bytes()).is_none());
    }

    #[test]
    fn registry_read_without_error() {
        let key = r#""HKCU\Software\Freeware\Visual PinMame\globals\nvram_directory""#;
        let script = [
            "Function GetNVramPath()".to_string(),
            "    Dim WshShell".to_string(),
            r#"    Set WshShell = CreateObject("WScript.Shell")"#.to_string(),
            format!("    GetNVramPath = WshShell.RegRead({key}) ' x.RegRead("),
            "End function".to_string(),
            "Sub Safe".to_string(),
            "    On Error Resume Next".to_string(),
            r#"    p = sh.RegRead("HKCU\a")"#.to_string(),
            "End Sub".to_string(),
            r#"Sub Other : s = "a.RegRead(" : v = sh.RegRead (k) : End Sub"#.to_string(),
            String::new(),
        ]
        .join("\r\n");
        let (new, places) = safe_reg_read(script.as_bytes()).unwrap();
        let new = String::from_utf8(new).unwrap();
        assert_eq!(places, 2);
        let lines: Vec<&str> = new.split("\r\n").collect();
        assert_eq!(lines[3], format!("    GetNVramPath = VPXOptRegRead(WshShell, {key}) ' x.RegRead("));
        assert_eq!(lines[7], r#"    p = sh.RegRead("HKCU\a")"#);
        assert_eq!(lines[9], r#"Sub Other : s = "a.RegRead(" : v = VPXOptRegRead(sh, k) : End Sub"#);
        assert!(new.contains("Function VPXOptRegRead(shell, key)\r\n"));
        assert!(safe_reg_read(new.as_bytes()).is_none());
    }

    #[test]
    fn nvoffset_is_commented_out() {
        let script = [
            "Sub Table1_Init",
            "    NVOffset (2)",
            "\tCall NVOffset(3) ' own",
            "    LoadVPM \"01560000\", \"S11.VBS\", 3.26 : NVOffset 1",
            "    NVOffset (1) : x = \"a:NVOffset\" : y = 2",
            "    If VPinMAMEDriverVer > 3.57 Then NVOffset (1)",
            "'NVOffset (3)",
            "    Controller.NVOffset = 1",
            "End Sub",
            "",
        ]
        .join("\r\n");
        let (new, places) = nvoffset_off(script.as_bytes()).unwrap();
        let new = String::from_utf8(new).unwrap();
        assert_eq!(places, 5);
        let lines: Vec<&str> = new.split("\r\n").collect();
        assert_eq!(lines[1], "    'NVOffset (2) ' NVOffset is not supported by VPX 10.9 (VPX Optimizer)");
        assert_eq!(lines[2], "\t'Call NVOffset(3) ' own ' NVOffset is not supported by VPX 10.9 (VPX Optimizer)");
        assert_eq!(lines[3], "    LoadVPM \"01560000\", \"S11.VBS\", 3.26 : 'NVOffset 1 ' NVOffset is not supported by VPX 10.9 (VPX Optimizer)");
        assert_eq!(lines[4], "     : x = \"a:NVOffset\" : y = 2 ' NVOffset is not supported by VPX 10.9 (VPX Optimizer)");
        assert_eq!(lines[5], "    'If VPinMAMEDriverVer > 3.57 Then NVOffset (1) ' NVOffset is not supported by VPX 10.9 (VPX Optimizer)");
        assert_eq!(lines[6..], script.split("\r\n").collect::<Vec<_>>()[6..]);
        assert!(nvoffset_off(new.as_bytes()).is_none());
        assert!(nvoffset_off(format!("{script}Sub NVOffset(n)\r\nEnd Sub\r\n").as_bytes()).is_none());
    }

    #[test]
    fn visual_timer() {
        let shadow = "Sub BallShadowUpdate_timer()\r\n     Dim BOT, b\r\n    BOT = GetBalls\r\n    If UBound(BOT)<(tnob-1) Then\r\n        For b = (UBound(BOT) + 1) to (tnob-1)\r\n            BallShadow(b).visible = 0\r\n        Next\r\n    End If\r\n    If UBound(BOT) = -1 Then Exit Sub\r\n    For b = 0 to UBound(BOT)\r\n\t\tBallShadow(b).X = BOT(b).X\r\n\t\tballShadow(b).Y = BOT(b).Y + 10 ' y\r\n        If BOT(b).Z > 20 and BOT(b).Z < 200 Then\r\n            BallShadow(b).visible = 1\r\n        Else\r\n            BallShadow(b).visible = 0\r\n        End If\r\n    Next\r\nEnd Sub\r\n";
        assert_eq!(timer_use(shadow.as_bytes(), "BallShadowUpdate"), Some(TimerUse::Visual));
        assert_eq!(timer_use(format!("{shadow}BallShadowUpdate.Interval = 5\r\n").as_bytes(), "BallShadowUpdate"), None);
        assert_eq!(timer_use(b"Sub GameTimer_Timer()\r\n  gBOT = GetBalls\r\n  RollingUpdate\r\nEnd Sub\r\nSub RollingUpdate\r\nEnd Sub\r\n", "GameTimer"), None);
        assert_eq!(timer_use(b"Sub Spin_Timer\r\n  Disc.RotZ = Disc.RotZ + 1\r\nEnd Sub\r\n", "Spin"), None);
        assert_eq!(timer_use(b"Sub Anim_Timer\r\n  frame = frame + 1\r\n  obj.x = frame\r\nEnd Sub\r\n", "Anim"), None);
        assert_eq!(timer_use(b"Sub Snd_Timer\r\n  If x Then PlaySound \"a\"\r\nEnd Sub\r\n", "Snd"), None);
        let dmd = "Sub FlexDMDTimer_Timer\r\n\tDim DMDp\r\n\tIf UseDMD Then\r\n\t\tDMDp = FlexDMD.DmdPixels\r\n\t\tIf Not IsEmpty(DMDp) Then\r\n\t\t\tDMDWidth = FlexDMD.Width\r\n\t\t\tDMDHeight = FlexDMD.Height\r\n\t\t\tDMDPixels = DMDp\r\n\t\tEnd If\r\n\tElseIf UseColoredDMD Then\r\n\t\tDMDp = FlexDMD.DmdColoredPixels\r\n\t\tIf Not IsEmpty(DMDp) Then\r\n\t\t\tDMDColoredPixels = DMDp\r\n\t\tEnd If\r\n\tEnd If\r\nEnd Sub\r\n";
        assert_eq!(timer_use(dmd.as_bytes(), "FlexDMDTimer"), Some(TimerUse::DmdCopy));
        assert_eq!(timer_use(dmd.replace("DMDPixels = DMDp", "DMDPixels = DMDp : Score = 1").as_bytes(), "FlexDMDTimer"), None);
    }

    #[test]
    fn appended_before_nul() {
        // VBScript stops reading at a NUL byte: the helper must come before it
        let script = "Sub FlashForMs(MyLight)\r\n    ExecuteGlobal \"Sub \" & MyLight.Name & \"_Timer:End Sub\"\r\nEnd Sub\r\n \0";
        let (new, _) = execute_once(script.as_bytes()).unwrap();
        let flex = "x = FlexDMD.NewImage(\"\", id).Bitmap\r\n \0";
        let (cached, _) = flexdmd_cache(flex.as_bytes()).unwrap();
        assert_eq!(cached.iter().position(|&c| c == 0), Some(cached.len() - 1));
        let nul = new.iter().position(|&c| c == 0).unwrap();
        assert_eq!(nul, new.len() - 1);
        assert!(find_bytes(&new[..nul], b"Function VPXOptFirstDefinition(name)").is_some());
        let (changes, appended) = script_changes(script.as_bytes(), &new);
        assert_eq!(changes.len(), 1);
        assert!(appended.iter().any(|l| l.starts_with("Function VPXOptFirstDefinition")));
    }

    #[test]
    fn flexdmd_images() {
        let f = FlexDmdImages::from_script(b"x = FlexDMD.NewImage(\"Back\", \"VPX.d_Border\")\ny = \"VPX.d_empty&dmd=2\"\nz = \"VPX.dig_\" & n\n' restart VPX.");
        assert!(f.contains("D_BORDER") && f.contains("d_empty") && f.contains("dig_7"));
        assert!(!f.contains("d_border2") && !f.contains("playfield"));
        let dynamic = FlexDmdImages::from_script(b"x = NewImage(\"\", \"VPX.\" & c(n) & \"&dmd=2\")
c(1) = \"d_A\" ' \"comment\"
m = \"mov\" & n");
        assert!(dynamic.contains("d_a") && dynamic.contains("mov3"));
        assert!(!dynamic.contains("playfield") && !dynamic.contains("comment"));
        assert!(FlexDmdImages::from_script(b"' restart VPX.").is_empty());
        // "VPX." kept in a variable (Trident)
        let variable = FlexDmdImages::from_script(b"FlexPath = \"VPX.\"\r\n.AddActor FlexDMD.NewImage(\"Back\",FlexPath & \"background\")\r\nx = FlexPath & \"1&region=0,\" & n & \",18,32\"\r\nFlexDMDDict.Add 0, curdir & \"b\"\r\n");
        assert!(variable.contains("background") && variable.contains("1") && variable.contains("b"));
        assert!(!variable.contains("10") && !variable.contains("playfield"));
        assert!(variable.surely_contains("background") && variable.surely_contains("b") && variable.surely_contains("1"));
        let other = FlexDmdImages::from_script(b"FlexPath = \"VPX.\"
x = FlexPath & \"title\"
wall.Image = \"Metal Wall\"
");
        assert!(other.contains("metal wall") && !other.surely_contains("metal wall") && other.surely_contains("title"));
    }

    fn fixed(script: &str) -> String {
        let (_, decls) = parse_script(script.as_bytes());
        let blocks: Vec<_> = decls[..decls.len() - 1].iter().filter_map(|d| declaration_lines(script.as_bytes(), d.pos)).collect();
        String::from_utf8(comment_out(script.as_bytes(), &blocks)).unwrap()
    }

    #[test]
    fn earlier_declaration_is_commented_out() {
        let s = "Dim a\r\nPrivate Sub Foo()\r\n  a = \"end sub\" ' end sub\r\nEnd Sub\r\nSub Foo\r\nEnd Sub\r\n";
        let f = fixed(s);
        assert_eq!(f.lines().count(), s.lines().count());
        assert!(f.contains("\n'DUPLICATE, superseded by the later declaration (VPX Optimizer): Private Sub Foo()\r\n'  a = \"end sub\" ' end sub\r\n'End Sub\r\nSub Foo\r\n"));
        let (_, decls) = parse_script(f.as_bytes());
        assert_eq!(decls.len(), 1);
    }

    #[test]
    fn shared_lines_are_left_alone() {
        assert_eq!(declaration_lines(b"Dim a : Sub Foo\nEnd Sub\n", 14), None);
        assert_eq!(declaration_lines(b"Sub Foo : x = 1 : End Sub : y = 2\n", 4), None);
        assert_eq!(declaration_lines(b"Sub Foo : x = 1 : End Sub\n", 4), Some((0, 25)));
    }
}
