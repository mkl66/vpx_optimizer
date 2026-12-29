//! The functions of the PowerShell scripts VPX-Ersparnis.ps1 (analyse a folder, keep `analyze.csv`) and
//! VPX-Optimieren.ps1 (optimize the tables whose saving is above a threshold), run on a worker thread.
//! The CSV has the format of the script (';' separated, UTF-8 with BOM), so both can read each other's files.

use chrono::{DateTime, Local, NaiveDateTime, Timelike};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

pub const CSV_NAME: &str = "analyze.csv";
const TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S";
const MB: f64 = 1024.0 * 1024.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    English,
    German,
    French,
}

pub fn tr(lang: Lang, en: &'static str, de: &'static str, fr: &'static str) -> &'static str {
    match lang {
        Lang::English => en,
        Lang::German => de,
        Lang::French => fr,
    }
}

/// One analysed table (a line of analyze.csv)
#[derive(Clone)]
pub struct Row {
    pub name: String,
    pub stamp: NaiveDateTime,
    pub old: Option<f64>,
    pub new: Option<f64>,
    pub saved: Option<f64>,
    pub status: String,
    pub analysed: String,
    /// Set by 'NVOffset remove': cleaned, or why not
    pub nvoffset: String,
    /// Set by 'VBS embed': embedded, or why not
    pub vbs: String,
    /// Program version and options of the analysis: with others the table is analysed again
    pub options: String,
    /// Size of the unused and duplicate assets; None when they were not looked for
    pub assets: Option<f64>,
    /// Saved in the backglass; None without backglass or option
    pub backglass: Option<f64>,
    /// Size of the backglass before; part of 'old'. None without backglass or option
    pub backglass_old: Option<f64>,
    /// Set by an optimization run: time stamp of the table it wrote (see is_optimized)
    pub optimized: Option<NaiveDateTime>,
    /// The optimization would change the script; None when this was not looked at
    pub script: Option<bool>,
    pub path: PathBuf,
}

/// One table of an optimization run
#[derive(Clone)]
pub struct OptRow {
    pub name: String,
    pub expected: f64,
    pub before: Option<f64>,
    pub after: Option<f64>,
    pub status: String,
    pub ok: bool,
}

pub enum Msg {
    /// A line of the output (single tables tab)
    Line(String),
    /// What the optimizer writes to stderr
    Progress(String),
    /// Which table is being processed
    Status(String),
    Table(usize, usize),
    Rows(Vec<Row>),
    OptRows(Vec<OptRow>),
    Finished,
}

/// The sums above the list
pub struct Sums {
    /// Analysed tables, and their size and saving without the backglasses
    pub tables: usize,
    pub table_size: f64,
    pub table_saved: f64,
    /// The backglasses the optimization makes smaller, and their size and saving.
    /// None when no backglass was analysed
    pub backglass: Option<(usize, f64, f64)>,
}

pub fn sums(rows: &[Row]) -> Sums {
    let mut s = Sums { tables: 0, table_size: 0.0, table_saved: 0.0, backglass: None };
    // Rows of an older version hold the saving of a backglass but not its size: they cannot be split
    // into table and backglass, and count again once they are analysed
    for r in rows.iter().filter(|r| r.saved.is_some() && (r.backglass.is_none() || r.backglass_old.is_some())) {
        let saved = r.backglass.unwrap_or(0.0);
        s.tables += 1;
        s.table_size += r.old.unwrap_or(0.0) - r.backglass_old.unwrap_or(0.0);
        s.table_saved += r.saved.unwrap_or(0.0) - saved;
        if let Some(size) = r.backglass_old {
            let b = s.backglass.get_or_insert((0, 0.0, 0.0));
            if saved > 0.0 {
                *b = (b.0 + 1, b.1 + size, b.2 + saved);
            }
        }
    }
    s
}

// ---------------------------------------------------------------------------------------------
// CSV

fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (mut rows, mut row, mut field, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (';', false) => row.push(std::mem::take(&mut field)),
            ('\r', false) => {}
            ('\n', false) => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn mb_field(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() { None } else { s.replace(',', ".").parse::<f64>().ok().map(|v| v * MB) }
}

pub fn read_csv(path: &Path) -> Vec<Row> {
    let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
    let rows = parse_csv(&String::from_utf8_lossy(&bytes));
    let Some(header) = rows.first() else { return Vec::new() };
    let col = |name: &str| header.iter().position(|h| h == name);
    let (Some(name), Some(stamp), Some(old), Some(new), Some(saved), Some(status), Some(file)) =
        (col("Tisch"), col("Zeitstempel"), col("Größe alt (MB)"), col("Größe neu (MB)"), col("Eingespart (MB)"), col("Status"), col("Pfad"))
    else {
        return Vec::new();
    };
    let analysed = col("Analysiert am");
    let nvoffset = col("NVOffset");
    let vbs = col("VBS");
    let options = col("Optionen");
    let assets = col("Assets (MB)");
    let backglass = col("Backglass (MB)");
    let backglass_old = col("Backglass alt (MB)");
    let optimized = col("Optimiert");
    let script = col("Script");
    rows[1..]
        .iter()
        .filter(|r| r.len() > file && !r[file].is_empty())
        .filter_map(|r| {
            Some(Row {
                name: r[name].clone(),
                stamp: NaiveDateTime::parse_from_str(&r[stamp], TIME_FORMAT).ok()?,
                old: mb_field(&r[old]),
                new: mb_field(&r[new]),
                saved: mb_field(&r[saved]),
                status: r[status].clone(),
                analysed: analysed.and_then(|a| r.get(a)).cloned().unwrap_or_default(),
                nvoffset: nvoffset.and_then(|a| r.get(a)).cloned().unwrap_or_default(),
                vbs: vbs.and_then(|a| r.get(a)).cloned().unwrap_or_default(),
                options: options.and_then(|a| r.get(a)).cloned().unwrap_or_default(),
                assets: assets.and_then(|a| r.get(a)).and_then(|v| mb_field(v)),
                backglass: backglass.and_then(|a| r.get(a)).and_then(|v| mb_field(v)),
                backglass_old: backglass_old.and_then(|a| r.get(a)).and_then(|v| mb_field(v)),
                optimized: optimized.and_then(|a| r.get(a)).and_then(|v| NaiveDateTime::parse_from_str(v, TIME_FORMAT).ok()),
                script: script.and_then(|a| r.get(a)).and_then(|v| match v.as_str() {
                    "1" => Some(true),
                    "0" => Some(false),
                    _ => None,
                }),
                path: PathBuf::from(&r[file]),
            })
        })
        .collect()
}

/// The table below 'dir' that a path of analyze.csv means, also a path of another computer or
/// operating system: the longest end of it that is a file there
fn relocate(stored: &Path, dir: &Path) -> Option<PathBuf> {
    let stored = stored.to_string_lossy();
    let parts: Vec<&str> = stored.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    // Not from the first part: that is the drive or the top folder
    (1..parts.len()).map(|i| parts[i..].iter().fold(dir.to_path_buf(), |path, part| path.join(part))).find(|path| path.is_file())
}

/// The rows of analyze.csv by table. With 'any_path' the stored folders do not matter: every row
/// is matched to the table below 'dir', and takes its path there
pub fn load_rows(dir: &Path, any_path: bool) -> HashMap<PathBuf, Row> {
    let mut rows = read_csv(&dir.join(CSV_NAME));
    // Of two rows of the same table (from two computers) the one with the later time stamp wins,
    // with equal stamps the later analysis
    rows.sort_by(|a, b| (a.stamp, &a.analysed).cmp(&(b.stamp, &b.analysed)));
    rows.into_iter()
        .map(|mut r| {
            if any_path && let Some(path) = relocate(&r.path, dir) {
                r.path = path;
            }
            (r.path.clone(), r)
        })
        .collect()
}

/// load_rows at the start of a run: rows that are twice in analyze.csv are removed from the file too
fn load_and_clean(dir: &Path, any_path: bool, comma: bool) -> HashMap<PathBuf, Row> {
    let csv = dir.join(CSV_NAME);
    let rows = load_rows(dir, any_path);
    if rows.len() < read_csv(&csv).len() {
        // If this fails, the next write of the run reports it
        let _ = write_csv(&csv, &rows.values().cloned().collect::<Vec<_>>(), comma);
    }
    rows
}

pub fn write_csv(path: &Path, rows: &[Row], comma: bool) -> std::io::Result<()> {
    let num = |v: f64| {
        let s = format!("{:.1}", v / MB);
        if comma { s.replace('.', ",") } else { s }
    };
    let fine = |v: f64| {
        let s = format!("{:.3}", v / MB);
        if comma { s.replace('.', ",") } else { s }
    };
    let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut sorted: Vec<&Row> = rows.iter().collect();
    sorted.sort_by_key(|r| r.name.to_lowercase());
    let mut out = String::from("\u{feff}");
    out.push_str(&["Tisch", "Zeitstempel", "Größe alt (MB)", "Größe neu (MB)", "Eingespart (MB)", "Prozent", "Status", "Analysiert am", "NVOffset", "Pfad", "Optionen", "Assets (MB)", "Backglass (MB)", "VBS", "Backglass alt (MB)", "Optimiert", "Script"].map(q).join(";"));
    out.push_str("\r\n");
    for r in sorted {
        let opt = |v: Option<f64>| v.map(num).unwrap_or_default();
        let percent = match (r.saved, r.old) {
            (Some(s), Some(o)) if o > 0.0 => num(100.0 * s / o * MB),
            _ => String::new(),
        };
        let fields = [
            r.name.clone(),
            r.stamp.format(TIME_FORMAT).to_string(),
            opt(r.old),
            opt(r.new),
            opt(r.saved),
            percent,
            r.status.clone(),
            r.analysed.clone(),
            r.nvoffset.clone(),
            r.path.display().to_string(),
            r.options.clone(),
            opt(r.assets),
            r.backglass.map(fine).unwrap_or_default(),
            r.vbs.clone(),
            r.backglass_old.map(fine).unwrap_or_default(),
            r.optimized.map(|s| s.format(TIME_FORMAT).to_string()).unwrap_or_default(),
            r.script.map(|b| if b { "1" } else { "0" }.to_string()).unwrap_or_default(),
        ];
        out.push_str(&fields.iter().map(|f| q(f)).collect::<Vec<_>>().join(";"));
        out.push_str("\r\n");
    }
    let tmp = path.with_extension("csv.tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(&tmp, path)
}

// ---------------------------------------------------------------------------------------------
// Tables and running the optimizer

fn file_stamp(path: &Path) -> Option<NaiveDateTime> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    DateTime::<Local>::from(modified).naive_local().with_nanosecond(0)
}

fn collect_tables(dir: &Path, recurse: bool, include_optimized: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if recurse {
                collect_tables(&p, true, include_optimized, out);
            }
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("vpx")) {
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            if include_optimized || !(stem.ends_with("(old)") || stem.ends_with("(optimized)")) {
                out.push(p);
            }
        }
    }
}

fn run(exe: &Path, args: &[String], table: &Path, stop: &AtomicBool, tx: &Sender<Msg>) -> (bool, String, bool) {
    let mut cmd = Command::new(exe);
    cmd.args(args).arg(table).stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (false, format!("{}: {e}", exe.display()), false),
    };
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out_thread = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = stdout.read_to_end(&mut v);
        String::from_utf8_lossy(&v).into_owned()
    });
    let tx2 = tx.clone();
    let err_thread = std::thread::spawn(move || {
        let (mut buf, mut line) = ([0u8; 2048], Vec::new());
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                if b == b'\r' || b == b'\n' {
                    let t = String::from_utf8_lossy(&line).trim().to_string();
                    if !t.is_empty() {
                        let _ = tx2.send(Msg::Progress(t));
                    }
                    line.clear();
                } else {
                    line.push(b);
                }
            }
        }
    });
    let mut cancelled = false;
    let success = loop {
        if stop.load(Ordering::Relaxed) && !cancelled {
            cancelled = true;
            let _ = child.kill();
        }
        match child.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(_) => break false,
        }
    };
    let out = out_thread.join().unwrap_or_default();
    let _ = err_thread.join();
    (success, out, cancelled)
}

fn last_line(text: &str) -> String {
    text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string()
}

/// Raise this when the analysis of an unchanged table gives other results: every table is then
/// analysed again. (Not the program version, so that a new release alone does not cost a full run)
const ANALYSIS_REVISION: &str = "1.7.3 r3";

/// What the results of an analysis depend on besides the table
fn options_key(extra: &[String]) -> String {
    format!("{ANALYSIS_REVISION} {}", extra.join(" ")).trim().to_string()
}

fn bytes_of(number: &str, unit: &str) -> Option<f64> {
    let v: f64 = number.parse().ok()?;
    Some(v * match unit { "GB" => 1024.0 * MB, "MB" => MB, "KB" => 1024.0, _ => 1.0 })
}

/// The size in the heading "Unused and duplicate assets: 12 (3.4 MB)", in bytes
fn parse_assets(out: &str) -> Option<f64> {
    let line = out.lines().find(|l| l.starts_with("Unused and duplicate assets:"))?;
    let (number, unit) = line.rsplit_once('(')?.1.trim_end().strip_suffix(')')?.split_once(' ')?;
    bytes_of(number, unit)
}

/// The sizes of the 'VPX file' (or 'directb2s') line of the optimizer's English output, in bytes
fn parse_sizes(out: &str, title: &str) -> Option<(f64, f64)> {
    let line = out.lines().find(|l| l.trim_start().starts_with(title))?;
    let t: Vec<&str> = line.trim_start().trim_start_matches(title).split_whitespace().collect();
    (t.len() >= 5 && t[2] == "->").then(|| Some((bytes_of(t[0], t[1])?, bytes_of(t[3], t[4])?)))?
}

fn sort_rows(rows: &mut [Row]) {
    rows.sort_by(|a, b| b.saved.unwrap_or(-1.0).total_cmp(&a.saved.unwrap_or(-1.0)));
}

/// An optimization run is done with this table: the file under its name is the optimized one
/// (backup, or '(optimized).vpx' renamed onto it, which keeps the time stamp), or the original
/// with its '(optimized).vpx' still beside it. A new version of the table counts again
fn is_optimized(r: &Row) -> bool {
    let Some(written) = r.optimized else { return false };
    file_stamp(&r.path).is_some_and(|s| s == written || (s == r.stamp && sibling(&r.path, " (optimized).vpx").exists()))
}

/// The rows of the list: without the tables that are optimized already, the largest saving first
pub fn visible(mut rows: Vec<Row>) -> Vec<Row> {
    rows.retain(|r| !is_optimized(r));
    sort_rows(&mut rows);
    rows
}

// ---------------------------------------------------------------------------------------------
// Analysis (VPX-Ersparnis.ps1)

enum Analysed {
    Row(Box<Row>),
    /// The file disappeared meanwhile
    Gone,
    Cancelled,
}

/// Runs the analysis of one table; 'before' is its row in analyze.csv
fn analyse_table(exe: &Path, args: &[String], key: &str, table: &Path, before: Option<&Row>, stop: &AtomicBool, tx: &Sender<Msg>) -> Analysed {
    let name = table.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (ok, out, cancelled) = run(exe, args, table, stop, tx);
    if cancelled {
        return Analysed::Cancelled;
    }
    // With '--directb2s' the sizes are those of table and backglass together
    let backglass = parse_sizes(&out, "directb2s");
    let old = std::fs::metadata(table).map(|m| m.len() as f64).unwrap_or(0.0) + backglass.map_or(0.0, |b| b.0);
    let (new, saved, status) = match parse_sizes(&out, "VPX file").filter(|_| ok) {
        Some((o, n)) => {
            let saved = (o - n).max(0.0) + backglass.map_or(0.0, |(o, n)| (o - n).max(0.0));
            (Some(old - saved), Some(saved), "OK".to_string())
        }
        None => (None, None, format!("Fehler: {}", last_line(&out))),
    };
    let Some(stamp) = file_stamp(table) else { return Analysed::Gone };
    // Keep the mark, unless a new version of the table calls NVOffset again
    let nvoffset = before.filter(|_| !out.contains("Script calls 'NVOffset'")).map(|r| r.nvoffset.clone()).unwrap_or_default();
    // Keep the mark, unless there is a new '.vbs' file next to the table
    let vbs = before.filter(|_| !table.with_extension("vbs").exists()).map(|r| r.vbs.clone()).unwrap_or_default();
    // Without the table fixes the output does not tell about the script
    let script = (ok && !args.iter().any(|a| a == "--no-table-fixes")).then(|| out.lines().any(|l| l.starts_with("Script optimizations (")));
    Analysed::Row(Box::new(Row {
        name,
        stamp,
        old: Some(old),
        new,
        saved,
        status,
        analysed: Local::now().format(TIME_FORMAT).to_string(),
        nvoffset,
        vbs,
        options: key.to_string(),
        assets: parse_assets(&out).filter(|_| ok),
        backglass: backglass.filter(|_| ok).map(|(o, n)| (o - n).max(0.0)),
        backglass_old: backglass.filter(|_| ok).map(|b| b.0),
        optimized: None,
        script,
        path: table.to_path_buf(),
    }))
}

pub struct AnalyseJob {
    /// Ignore the folders stored in analyze.csv (see load_rows)
    pub any_path: bool,
    pub exe: PathBuf,
    pub dir: PathBuf,
    pub recurse: bool,
    pub include_optimized: bool,
    pub extra: Vec<String>,
    pub comma: bool,
    pub lang: Lang,
}

pub fn analyse(job: AnalyseJob, stop: Arc<AtomicBool>, tx: Sender<Msg>) {
    let csv = job.dir.join(CSV_NAME);
    let mut db = load_and_clean(&job.dir, job.any_path, job.comma);
    let snapshot = |db: &HashMap<PathBuf, Row>| visible(db.values().cloned().collect());
    let mut tables = Vec::new();
    collect_tables(&job.dir, job.recurse, job.include_optimized, &mut tables);
    tables.sort();
    if tables.is_empty() {
        let _ = tx.send(Msg::Status(tr(job.lang, "No VPX tables found in this folder.", "Keine VPX-Tische in diesem Verzeichnis gefunden.", "Aucune table VPX dans ce dossier.").into()));
        let _ = tx.send(Msg::Finished);
        return;
    }
    let key = options_key(&job.extra);
    let optimized = tables.iter().filter(|t| db.get(*t).is_some_and(is_optimized)).count();
    let todo: Vec<&PathBuf> = tables.iter().filter(|t| db.get(*t).is_none_or(|e| !is_optimized(e) && (e.options != key || file_stamp(t).is_some_and(|s| s != e.stamp)))).collect();
    let new = todo.iter().filter(|t| !db.contains_key(**t)).count();
    let _ = tx.send(Msg::Rows(snapshot(&db)));
    let found = format!(
        "{} {}: {new} {}, {} {}, {} {}, {optimized} {}",
        tables.len(),
        tr(job.lang, "tables found", "Tische gefunden", "tables trouvées"),
        tr(job.lang, "new", "neu", "nouvelles"),
        todo.len() - new,
        tr(job.lang, "changed", "geändert", "modifiées"),
        tables.len() - todo.len() - optimized,
        tr(job.lang, "already analysed", "bereits analysiert", "déjà analysées"),
        tr(job.lang, "already optimized", "bereits optimiert", "déjà optimisées"),
    );
    let _ = tx.send(Msg::Status(found));
    let mut args = vec!["-a".to_string(), "--no-color".to_string()];
    args.extend(job.extra.iter().cloned());
    for (i, table) in todo.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let name = table.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let _ = tx.send(Msg::Table(i + 1, todo.len()));
        let _ = tx.send(Msg::Status(name.clone()));
        match analyse_table(&job.exe, &args, &key, table, db.get(*table), &stop, &tx) {
            Analysed::Cancelled => break,
            Analysed::Gone => continue,
            Analysed::Row(row) => db.insert((*table).clone(), *row),
        };
        let rows: Vec<Row> = db.values().cloned().collect();
        if let Err(e) = write_csv(&csv, &rows, job.comma) {
            let _ = tx.send(Msg::Status(format!("{}: {e}", csv.display())));
            break;
        }
        let _ = tx.send(Msg::Rows(snapshot(&db)));
    }
    let _ = tx.send(Msg::Finished);
}

// ---------------------------------------------------------------------------------------------
// Optimization (VPX-Optimieren.ps1)

pub struct OptimizeJob {
    /// Ignore the folders stored in analyze.csv (see load_rows)
    pub any_path: bool,
    pub exe: PathBuf,
    pub dir: PathBuf,
    pub recurse: bool,
    pub threshold_mb: f64,
    pub backup: bool,
    /// Also optimize the script of the tables that are not above the threshold
    pub scripts: bool,
    pub extra: Vec<String>,
    pub comma: bool,
    pub lang: Lang,
}

fn sibling(table: &Path, suffix: &str) -> PathBuf {
    let stem = table.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    table.with_file_name(format!("{stem}{suffix}"))
}

pub fn optimize(job: OptimizeJob, stop: Arc<AtomicBool>, tx: Sender<Msg>) {
    let l = job.lang;
    let finish = |text: &str| {
        let _ = tx.send(Msg::Status(text.to_string()));
        let _ = tx.send(Msg::Finished);
    };
    let csv = job.dir.join(CSV_NAME);
    let mut db = load_and_clean(&job.dir, job.any_path, job.comma);
    let mut tables = Vec::new();
    collect_tables(&job.dir, job.recurse, false, &mut tables);
    tables.sort();
    if tables.is_empty() {
        return finish(tr(l, "No VPX tables found in this folder.", "Keine VPX-Tische in diesem Verzeichnis gefunden.", "Aucune table VPX dans ce dossier."));
    }
    let key = options_key(&job.extra);
    // The script option needs to know what the analysis found in the script
    let scripts = job.scripts && !job.extra.iter().any(|a| a == "--no-table-fixes");

    // First bring analyze.csv up to date: only new and changed tables are analysed
    let todo: Vec<&PathBuf> = tables
        .iter()
        .filter(|t| db.get(*t).is_none_or(|e| !is_optimized(e) && (e.options != key || file_stamp(t).is_some_and(|s| s != e.stamp) || (scripts && e.status == "OK" && e.script.is_none()))))
        .collect();
    let mut args = vec!["-a".to_string(), "--no-color".to_string()];
    args.extend(job.extra.iter().cloned());
    for (i, table) in todo.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            return finish(tr(l, "cancelled", "abgebrochen", "annulé"));
        }
        let name = table.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let _ = tx.send(Msg::Table(i + 1, todo.len()));
        let _ = tx.send(Msg::Status(format!("{}: {name}", tr(l, "analysing", "analysiere", "analyse"))));
        match analyse_table(&job.exe, &args, &key, table, db.get(*table), &stop, &tx) {
            Analysed::Cancelled => return finish(tr(l, "cancelled", "abgebrochen", "annulé")),
            Analysed::Gone => continue,
            Analysed::Row(row) => db.insert((*table).clone(), *row),
        };
        let rows: Vec<Row> = db.values().cloned().collect();
        if let Err(e) = write_csv(&csv, &rows, job.comma) {
            return finish(&format!("{}: {e}", csv.display()));
        }
        let _ = tx.send(Msg::Rows(visible(rows)));
    }

    // (row, expected saving, script only)
    let mut candidates: Vec<(Row, f64, bool)> = Vec::new();
    let mut results: Vec<OptRow> = Vec::new();
    let mut below = 0;
    for r in tables.iter().filter_map(|t| db.get(t)).filter(|r| !is_optimized(r)) {
        let saved = r.saved.unwrap_or(0.0);
        let full = r.status == "OK" && r.saved.is_some() && saved > job.threshold_mb * MB;
        // Without backup the original stays: its '(optimized).vpx' shows that this is done
        let script_only = !full && scripts && r.status == "OK" && r.script == Some(true) && (job.backup || !sibling(&r.path, " (optimized).vpx").exists());
        if !full && !script_only {
            below += 1;
            continue;
        }
        let expected = if full { saved } else { 0.0 };
        let reason = if file_stamp(&r.path) != Some(r.stamp) {
            Some(tr(l, "file changed during the run", "Datei während des Laufs geändert", "fichier modifié pendant le traitement"))
        } else if sibling(&r.path, " (optimized).vpx").exists() {
            Some(tr(l, "'(optimized).vpx' already exists (delete it first)", "'(optimized).vpx' existiert bereits (zuerst löschen)", "'(optimized).vpx' existe déjà (la supprimer d'abord)"))
        } else if job.backup && sibling(&r.path, " (old).vpx").exists() {
            Some(tr(l, "'(old).vpx' already exists, backup not possible", "'(old).vpx' existiert bereits, Backup nicht möglich", "'(old).vpx' existe déjà, sauvegarde impossible"))
        } else {
            None
        };
        match reason {
            Some(why) => results.push(OptRow { name: r.name.clone(), expected, before: None, after: None, status: format!("{}: {why}", tr(l, "skipped", "übersprungen", "ignorée")), ok: false }),
            None => candidates.push((r.clone(), expected, script_only)),
        }
    }
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
    let waiting = tr(l, "waiting", "wartet", "en attente");
    let mut view: Vec<OptRow> = candidates
        .iter()
        .map(|(r, s, _)| OptRow { name: r.name.clone(), expected: *s, before: None, after: None, status: waiting.into(), ok: false })
        .collect();
    let skipped = results;
    let publish = |view: &Vec<OptRow>| {
        let mut all = view.clone();
        all.extend(skipped.iter().cloned());
        let _ = tx.send(Msg::OptRows(all));
    };
    publish(&view);
    let summary = format!("{below} {}", tr(l, "tables not above the threshold", "Tische nicht über der Schwelle", "tables pas au-dessus du seuil"));
    if candidates.is_empty() {
        return finish(&format!("{} ({summary})", tr(l, "No table saves more than the threshold.", "Kein Tisch spart mehr als die Schwelle.", "Aucune table n'économise plus que le seuil.")));
    }
    let mut args = vec!["--no-color".to_string()];
    args.extend(job.extra.iter().cloned());
    if job.backup {
        args.push("-b".into());
    }
    for (i, (r, _, script_only)) in candidates.iter().enumerate() {
        let script_only = *script_only;
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let _ = tx.send(Msg::Table(i + 1, candidates.len()));
        let _ = tx.send(Msg::Status(r.name.clone()));
        view[i].status = tr(l, "running ...", "läuft ...", "en cours ...").into();
        publish(&view);
        let out_path = sibling(&r.path, " (optimized).vpx");
        let created_by_us = !out_path.exists();
        let out_backglass = sibling(&r.path, " (optimized).directb2s");
        let backglass_by_us = !job.backup && !out_backglass.exists();
        // Table and backglass together, as in the analysis
        let with_backglass = !script_only && job.extra.iter().any(|a| a == "--directb2s");
        let size = |table: &Path, backglass: &Path| {
            let len = |p: &Path| std::fs::metadata(p).map(|m| m.len() as f64).unwrap_or(0.0);
            len(table) + if with_backglass { len(backglass) } else { 0.0 }
        };
        let in_backglass = r.path.with_extension("directb2s");
        let before = size(&r.path, &in_backglass);
        let mut script_args = vec!["--no-color".to_string(), "--script-only".to_string()];
        if job.backup {
            script_args.push("-b".into());
        }
        let (ok, out, cancelled) = run(&job.exe, if script_only { &script_args } else { &args }, &r.path, &stop, &tx);
        if cancelled {
            // Remove what the cancelled run left (the original is unchanged)
            let tmp = r.path.with_file_name(format!("{}.optimizing", r.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()));
            let _ = std::fs::remove_file(format!("{}.part", tmp.display()));
            let _ = std::fs::remove_file(tmp);
            let _ = std::fs::remove_file(format!("{}.part", out_path.display()));
            if !job.backup && created_by_us {
                let _ = std::fs::remove_file(&out_path);
            }
            if backglass_by_us {
                let _ = std::fs::remove_file(&out_backglass);
            }
            view[i].status = tr(l, "cancelled", "abgebrochen", "annulé").into();
            break;
        }
        let target = if job.backup { r.path.clone() } else { out_path.clone() };
        // With '-b' the originals are renamed: the table, or only the backglass when the table stays
        let done = ok && target.exists() && (!job.backup || sibling(&r.path, " (old).vpx").exists() || sibling(&r.path, " (old).directb2s").exists());
        // The script was changed meanwhile, e.g. by 'NVOffset remove'
        let nothing = script_only && ok && out.contains("Nothing to optimize in the table.");
        if nothing {
            view[i].status = tr(l, "nothing to do in the script", "im Script nichts zu tun", "rien à faire dans le script").into();
            if let Some(row) = db.get_mut(&r.path) {
                row.script = Some(false);
            }
        } else if done {
            let written = if !job.backup && out_backglass.exists() { &out_backglass } else { &in_backglass };
            let after = size(&target, written);
            view[i].before = Some(before);
            view[i].after = Some(after);
            view[i].status = if script_only { tr(l, "script optimized", "Script optimiert", "script optimisé") } else { tr(l, "optimized", "optimiert", "optimisée") }.into();
            view[i].ok = true;
            // Noted in analyze.csv, so that the next analysis has nothing to do
            if let Some(row) = db.get_mut(&r.path) {
                if !script_only {
                    row.optimized = file_stamp(&target);
                    row.script = row.script.map(|_| false);
                } else if job.backup {
                    // Only the script is new: the rest of the analysis still holds
                    row.stamp = file_stamp(&target).unwrap_or(row.stamp);
                    row.old = row.old.map(|old| old + after - before);
                    row.new = row.old.zip(row.saved).map(|(old, saved)| old - saved);
                    row.script = Some(false);
                }
            }
        } else {
            view[i].status = format!("{}: {}", tr(l, "error", "Fehler", "erreur"), last_line(&out));
            if created_by_us && !job.backup {
                let _ = std::fs::remove_file(&out_path);
            }
        }
        let rows: Vec<Row> = db.values().cloned().collect();
        match write_csv(&csv, &rows, job.comma) {
            Ok(()) => {
                let _ = tx.send(Msg::Rows(visible(rows)));
            }
            Err(e) => view[i].status = format!("{} ({}: {e})", view[i].status, csv.display()),
        }
        publish(&view);
    }
    for v in view.iter_mut().filter(|v| v.status == waiting) {
        v.status = tr(l, "not run", "nicht ausgeführt", "non exécutée").into();
    }
    publish(&view);
    finish(&summary);
}

// ---------------------------------------------------------------------------------------------
// NVOffset remove and VBS embed

#[derive(Clone, Copy, PartialEq)]
pub enum ScriptFix {
    NvOffset,
    Vbs,
}

pub struct ScriptJob {
    /// Ignore the folders stored in analyze.csv (see load_rows)
    pub any_path: bool,
    pub fix: ScriptFix,
    pub exe: PathBuf,
    pub dir: PathBuf,
    pub recurse: bool,
    pub comma: bool,
    pub lang: Lang,
}

pub fn fix_scripts(job: ScriptJob, stop: Arc<AtomicBool>, tx: Sender<Msg>) {
    let l = job.lang;
    let (option, label) = match job.fix {
        ScriptFix::NvOffset => ("--nvoffset-only", "NVOffset"),
        ScriptFix::Vbs => ("--embed-vbs", "VBS"),
    };
    let csv = job.dir.join(CSV_NAME);
    let mut db = load_and_clean(&job.dir, job.any_path, job.comma);
    let mut tables = Vec::new();
    collect_tables(&job.dir, job.recurse, true, &mut tables);
    // The backups stay as they are
    tables.retain(|p| !p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().ends_with("(old)")));
    if job.fix == ScriptFix::Vbs {
        tables.retain(|p| p.with_extension("vbs").exists());
    }
    tables.sort();
    let args = vec![option.to_string(), "--no-color".to_string()];
    let (mut checked, mut changed, mut before, mut errors) = (0, 0, 0, 0);
    for (i, table) in tables.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let name = table.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let _ = tx.send(Msg::Table(i + 1, tables.len()));
        let _ = tx.send(Msg::Status(name.clone()));
        let old_stamp = file_stamp(table);
        // Not killed by the stop button: a table is either changed completely or not at all
        let (ok, out, _) = run(&job.exe, &args, table, &AtomicBool::new(false), &tx);
        checked += 1;
        let has = |state: &str| out.lines().any(|line| line.starts_with(&format!("{label}: {state}")));
        let mark = if !ok {
            errors += 1;
            format!("Fehler: {}", last_line(&out))
        } else if job.fix == ScriptFix::Vbs && (has("embedded") || has("identical")) {
            changed += 1;
            tr(l, "embedded", "übernommen", "intégré").to_string()
        } else if job.fix == ScriptFix::NvOffset && (has("removed") || has("already-removed")) {
            if has("removed") {
                changed += 1;
            } else {
                before += 1;
            }
            let done = tr(l, "cleaned", "bereinigt", "nettoyée");
            if has("sidecar") {
                format!("{done} ({})", tr(l, "but the .vbs file next to it is used", "aber die .vbs-Datei daneben gilt", "mais le fichier .vbs à côté est utilisé"))
            } else {
                done.to_string()
            }
        } else {
            continue;
        };
        let size = std::fs::metadata(table).map(|m| m.len() as f64).ok();
        let new_stamp = file_stamp(table);
        let row = db.entry(table.clone()).or_insert_with(|| Row {
            name,
            // Older than every file: the next analysis includes this table
            stamp: NaiveDateTime::default(),
            old: size,
            new: None,
            saved: None,
            status: String::new(),
            analysed: String::new(),
            nvoffset: String::new(),
            vbs: String::new(),
            options: String::new(),
            assets: None,
            backglass: None,
            backglass_old: None,
            optimized: None,
            script: None,
            path: table.clone(),
        });
        // Only the script changed: an optimized table stays optimized
        if row.optimized == old_stamp && row.optimized.is_some() {
            row.optimized = new_stamp;
        }
        // Only the script changed: an analysis that was up to date still is
        if Some(row.stamp) == old_stamp {
            if let Some(s) = new_stamp {
                row.stamp = s;
            }
        }
        // The script is another one now
        row.script = None;
        match job.fix {
            ScriptFix::NvOffset => row.nvoffset = mark,
            ScriptFix::Vbs => row.vbs = mark,
        }
        let rows: Vec<Row> = db.values().cloned().collect();
        if let Err(e) = write_csv(&csv, &rows, job.comma) {
            let _ = tx.send(Msg::Status(format!("{}: {e}", csv.display())));
            let _ = tx.send(Msg::Finished);
            return;
        }
        let _ = tx.send(Msg::Rows(visible(rows)));
    }
    let summary = match job.fix {
        ScriptFix::NvOffset => format!(
            "NVOffset: {checked} {}, {changed} {}, {before} {}, {errors} {}",
            tr(l, "tables checked", "Tische geprüft", "tables vérifiées"),
            tr(l, "cleaned", "bereinigt", "nettoyées"),
            tr(l, "were cleaned before", "waren schon bereinigt", "déjà nettoyées"),
            tr(l, "errors", "Fehler", "erreurs"),
        ),
        ScriptFix::Vbs => format!(
            "VBS: {checked} {}, {changed} {}, {errors} {}",
            tr(l, "tables with a .vbs file", "Tische mit .vbs-Datei", "tables avec un fichier .vbs"),
            tr(l, "embedded", "übernommen", "intégrés"),
            tr(l, "errors", "Fehler", "erreurs"),
        ),
    };
    let _ = tx.send(Msg::Status(summary));
    let _ = tx.send(Msg::Finished);
}

#[cfg(test)]
mod sum_tests {
    use super::*;

    fn row(old: f64, saved: f64, backglass: Option<f64>, backglass_old: Option<f64>) -> Row {
        Row { name: String::new(), stamp: NaiveDateTime::default(), old: Some(old), new: None, saved: Some(saved), status: "OK".into(), analysed: String::new(), nvoffset: String::new(), vbs: String::new(), options: String::new(), assets: None, backglass, backglass_old, optimized: None, script: None, path: PathBuf::new() }
    }

    #[test]
    fn only_backglasses_that_get_smaller_count() {
        let s = sums(&[
            row(100.0, 15.0, Some(5.0), Some(30.0)),
            row(50.0, 0.0, Some(0.0), Some(20.0)),
            row(40.0, 4.0, None, None),
            // Analysed by an older version: the size of the backglass is missing
            row(80.0, 9.0, Some(3.0), None),
        ]);
        assert_eq!((s.tables, s.table_size, s.table_saved), (3, 140.0, 14.0));
        assert_eq!(s.backglass, Some((1, 30.0, 5.0)));
    }
}

#[cfg(test)]
mod optimized_tests {
    use super::*;

    #[test]
    fn optimized_tables_leave_the_list_until_they_change() {
        let dir = std::env::temp_dir().join(format!("vpx_optimized_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let table = dir.join("T.vpx");
        std::fs::write(&table, b"x").unwrap();
        let now = file_stamp(&table).unwrap();
        let earlier = NaiveDateTime::default();
        let csv = dir.join(CSV_NAME);
        let listed = |stamp, optimized| {
            let row = Row { name: "T".into(), stamp, old: Some(MB), new: None, saved: Some(0.0), status: "OK".into(), analysed: String::new(), nvoffset: String::new(), vbs: String::new(), options: String::new(), assets: None, backglass: None, backglass_old: None, optimized, script: None, path: table.clone() };
            write_csv(&csv, &[row], true).unwrap();
            visible(read_csv(&csv)).len()
        };
        // Not optimized; written under the table's name
        assert_eq!(listed(now, None), 1);
        assert_eq!(listed(earlier, Some(now)), 0);
        // Original with '(optimized).vpx' beside it, and after that file is gone
        std::fs::write(dir.join("T (optimized).vpx"), b"x").unwrap();
        assert_eq!(listed(now, Some(earlier)), 0);
        std::fs::remove_file(dir.join("T (optimized).vpx")).unwrap();
        assert_eq!(listed(now, Some(earlier)), 1);
        // A new version of the table
        assert_eq!(listed(earlier, Some(earlier)), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod path_tests {
    use super::*;

    #[test]
    fn tables_are_found_again_below_another_folder() {
        let dir = std::env::temp_dir().join(format!("vpx_paths_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("EM")).unwrap();
        std::fs::write(dir.join("T.vpx"), b"x").unwrap();
        std::fs::write(dir.join("EM").join("T.vpx"), b"x").unwrap();
        let found = |stored: &str| relocate(Path::new(stored), &dir);
        // Paths as Windows and Linux write them; the longest matching end wins
        assert_eq!(found(r"P:\Tables\EM\T.vpx"), Some(dir.join("EM").join("T.vpx")));
        assert_eq!(found(r"P:\Tables\T.vpx"), Some(dir.join("T.vpx")));
        assert_eq!(found("/mnt/pinball/EM/T.vpx"), Some(dir.join("EM").join("T.vpx")));
        assert_eq!(found(r"P:\Tables\Other.vpx"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn of_two_rows_of_a_table_the_later_stamp_stays() {
        let dir = std::env::temp_dir().join(format!("vpx_double_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("T.vpx"), b"x").unwrap();
        let row = |path: PathBuf, day: u32, analysed: &str| {
            let stamp = chrono::NaiveDate::from_ymd_opt(2026, 1, day).unwrap().and_hms_opt(0, 0, 0).unwrap();
            Row { name: "T".into(), stamp, old: Some(MB), new: None, saved: None, status: "OK".into(), analysed: analysed.into(), nvoffset: String::new(), vbs: String::new(), options: String::new(), assets: None, backglass: None, backglass_old: None, optimized: None, script: None, path }
        };
        let csv = dir.join(CSV_NAME);
        // The older table was analysed later: the time stamp counts
        write_csv(&csv, &[row(PathBuf::from(r"P:\EM\T.vpx"), 1, "2026-03-01 00:00:00"), row(dir.join("T.vpx"), 2, "2026-02-01 00:00:00")], true).unwrap();
        load_and_clean(&dir, true, true);
        let left = read_csv(&csv);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].path, dir.join("T.vpx"));
        assert_eq!(chrono::Datelike::day(&left[0].stamp), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
