//! VPX Optimizer: lists the findings of Visual Pinball X's table audit for a table, and fixes the
//! sound and image ones by re-encoding the table's assets, the same way VPX's own audit fixes do:
//! - stereo playfield sounds are downmixed to mono Ogg Opus (error in VPX),
//! - lossless / high bitrate sounds are re-encoded to Ogg Opus (info in VPX),
//! - images not stored as WebP (EXR for HDR) are re-encoded (info in VPX).
//! It also applies the fixes VPX's audit offers for the table and its parts (glass height, translucency
//! of opaque primitives, negative light intensity, invalid frictions, missing backdrop images, missing
//! PinMAMETimer / PulseTimer, optionally the ball mapping) and updates the table's integrity hash.

#[macro_use]
mod lang;

/// Set for '--json': the text output is left out
static QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// println! of the text output
macro_rules! say {
    ($($t:tt)*) => {
        if !QUIET.load(Ordering::Relaxed) {
            println!($($t)*)
        }
    };
}

mod assets;
mod audit;
mod b2s;
mod mac;
mod md5;
mod sound;
mod texture;
mod vpx;

/// Colors of the output (anstream drops them when the output is not a terminal or NO_COLOR is set)
mod color {
    use anstyle::{AnsiColor, Style};
    pub const HEADING: Style = AnsiColor::BrightCyan.on_default().bold();
    pub const ERROR: Style = AnsiColor::BrightRed.on_default();
    pub const ERROR_TAG: Style = AnsiColor::BrightRed.on_default().bold();
    pub const WARNING: Style = AnsiColor::Yellow.on_default();
    pub const WARNING_TAG: Style = AnsiColor::BrightYellow.on_default().bold();
    pub const DIM: Style = AnsiColor::BrightBlack.on_default();
    pub const GOOD: Style = AnsiColor::BrightGreen.on_default();
    pub const GOOD_BOLD: Style = AnsiColor::BrightGreen.on_default().bold();
    pub const NOTE: Style = AnsiColor::BrightCyan.on_default();
    pub const NAME: Style = AnsiColor::BrightWhite.on_default().bold();
    pub const BOLD: Style = Style::new().bold();

    pub fn paint(style: Style, text: impl std::fmt::Display) -> String {
        format!("{style}{text}{style:#}")
    }

    /// A count, colored only when it is not 0
    pub fn painted_count(style: Style, n: usize) -> String {
        if n == 0 { n.to_string() } else { paint(style, n) }
    }
}

/// An audit line as VPX writes it, colored by severity
fn colored(item: &Item) -> String {
    match item.severity {
        Severity::Error => format!("{} {}", paint(color::ERROR_TAG, ". Error:"), paint(color::ERROR, &item.text)),
        Severity::Warning => format!("{} {}", paint(color::WARNING_TAG, ". Warning:"), paint(color::WARNING, &item.text)),
        Severity::Info => paint(color::DIM, item.format()),
    }
}

use anstream::{eprint, println};
use anyhow::{Context, Result, bail};
use color::{paint, painted_count};
use std::panic::AssertUnwindSafe;
use serde_json::{Value, json};
use audit::{Item, Severity};
use clap::{CommandFactory, FromArgMatches};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(clap::Parser, Clone)]
#[command(
    version,
    about = "Checks a Visual Pinball X table (.vpx) like VPX's table audit and fixes what VPX's audit can fix",
    after_help = "Without -a, '<name> (optimized).vpx' is written next to the table; the table itself is not changed.\nWith -b the table is renamed to '<name> (old).vpx' and the optimized table gets its name."
)]
struct Args {
    /// The table to optimize (.vpx), or a folder: every table in it
    table: PathBuf,
    /// Analysis only: show the findings and sizes, write nothing
    #[arg(short = 'a', long = "analyse")]
    analyse: bool,
    /// Output file (default: '<name> (optimized).vpx' next to the table)
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Keep the original as '<name> (old).vpx' and give the optimized table the original name
    #[arg(short = 'b', long, conflicts_with_all = ["output", "analyse"])]
    backup: bool,
    /// Leave the sounds alone
    #[arg(long)]
    no_sounds: bool,
    /// Leave the images alone
    #[arg(long)]
    no_images: bool,
    /// Sounds: only fix the mono error (no space saving conversion to Ogg Opus)
    #[arg(long)]
    mono_only: bool,
    /// Convert images even when the file does not get smaller
    #[arg(long)]
    force_images: bool,
    /// Do not apply VPX's own fixes to the table and its parts (only sounds and images)
    #[arg(long)]
    no_table_fixes: bool,
    /// Also turn off the legacy 'spherical mapping' of the ball (changes how the ball looks)
    #[arg(long)]
    ball_mapping: bool,
    /// Output without colors
    #[arg(long)]
    no_color: bool,
    /// Only comment out the calls of 'NVOffset' in the table's script (nothing else is changed). The table
    /// keeps its name, the original stays as '<name> (old).vpx' if that does not exist yet
    #[arg(long, conflicts_with_all = ["output", "backup"])]
    nvoffset_only: bool,
    /// Only write the '.vbs' file next to the table into the table and delete the '.vbs' (nothing else is
    /// changed). The table keeps its name, the original stays as '<name> (old).vpx' if that does not exist yet
    #[arg(long, conflicts_with_all = ["output", "backup", "nvoffset_only"])]
    embed_vbs: bool,
    /// Only apply the optimizations of the table's script: sounds, images and parts stay as they are
    #[arg(long, conflicts_with_all = ["nvoffset_only", "embed_vbs", "no_table_fixes", "remove_unused", "merge_duplicates", "max_texture", "directb2s"])]
    script_only: bool,
    /// Only recompute the checksum (GameStg/MAC) and compare it with the stored one
    #[arg(long, hide = true)]
    check_mac: bool,
    /// With a folder: also the tables in its subfolders
    #[arg(short, long)]
    recurse: bool,
    /// Remove the sounds and images that neither the parts nor the script use
    #[arg(long)]
    remove_unused: bool,
    /// Store sounds and images that are in the table twice only once
    #[arg(long)]
    merge_duplicates: bool,
    /// Scale down images with a side longer than this, e.g. 4096
    #[arg(long, value_name = "PIXELS", value_parser = clap::value_parser!(u32).range(64..=16384))]
    max_texture: Option<u32>,
    /// Also compress the PNG images of the table's backglass (.directb2s) again, without loss
    #[arg(long)]
    directb2s: bool,
    /// Machine readable output (JSON) instead of text
    #[arg(long, conflicts_with_all = ["nvoffset_only", "embed_vbs", "check_mac"])]
    json: bool,
    /// Also list the notes (info) of the audit and every conversion
    #[arg(short, long)]
    verbose: bool,
    /// German output (Ausgabe auf Deutsch)
    #[arg(short = 'g', long, conflicts_with = "french")]
    german: bool,
    /// French output (sortie en français)
    #[arg(short = 'f', long)]
    french: bool,
}

/// The command line parser, with German help texts when German is requested
fn command() -> clap::Command {
    let cmd = Args::command();
    match lang::requested() {
        lang::Lang::English => cmd,
        lang::Lang::German => german_help(cmd),
        lang::Lang::French => french_help(cmd),
    }
}

fn german_help(cmd: clap::Command) -> clap::Command {
    let help = [
        ("table", "Der zu optimierende Tisch (.vpx) oder ein Verzeichnis: alle Tische darin"),
        ("analyse", "Nur analysieren: Meldungen und Größen ausgeben, nichts schreiben"),
        ("output", "Ausgabe-Datei (Standard: '<Name> (optimized).vpx' neben dem Tisch)"),
        ("backup", "Das Original in '<Name> (old).vpx' umbenennen und dem optimierten Tisch den Originalnamen geben"),
        ("no_sounds", "Sounds nicht anfassen"),
        ("no_images", "Bilder nicht anfassen"),
        ("mono_only", "Bei Sounds nur den Mono-Fehler beheben (keine Platzspar-Umwandlung nach Ogg Opus)"),
        ("force_images", "Bilder auch dann umwandeln, wenn die Datei dadurch nicht kleiner wird"),
        ("no_table_fixes", "Die VPX-eigenen Korrekturen an Tisch und Objekten nicht anwenden (nur Sounds und Bilder)"),
        ("ball_mapping", "Auch die veraltete 'spherical mapping' der Kugel abschalten (ändert das Aussehen der Kugel)"),
        ("nvoffset_only", "Nur die 'NVOffset'-Aufrufe im Script auskommentieren; der Tisch behält seinen Namen, das Original bleibt als '(old).vpx', falls es das noch nicht gibt"),
        ("script_only", "Nur die Script-Optimierungen anwenden: Sounds, Bilder und Objekte bleiben unverändert"),
        ("embed_vbs", "Nur die '.vbs'-Datei neben dem Tisch in den Tisch übernehmen und die '.vbs' löschen; der Tisch behält seinen Namen, das Original bleibt als '(old).vpx', falls es das noch nicht gibt"),
        ("no_color", "Ausgabe ohne Farben"),
        ("verbose", "Auch die Hinweise (Info) des Audits und jede Umwandlung einzeln auflisten"),
        ("german", "Ausgabe auf Deutsch"),
        ("recurse", "Bei einem Verzeichnis: auch die Tische in den Unterverzeichnissen"),
        ("remove_unused", "Sounds und Bilder entfernen, die weder Objekte noch Script verwenden"),
        ("merge_duplicates", "Doppelt im Tisch liegende Sounds und Bilder nur einmal speichern"),
        ("max_texture", "Bilder mit einer längeren Seite als diese verkleinern, z. B. 4096"),
        ("directb2s", "Auch die PNG-Bilder der Backglass-Datei (.directb2s) verlustfrei neu komprimieren"),
        ("json", "Maschinenlesbare Ausgabe (JSON) statt Text"),
        ("french", "Ausgabe auf Französisch"),
    ];
    let mut cmd = cmd
        .about("Prüft einen Visual Pinball X Tisch (.vpx) wie das Audit von VPX und behebt, was das VPX-Audit beheben kann")
        .after_help("Ohne -a wird '<Name> (optimized).vpx' neben den Tisch geschrieben; der Tisch selbst bleibt unverändert.\nMit -b wird der Tisch in '<Name> (old).vpx' umbenannt und der optimierte Tisch bekommt seinen Namen.")
        .help_template("{about-with-newline}\nAufruf: {usage}\n\nArgumente:\n{positionals}\n\nOptionen:\n{options}{after-help}")
        .override_usage("vpx_optimizer.exe [OPTIONEN] <TISCH>");
    for (id, text) in help {
        cmd = cmd.mut_arg(id, |a| a.help(text));
    }
    cmd = cmd.mut_arg("table", |a| a.value_name("TISCH")).mut_arg("output", |a| a.value_name("DATEI"));
    cmd.build();
    cmd.mut_arg("help", |a| a.help("Hilfe anzeigen")).mut_arg("version", |a| a.help("Version anzeigen"))
}

fn french_help(cmd: clap::Command) -> clap::Command {
    let help = [
        ("table", "La table à optimiser (.vpx) ou un dossier : toutes ses tables"),
        ("analyse", "Analyse seule : afficher les messages et les tailles, ne rien écrire"),
        ("output", "Fichier de sortie (par défaut : '<nom> (optimized).vpx' à côté de la table)"),
        ("backup", "Renommer l'original en '<nom> (old).vpx' et donner le nom d'origine à la table optimisée"),
        ("no_sounds", "Ne pas toucher aux sons"),
        ("no_images", "Ne pas toucher aux images"),
        ("mono_only", "Sons : corriger seulement l'erreur mono (pas de conversion en Ogg Opus pour gagner de la place)"),
        ("force_images", "Convertir les images même si le fichier ne devient pas plus petit"),
        ("no_table_fixes", "Ne pas appliquer les corrections propres à VPX sur la table et les objets (seulement sons et images)"),
        ("ball_mapping", "Désactiver aussi l'ancien 'spherical mapping' de la bille (change l'aspect de la bille)"),
        ("nvoffset_only", "Seulement mettre en commentaire les appels 'NVOffset' du script ; la table garde son nom, l'original reste en '(old).vpx' s'il n'existe pas encore"),
        ("script_only", "Appliquer seulement les optimisations du script : sons, images et objets restent inchangés"),
        ("embed_vbs", "Seulement intégrer dans la table le fichier '.vbs' placé à côté, puis supprimer le '.vbs' ; la table garde son nom, l'original reste en '(old).vpx' s'il n'existe pas encore"),
        ("no_color", "Sortie sans couleurs"),
        ("verbose", "Lister aussi les remarques (info) de l'audit et chaque conversion"),
        ("german", "Sortie en allemand"),
        ("recurse", "Avec un dossier : aussi les tables des sous-dossiers"),
        ("remove_unused", "Retirer les sons et images que ni les objets ni le script n'utilisent"),
        ("merge_duplicates", "Ne stocker qu'une fois les sons et images présents en double"),
        ("max_texture", "Réduire les images dont un côté dépasse cette taille, p. ex. 4096"),
        ("directb2s", "Recompresser aussi sans perte les images PNG du backglass (.directb2s)"),
        ("json", "Sortie lisible par machine (JSON) au lieu de texte"),
        ("french", "Sortie en français"),
    ];
    let mut cmd = cmd
        .about("Vérifie une table Visual Pinball X (.vpx) comme l'audit de VPX et corrige ce que l'audit de VPX sait corriger")
        .after_help("Sans -a, '<nom> (optimized).vpx' est écrit à côté de la table ; la table elle-même n'est pas modifiée.\nAvec -b, la table est renommée en '<nom> (old).vpx' et la table optimisée prend son nom.")
        .help_template("{about-with-newline}\nUtilisation : {usage}\n\nArguments :\n{positionals}\n\nOptions :\n{options}{after-help}")
        .override_usage("vpx_optimizer.exe [OPTIONS] <TABLE>");
    for (id, text) in help {
        cmd = cmd.mut_arg(id, |a| a.help(text));
    }
    cmd = cmd.mut_arg("output", |a| a.value_name("FICHIER"));
    cmd.build();
    cmd.mut_arg("help", |a| a.help("Afficher l'aide")).mut_arg("version", |a| a.help("Afficher la version"))
}

/// What happened to one sound or image
struct AssetResult {
    name: String,
    /// The audit findings for this asset
    findings: Vec<Item>,
    /// Size of the sound / image file before and after the optimization
    before: usize,
    after: usize,
    /// The new stream, when the asset is converted
    replacement: Option<Vec<u8>>,
    /// What was done, or why nothing was done
    note: String,
    /// Old and new pixel size of a scaled down image
    resized: Option<((u32, u32), (u32, u32))>,
    /// Leaves the table (unused or duplicate)
    removed: bool,
}

impl AssetResult {
    fn fine(name: String, size: usize) -> Self {
        Self { name, findings: Vec::new(), before: size, after: size, replacement: None, note: String::new(), resized: None, removed: false }
    }
}

fn mb(n: usize) -> String {
    if n >= 1 << 20 { format!("{:.1} MB", n as f64 / (1 << 20) as f64) } else { format!("{:.0} KB", n as f64 / 1024.0) }
}

fn process_sound(stream: &[u8], version: i32, args: &Args) -> AssetResult {
    let s = match sound::SoundStream::parse(stream, version) {
        Ok(s) => s,
        Err(e) => {
            let mut r = AssetResult::fine("?".into(), 0);
            r.findings.push(Item::new(Severity::Error, format!("sound stream could not be read: {e}")));
            r.note = tr!("not readable", "nicht lesbar", "illisible");
            return r;
        }
    };
    let name = s.display_name();
    let mut r = AssetResult::fine(name.clone(), s.data.len());
    if args.no_sounds {
        return r;
    }
    // An Ogg Opus file that is mono (or a backglass sound) needs no fix: no need to decode it
    if sound::opus_channels(&s.data).is_some_and(|c| c == 1 || (c > 1 && s.backglass)) {
        return r;
    }
    let pcm = match sound::decode(&s.data) {
        Ok(p) => p,
        Err(e) => {
            r.findings.push(Item::new(Severity::Error, format!("sound '{name}' could not be decoded (invalid or unsupported file)")));
            r.note = tr!("cannot be decoded: {e}", "nicht dekodierbar: {e}", "impossible à décoder : {e}");
            return r;
        }
    };
    let Some(plan) = sound::plan(&s, &pcm) else { return r };
    if plan.kind == sound::FixKind::Mono {
        r.findings.push(Item::new(Severity::Error, format!("sound '{name}' is used for playfield physical sound but has multiple channels (not mono).")));
    }
    if plan.compact {
        let how = if plan.codec == sound::Codec::Lossless { "much more compact" } else { "more compact at this quality" };
        r.findings.push(Item::new(Severity::Info, format!("sound '{name}' is not stored in the 'Ogg Opus' format, which is {how}")));
    }
    if plan.kind == sound::FixKind::Compact && args.mono_only {
        r.note = tr!("--mono-only: not converted", "--mono-only: nicht umgewandelt", "--mono-only : non converti");
        return r;
    }
    let opus = match sound::encode_ogg_opus(&pcm, plan.channels, plan.bitrate) {
        Ok(o) => o,
        Err(e) => {
            r.note = tr!("Opus encoding failed: {e}", "Opus-Kodierung fehlgeschlagen: {e}", "échec de l'encodage Opus : {e}");
            return r;
        }
    };
    if plan.kind == sound::FixKind::Compact && opus.len() >= s.data.len() {
        r.note = tr!("Ogg Opus would not be smaller ({} instead of {})", "Ogg Opus wäre nicht kleiner ({} statt {})", "Ogg Opus ne serait pas plus petit ({} au lieu de {})", mb(opus.len()), mb(s.data.len()));
        return r;
    }
    let what = match plan.kind {
        sound::FixKind::Mono => tr!("{} channels -> mono", "{} Kanäle -> Mono", "{} canaux -> mono", plan.source_channels),
        sound::FixKind::Compact => format!("{:?} -> Ogg Opus", plan.codec),
    };
    let src_rate = if plan.source_bitrate > 0 { tr!(", source {} kbit/s", ", Quelle {} kbit/s", ", source {} kbit/s", plan.source_bitrate / 1000) } else { String::new() };
    r.note = format!("{what}, {} Hz, {} kbit/s{src_rate}", plan.source_rate, plan.bitrate / 1000);
    r.after = opus.len();
    r.replacement = Some(s.serialize_with(&opus));
    r
}

fn process_image(stream: &[u8], args: &Args, flexdmd: &audit::FlexDmdImages) -> AssetResult {
    let img = match texture::ImageStream::parse(stream) {
        Ok(i) => i,
        Err(e) => {
            let mut r = AssetResult::fine("?".into(), 0);
            r.findings.push(Item::new(Severity::Error, format!("image stream could not be read: {e}")));
            r.note = tr!("not readable", "nicht lesbar", "illisible");
            return r;
        }
    };
    let name = String::from_utf8_lossy(&img.name()).into_owned();
    let Some(data) = img.file_data() else { return AssetResult::fine(name, 0) };
    let mut r = AssetResult::fine(name.clone(), data.len());
    if img.is_linked() || img.is_legacy_bits() {
        return r; // Linked images are not audited, legacy BITS images become WebP when VPX loads them
    }
    let path = img.path();
    let hdr = texture::is_hdr(&path, data);
    let path_text = String::from_utf8_lossy(&path).to_lowercase();
    if let Some(max) = args.max_texture.filter(|_| !args.no_images && !flexdmd.contains(&name))
        && let Some(from) = texture::dimensions(data).filter(|(w, h)| *w.max(h) > max)
    {
        match texture::shrink(data, hdr, max) {
            Ok((small, ext, to)) => {
                r.note = format!("{}x{} -> {}x{}", from.0, from.1, to.0, to.1);
                r.after = small.len();
                r.resized = Some((from, to));
                let new_path = sound::replace_extension(&path, &img.name(), ext);
                let mut img = img;
                img.set_size(to.0, to.1);
                r.replacement = Some(img.serialize_with(small, &new_path));
            }
            Err(e) => r.note = e.to_string(),
        }
        return r;
    }
    if !hdr && texture::is_webp(data) && flexdmd.surely_contains(&name) {
        // FlexDMD loads it from the table file but cannot read WebP: back to PNG
        r.findings.push(Item::new(
            Severity::Warning,
            format!("Image '{name}' is loaded by FlexDMD, which cannot read its 'WebP' format, so the DMD fails (check of VPX Optimizer)"),
        ));
        if args.no_images {
            return r;
        }
        match texture::encode_png(data) {
            Ok(png) => {
                r.note = tr!("WebP -> PNG (FlexDMD cannot read WebP)", "WebP -> PNG (FlexDMD kann kein WebP lesen)", "WebP -> PNG (FlexDMD ne sait pas lire le WebP)");
                r.after = png.len();
                let new_path = sound::replace_extension(&path, &img.name(), ".png");
                r.replacement = Some(img.serialize_with(png, &new_path));
            }
            Err(e) => r.note = e.to_string(),
        }
        return r;
    }
    if path_text.ends_with(if hdr { ".exr" } else { ".webp" }) {
        return r;
    }
    let extension = path_text.rfind('.').map(|p| path_text[p..].to_string()).unwrap_or_default();
    let target = if hdr { "EXR" } else { "WebP" };
    r.findings.push(Item::new(
        Severity::Info,
        format!(
            "{} '{name}' is stored in the '{extension}' format instead of '{target}', which is usually more compact",
            if hdr { "HDR image" } else { "Image" }
        ),
    ));
    if args.no_images {
        return r;
    }
    if flexdmd.contains(&name) {
        r.note = tr!(
            "loaded by FlexDMD from the table file (FlexDMD cannot read {target})",
            "wird von FlexDMD aus der Tischdatei geladen (FlexDMD kann kein {target} lesen)",
            "chargée par FlexDMD depuis le fichier de la table (FlexDMD ne sait pas lire le {target})"
        );
        return r;
    }
    let encoded = if hdr {
        texture::encode_exr(data).map(|e| (e, "HDR -> EXR".to_string(), ".exr"))
    } else {
        texture::encode_webp(data).map(|e| {
            let note = match e.lossy_quality {
                Some(q) => tr!("JPEG -> WebP lossy, quality {q}", "JPEG -> WebP verlustbehaftet, Qualität {q}", "JPEG -> WebP avec perte, qualité {q}"),
                None => tr!("-> WebP lossless", "-> WebP verlustfrei", "-> WebP sans perte"),
            };
            (e.data, note, ".webp")
        })
    };
    let (encoded, note, ext) = match encoded {
        Ok(e) => e,
        Err(e) => {
            r.note = tr!("{e} ['{}', header {:02X?}]", "{e} ['{}', Kopf {:02X?}]", "{e} ['{}', en-tête {:02X?}]", String::from_utf8_lossy(&path), &data[..data.len().min(12)]);
            return r;
        }
    };
    if encoded.len() >= data.len() && !args.force_images {
        r.note = tr!("{target} would not be smaller ({} instead of {})", "{target} wäre nicht kleiner ({} statt {})", "{target} ne serait pas plus petit ({} au lieu de {})", mb(encoded.len()), mb(data.len()));
        return r;
    }
    r.note = note;
    r.after = encoded.len();
    let new_path = sound::replace_extension(&path, &img.name(), ext);
    r.replacement = Some(img.serialize_with(encoded, &new_path));
    r
}

/// '<name> (old).vpx', the name of the original with -b
fn old_name(input: &Path) -> PathBuf {
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    input.with_file_name(format!("{stem} (old).vpx"))
}

/// Where -b writes the optimized table before the names are swapped
fn temporary_output(input: &Path) -> PathBuf {
    let name = input.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    input.with_file_name(format!("{name}.optimizing"))
}

/// -b: the table becomes '<name> (old).vpx', the optimized one takes its name
fn swap_names(table: &Path, old: &Path, optimized: &Path) -> Result<()> {
    if old.exists() {
        bail!(tr!(
            "'{}' already exists, the optimized table stays in '{}'",
            "'{}' gibt es schon, der optimierte Tisch bleibt in '{}'",
            "'{}' existe déjà, la table optimisée reste dans '{}'",
            old.display(),
            optimized.display()
        ));
    }
    std::fs::rename(table, old).with_context(|| {
        tr!(
            "'{}' cannot be renamed, the optimized table stays in '{}'",
            "'{}' kann nicht umbenannt werden, der optimierte Tisch bleibt in '{}'",
            "impossible de renommer '{}', la table optimisée reste dans '{}'",
            table.display(),
            optimized.display()
        )
    })?;
    if let Err(e) = std::fs::rename(optimized, table) {
        // Put the original back
        let _ = std::fs::rename(old, table);
        return Err(e).with_context(|| tr!("'{}' cannot be renamed", "'{}' kann nicht umbenannt werden", "impossible de renommer '{}'", optimized.display()));
    }
    Ok(())
}

fn default_output(input: &Path) -> PathBuf {
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    input.with_file_name(format!("{stem} (optimized).vpx"))
}

/// The '/GameStg/<prefix>N' streams, in table order (N ascending)
fn numbered<'a>(file: &'a vpx::VpxFile, prefix: &str) -> Vec<(&'a PathBuf, &'a [u8])> {
    let mut v: Vec<(usize, &PathBuf, &[u8])> = file
        .streams
        .iter()
        .filter(|(p, _)| p.parent() == Some(Path::new("/GameStg")))
        .filter_map(|(p, d)| {
            let n = p.file_name()?.to_str()?.strip_prefix(prefix)?;
            let index: usize = n.bytes().all(|c| c.is_ascii_digit()).then(|| n.parse().ok()).flatten()?;
            Some((index, p, d.as_slice()))
        })
        .collect();
    v.sort_by_key(|(n, _, _)| *n);
    v.into_iter().map(|(_, p, d)| (p, d)).collect()
}

/// The streams changed and added by the table fixes
#[derive(Default)]
struct TableFixes {
    replacements: HashMap<PathBuf, Vec<u8>>,
    added: Vec<(PathBuf, Vec<u8>)>,
    applied: bool,
}

const GAME_DATA: &str = "/GameStg/GameData";
const MAC: &str = "/GameStg/MAC";

/// Applies the fixes of the audit items to the table streams. The table's integrity hash covers the
/// GameData stream, so it is recomputed; this is only done when the stored hash can be reproduced
fn table_fixes<'a>(file: &vpx::VpxFile, items: impl Iterator<Item = &'a Item>) -> Result<TableFixes, String> {
    let changes: Vec<&audit::Change> = items.flat_map(|i| &i.fix).collect();
    if changes.is_empty() {
        return Ok(TableFixes::default());
    }
    let original_game_data = file.stream(GAME_DATA).ok_or_else(|| tr!("no GameData stream", "kein GameData-Stream", "pas de flux GameData"))?;
    let stored_mac = file.stream(MAC).ok_or_else(|| tr!("no checksum (GameStg/MAC) in the table", "keine Prüfsumme (GameStg/MAC) im Tisch", "pas de somme de contrôle (GameStg/MAC) dans la table"))?;
    match mac::compute(file, original_game_data, &HashMap::new()) {
        Some(mac) if mac.as_slice() == stored_mac => {}
        Some(_) => return Err(tr!("the table's checksum cannot be reproduced", "die Prüfsumme des Tischs lässt sich nicht nachvollziehen", "la somme de contrôle de la table ne peut pas être reproduite")),
        None => return Err(tr!("table format too old for the checksum computation (before VPX 10)", "Tischformat zu alt für die Prüfsummen-Berechnung (vor VPX 10)", "format de table trop ancien pour le calcul de la somme de contrôle (avant VPX 10)")),
    }

    let mut streams: HashMap<String, Vec<u8>> = HashMap::new();
    let mut patches: Vec<(&str, usize, usize, &[u8])> = Vec::new();
    let mut timers: Vec<&str> = Vec::new();
    for c in changes {
        match c {
            audit::Change::Patch { stream, offset, len, bytes } => patches.push((stream, *offset, *len, bytes)),
            audit::Change::CreateTimer(name) => {
                if !timers.contains(&name.as_str()) {
                    timers.push(name)
                }
            }
        }
    }
    // Last offset first, so that a change of length does not move the following ones
    patches.sort_by(|a, b| a.0.cmp(b.0).then(b.1.cmp(&a.1)));
    patches.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    for (stream, offset, len, bytes) in patches {
        let data = streams.entry(stream.to_string()).or_insert_with(|| file.stream(stream).unwrap_or_default().to_vec());
        if offset + len > data.len() {
            return Err(tr!("invalid position in {stream}", "ungültige Position in {stream}", "position invalide dans {stream}"));
        }
        data.splice(offset..offset + len, bytes.iter().copied());
    }

    let mut added = Vec::new();
    if !timers.is_empty() {
        let first = numbered(file, "GameItem").len();
        let game_data = streams.entry(GAME_DATA.to_string()).or_insert_with(|| original_game_data.to_vec());
        let (at, count) = audit::part_count(game_data).ok_or_else(|| tr!("part count (SEDT) missing", "Objektanzahl (SEDT) fehlt", "nombre d'objets (SEDT) manquant"))?;
        if count as usize != first {
            return Err(tr!("part count does not match the part streams", "Objektanzahl passt nicht zu den Objekt-Streams", "le nombre d'objets ne correspond pas aux flux d'objets"));
        }
        game_data[at..at + 4].copy_from_slice(&(count + timers.len() as i32).to_le_bytes());
        for (i, name) in timers.iter().enumerate() {
            added.push((PathBuf::from(format!("/GameStg/GameItem{}", first + i)), audit::timer_stream(name)));
        }
    }

    let mut replacements: HashMap<PathBuf, Vec<u8>> = streams.into_iter().map(|(p, d)| (PathBuf::from(p), d)).collect();
    // The hash covers GameData and the collections
    if replacements.keys().any(|p| p == Path::new(GAME_DATA) || p.to_string_lossy().contains("Collection")) {
        let game_data = replacements.get(Path::new(GAME_DATA)).map_or(original_game_data, Vec::as_slice);
        let mac = mac::compute(file, game_data, &replacements).ok_or_else(|| tr!("checksum of the fixed data cannot be computed", "Prüfsumme der korrigierten Daten nicht berechenbar", "impossible de calculer la somme de contrôle des données corrigées"))?;
        replacements.insert(PathBuf::from(MAC), mac.to_vec());
    }
    Ok(TableFixes { replacements, added, applied: true })
}

/// --nvoffset-only. The first word after 'NVOffset:' of the output is read by the GUI, do not translate
fn nvoffset_only(args: &Args, file: &vpx::VpxFile) -> Result<()> {
    // VPX runs a script file of the same name instead of the one in the table
    if args.table.with_extension("vbs").exists() {
        say!("NVOffset: sidecar ('{}' replaces the table's script and is not changed)", args.table.with_extension("vbs").display());
    }
    let (places, change) = match audit::nvoffset(file) {
        audit::NvOffset::Unused => {
            say!("NVOffset: unused");
            return Ok(());
        }
        audit::NvOffset::Removed => {
            say!("NVOffset: already-removed");
            return Ok(());
        }
        audit::NvOffset::Found(places, change) => (places, change),
    };
    if args.analyse {
        say!("NVOffset: found {places}");
        return Ok(());
    }
    let item = Item::new(Severity::Error, "NVOffset".to_string()).with_fix(vec![change]);
    let fixes = table_fixes(file, std::iter::once(&item)).map_err(|why| anyhow::anyhow!(why))?;
    let temporary = temporary_output(&args.table);
    file.write(&temporary, &fixes.replacements, &fixes.added, &Default::default())?;
    let old = old_name(&args.table);
    if old.exists() {
        // The original is kept already
        std::fs::rename(&temporary, &args.table)
            .with_context(|| tr!("'{}' cannot be written", "'{}' kann nicht geschrieben werden", "impossible d'écrire '{}'", args.table.display()))?;
        say!("NVOffset: removed {places}");
    } else {
        swap_names(&args.table, &old, &temporary)?;
        say!("NVOffset: removed {places} (original: {})", old.display());
    }
    Ok(())
}

/// The script of a '.vbs' file as it goes into the table
fn sidecar_script(path: &Path) -> Result<Vec<u8>> {
    let mut script = std::fs::read(path).with_context(|| path.display().to_string())?;
    if script.starts_with(&[0xFF, 0xFE]) || script.starts_with(&[0xFE, 0xFF]) {
        bail!(tr!("'{}' is stored as UTF-16, save it as ANSI or UTF-8", "'{}' ist als UTF-16 gespeichert, bitte als ANSI oder UTF-8 speichern", "'{}' est enregistré en UTF-16, l'enregistrer en ANSI ou UTF-8", path.display()));
    }
    if script.starts_with(&[0xEF, 0xBB, 0xBF]) {
        script.drain(..3);
    }
    if script.trim_ascii().is_empty() {
        bail!(tr!("'{}' is empty", "'{}' ist leer", "'{}' est vide", path.display()));
    }
    Ok(script)
}

/// --embed-vbs. The first word after 'VBS:' of the output is read by the GUI, do not translate
fn embed_vbs(args: &Args) -> Result<()> {
    let vbs = args.table.with_extension("vbs");
    if !vbs.exists() {
        say!("VBS: none");
        return Ok(());
    }
    let script = sidecar_script(&vbs)?;
    let file = vpx::VpxFile::read(&args.table)?;
    let change = audit::replace_script(&file, &script).ok_or_else(|| anyhow::anyhow!(tr!("no script in the table", "kein Script im Tisch", "pas de script dans la table")))?;
    if args.analyse {
        say!("VBS: found");
        return Ok(());
    }
    let delete = || std::fs::remove_file(&vbs).with_context(|| vbs.display().to_string());
    let Some(change) = change else {
        delete()?;
        say!("VBS: identical (the table holds this script already, '{}' deleted)", vbs.display());
        return Ok(());
    };
    let item = Item::new(Severity::Error, "VBS".to_string()).with_fix(vec![change]);
    let fixes = table_fixes(&file, std::iter::once(&item)).map_err(|why| anyhow::anyhow!(why))?;
    let temporary = temporary_output(&args.table);
    file.write(&temporary, &fixes.replacements, &fixes.added, &Default::default())?;
    // The '.vbs' is deleted, so first make sure the written table holds it
    let written = vpx::VpxFile::read(&temporary)?;
    let game_data = written.stream(GAME_DATA);
    let holds = game_data.and_then(audit::script_of) == Some(script.as_slice())
        && game_data.and_then(|gd| mac::compute(&written, gd, &HashMap::new())).is_some_and(|m| written.stream(MAC) == Some(&m[..]));
    if !holds {
        let _ = std::fs::remove_file(&temporary);
        bail!(tr!("the written table does not pass the check, nothing changed", "der geschriebene Tisch besteht die Kontrolle nicht, nichts geändert", "la table écrite échoue au contrôle, rien n'a été modifié"));
    }
    let old = old_name(&args.table);
    let original = if old.exists() {
        // The original is kept already
        std::fs::rename(&temporary, &args.table)
            .with_context(|| tr!("'{}' cannot be written", "'{}' kann nicht geschrieben werden", "impossible d'écrire '{}'", args.table.display()))?;
        String::new()
    } else {
        swap_names(&args.table, &old, &temporary)?;
        format!(" (original: {})", old.display())
    };
    delete()?;
    say!("VBS: embedded{original}");
    Ok(())
}

fn percent(before: usize, after: usize) -> String {
    if before == 0 {
        return String::new();
    }
    let change = (after as f64 / before as f64 - 1.0) * 100.0;
    let text = format!(" ({change:+.0} %)");
    if change < -0.5 {
        paint(color::GOOD, text)
    } else if change > 0.5 {
        paint(color::WARNING, text)
    } else {
        text
    }
}

/// The .directb2s next to the table
fn backglass_of(table: &Path) -> PathBuf {
    table.with_extension("directb2s")
}

/// '--directb2s': the backglass gets the name that fits the written table
fn process_backglass(args: &Args, output: &Path, old: &Path, changed: bool) -> Result<Value> {
    let source = backglass_of(&args.table);
    if !args.directb2s || !source.exists() {
        return Ok(Value::Null);
    }
    let xml = std::fs::read(&source)?;
    let result = b2s::optimize(&xml)?;
    let mut written = None;
    if !args.analyse && result.smaller > 0 {
        if args.backup {
            let kept = backglass_of(old);
            if kept.exists() {
                bail!(tr!("'{}' already exists", "'{}' gibt es schon", "'{}' existe déjà", kept.display()));
            }
            std::fs::rename(&source, &kept)?;
            if let Err(e) = vpx::write_whole(&source, &result.xml) {
                let _ = std::fs::rename(&kept, &source);
                return Err(e);
            }
            written = Some(source.clone());
        } else {
            // B2S pairs by name: an unchanged table is copied, so that the new backglass has its table
            if !changed {
                std::fs::copy(&args.table, output).with_context(|| output.display().to_string())?;
                say!("\n{} {}", paint(color::GOOD_BOLD, tr!("Written:", "Geschrieben:", "Écrit :")), paint(color::NAME, output.display()));
            }
            let target = backglass_of(output);
            vpx::write_whole(&target, &result.xml)?;
            written = Some(target);
        }
    }
    say!(
        "  {} {:>9} -> {}{}   {}",
        paint(color::BOLD, format!("{:11}", "directb2s")),
        mb(xml.len()),
        paint(color::BOLD, format!("{:>9}", mb(result.xml.len()))),
        percent(xml.len(), result.xml.len()),
        paint(color::DIM, tr!("({} of {} images smaller)", "({} von {} Bildern kleiner)", "({} images sur {} réduites)", result.smaller, result.images))
    );
    Ok(json!({ "before": xml.len(), "after": result.xml.len(), "images": result.images, "smaller": result.smaller, "written": written }))
}

/// The tables of a folder, without the '(old)' and '(optimized)' ones
fn tables_in(dir: &Path, recurse: bool, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| dir.display().to_string())? {
        let path = entry?.path();
        if path.is_dir() {
            if recurse {
                tables_in(&path, true, out)?;
            }
        } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("vpx")) {
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !(stem.ends_with("(old)") || stem.ends_with("(optimized)")) {
                out.push(path);
            }
        }
    }
    Ok(())
}

/// One table, or every table of a folder: a failing table does not stop the others
fn main() -> Result<()> {
    lang::set(lang::requested());
    let args = Args::from_arg_matches(&command().get_matches()).unwrap_or_else(|e| e.exit());
    lang::set(if args.german {
        lang::Lang::German
    } else if args.french {
        lang::Lang::French
    } else {
        lang::Lang::English
    });
    if args.no_color {
        anstream::ColorChoice::Never.write_global();
    }
    QUIET.store(args.json, Ordering::Relaxed);
    let folder = args.table.is_dir();
    if !folder && !args.json {
        return process(&args).map(|_| ());
    }
    let mut tables = vec![args.table.clone()];
    if folder {
        if args.output.is_some() {
            bail!(tr!("'--output' needs a single table", "'--output' geht nur mit einem einzelnen Tisch", "'--output' demande une seule table"));
        }
        tables.clear();
        tables_in(&args.table, args.recurse, &mut tables)?;
        tables.sort();
    }
    let mut reports = Vec::new();
    let (mut failed, mut before, mut after) = (0, 0, 0);
    for (i, table) in tables.iter().enumerate() {
        say!("\n{}", paint(color::HEADING, format!("=== {}/{}: {} ===", i + 1, tables.len(), table.display())));
        let one = Args { table: table.clone(), ..args.clone() };
        let result = std::panic::catch_unwind(|| process(&one)).unwrap_or_else(|_| Err(anyhow::anyhow!("internal error")));
        match result {
            Ok(report) => {
                before += report["sizes"]["file"]["before"].as_u64().unwrap_or(0);
                after += report["sizes"]["file"]["after"].as_u64().unwrap_or(0);
                reports.push(report);
            }
            Err(e) => {
                failed += 1;
                say!("{}", paint(color::ERROR, format!("{e:#}")));
                reports.push(json!({ "table": table, "status": "error", "error": format!("{e:#}") }));
            }
        }
    }
    if args.json {
        let all = json!({ "schema": 1, "version": env!("CARGO_PKG_VERSION"), "analyse": args.analyse, "tables": reports });
        anstream::println!("{}", serde_json::to_string_pretty(&all)?);
    } else {
        say!("\n{}", paint(color::HEADING, tr!("{} tables, {failed} with errors: {} -> {}", "{} Tische, {failed} mit Fehlern: {} -> {}", "{} tables, {failed} en erreur : {} -> {}", tables.len(), mb(before as usize), mb(after as usize))));
    }
    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}

/// Optimizes (or analyses) the table 'args.table' and reports what was done
fn process(args: &Args) -> Result<Value> {
    // '--script-only' leaves every sound and image as it is
    let script_only = Args { no_sounds: true, no_images: true, ..args.clone() };
    let args = if args.script_only { &script_only } else { args };
    // With -b the optimized table is first written next to the table, then the names are swapped
    let old = old_name(&args.table);
    if args.backup && old.exists() {
        bail!(tr!("'{}' already exists", "'{}' gibt es schon", "'{}' existe déjà", old.display()));
    }
    let output = match (&args.output, args.backup) {
        (Some(o), _) => o.clone(),
        (None, true) => temporary_output(&args.table),
        (None, false) => default_output(&args.table),
    };
    if !args.analyse && std::path::absolute(&output)? == std::path::absolute(&args.table)? {
        bail!(tr!("The output must not be the table itself", "Die Ausgabe darf nicht der Tisch selbst sein", "La sortie ne doit pas être la table elle-même"));
    }

    if args.embed_vbs {
        return embed_vbs(args).map(|()| Value::Null);
    }

    say!("{} {} ...", paint(color::DIM, tr!("Reading", "Lese", "Lecture de")), paint(color::NAME, args.table.display()));
    let file = vpx::VpxFile::read(&args.table)?;
    if args.nvoffset_only {
        return nvoffset_only(args, &file).map(|()| Value::Null);
    }
    let version = file.file_version();
    let sounds = numbered(&file, "Sound");
    let images = numbered(&file, "Image");
    if args.check_mac {
        let computed = file.stream(GAME_DATA).and_then(|gd| mac::compute(&file, gd, &HashMap::new()));
        let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
        say!("{} {}", tr!("stored:  ", "gespeichert:", "enregistrée :"), file.stream(MAC).map(hex).unwrap_or_default());
        say!("{} {}", tr!("computed:", "berechnet:  ", "calculée :   "), computed.map(|m| hex(&m)).unwrap_or_default());
        return Ok(Value::Null);
    }
    say!("{}", paint(color::DIM, tr!("File format {}.{:02}, {} sounds, {} images", "Dateiformat {}.{:02}, {} Sounds, {} Bilder", "Format de fichier {}.{:02}, {} sons, {} images", version / 100, version % 100, sounds.len(), images.len())));

    let (head, tail) = audit::run(&file, version, &audit::Options { ball_mapping: args.ball_mapping, sidecar_script: args.table.with_extension("vbs").exists() });
    let flexdmd = audit::FlexDmdImages::read(&file);
    let mut unreadable = false;
    let mut assets_plan = assets::Plan::default();
    if args.remove_unused || args.merge_duplicates {
        let sidecar = std::fs::read(args.table.with_extension("vbs")).ok();
        match assets::Usage::read(&file, sidecar.as_deref()) {
            Some(usage) => {
                let none = Vec::new();
                let of_sounds = if args.no_sounds { &none } else { &sounds };
                let of_images = if args.no_images { &none } else { &images };
                assets_plan = assets::plan(&file, &usage, version, of_sounds, of_images, args.remove_unused, args.merge_duplicates, &flexdmd);
            }
            None => unreadable = true,
        }
    }
    let asset_item = (!assets_plan.removed.is_empty()).then(|| Item::new(Severity::Info, "assets").with_fix(std::mem::take(&mut assets_plan.changes)));
    let audit_items = head.iter().chain(&tail).filter(|_| !args.no_table_fixes);
    let (table_fixes, table_fix_problem) = match crate::table_fixes(&file, asset_item.iter().chain(audit_items)) {
        Ok(f) => (f, None),
        Err(why) => (TableFixes::default(), Some(why)),
    };
    // Of all fixes only the new script; timers and other parts stay out
    let table_fixes = if args.script_only {
        let script = table_fixes.replacements.get(Path::new(GAME_DATA)).and_then(|gd| audit::script_of(gd));
        match script.and_then(|s| audit::replace_script(&file, s)).flatten() {
            Some(change) => {
                let item = Item::new(Severity::Info, "script").with_fix(vec![change]);
                crate::table_fixes(&file, std::iter::once(&item)).map_err(|why| anyhow::anyhow!(why))?
            }
            None => TableFixes::default(),
        }
    } else {
        table_fixes
    };
    // Without a new checksum nothing can be removed
    if table_fix_problem.is_some() {
        assets_plan.removed.clear();
    }

    let total = sounds.len() + images.len();
    let done = AtomicUsize::new(0);
    let tick = || {
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        if (n % 25 == 0 || n == total) && !QUIET.load(Ordering::Relaxed) {
            eprint!("\r{}", paint(color::DIM, tr!("Analysing sounds and images {n}/{total} ...", "Analysiere Sounds und Bilder {n}/{total} ...", "Analyse des sons et des images {n}/{total} ...")));
        }
    };
    // One pool for sounds and images, the biggest first so that no large asset is left for the end
    enum Job<'a> {
        Sound(&'a PathBuf, &'a [u8]),
        Image(&'a PathBuf, &'a [u8]),
    }
    let mut jobs: Vec<Job> = sounds.iter().map(|(p, d)| Job::Sound(p, d)).chain(images.iter().map(|(p, d)| Job::Image(p, d))).collect();
    jobs.sort_by_key(|j| match j {
        Job::Sound(_, d) | Job::Image(_, d) => std::cmp::Reverse(d.len()),
    });
    let results: Vec<(bool, PathBuf, AssetResult)> = jobs
        .par_iter()
        .with_max_len(1)
        .map(|j| {
            // A broken asset that makes a decoder panic stays as it is, the rest of the table goes on
            let guarded = |d: &[u8], run: &dyn Fn() -> AssetResult| {
                std::panic::catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| {
                    let mut r = AssetResult::fine("?".into(), d.len());
                    r.findings.push(Item::new(Severity::Error, "a sound or image could not be processed (internal decoder error), it stays unchanged".to_string()));
                    r.note = tr!("not readable", "nicht lesbar", "illisible");
                    r
                })
            };
            let r = match *j {
                Job::Sound(p, d) => (true, p.clone(), guarded(d, &|| process_sound(d, version, args))),
                Job::Image(p, d) => (false, p.clone(), guarded(d, &|| process_image(d, args, &flexdmd))),
            };
            tick();
            r
        })
        .collect();
    let (mut sound_results, mut image_results) = (Vec::new(), Vec::new());
    for (is_sound, p, r) in results {
        if is_sound { sound_results.push((p, r)) } else { image_results.push((p, r)) }
    }
    // Back to table order
    let order = |v: &mut Vec<(PathBuf, AssetResult)>, list: &[(&PathBuf, &[u8])]| {
        let index: HashMap<&PathBuf, usize> = list.iter().enumerate().map(|(i, (p, _))| (*p, i)).collect();
        v.sort_by_key(|(p, _)| index[p]);
    };
    order(&mut sound_results, &sounds);
    order(&mut image_results, &images);
    if !QUIET.load(Ordering::Relaxed) {
        eprint!("\r{:60}\r", "");
    }
    let removed: std::collections::HashSet<PathBuf> = assets_plan.removed.iter().map(|r| r.path.clone()).collect();
    for (path, r) in sound_results.iter_mut().chain(&mut image_results) {
        if removed.contains(path) {
            (r.removed, r.replacement, r.after, r.resized) = (true, None, 0, None);
        }
    }

    // Findings, in VPX's order: table and parts, sounds, images, backdrops
    let findings: Vec<&Item> = head
        .iter()
        .chain(sound_results.iter().chain(&image_results).flat_map(|(_, r)| &r.findings))
        .chain(&tail)
        .collect();
    let count = |s| findings.iter().filter(|i| i.severity == s).count();
    let (errors, warnings, infos) = (count(Severity::Error), count(Severity::Warning), count(Severity::Info));
    say!("\n{}", paint(color::HEADING, tr!("Findings of the table (audit as in VPX):", "Meldungen des Tischs (Audit wie in VPX):", "Messages de la table (audit comme dans VPX) :")));
    for item in &findings {
        if item.severity != Severity::Info || args.verbose {
            say!("{}", colored(item));
        }
    }
    if errors + warnings + infos == 0 {
        say!("{}", paint(color::GOOD, ". No issue identified."));
    } else if infos > 0 && !args.verbose {
        say!("{}", paint(color::DIM, tr!("  ... plus {infos} notes (info), shown with -v", "  ... dazu {infos} Hinweise (Info), mit -v anzeigen", "  ... plus {infos} remarques (info), affichées avec -v")));
    }
    let (e, w) = (painted_count(color::ERROR_TAG, errors), painted_count(color::WARNING_TAG, warnings));
    say!("{} {}", paint(color::BOLD, "=>"), tr!("{e} errors, {w} warnings, {infos} notes", "{e} Fehler, {w} Warnungen, {infos} Hinweise", "{e} erreurs, {w} avertissements, {infos} remarques"));

    // What the optimization does about them
    let assets = || sound_results.iter().chain(&image_results).map(|(_, r)| r);
    let in_script = |i: &Item| i.text.starts_with("Script ") || i.text.starts_with("Duplicate declaration");
    let table_fixed = |i: &&Item| table_fixes.applied && !args.no_table_fixes && !i.fix.is_empty() && (!args.script_only || in_script(i));
    let fixed_items: Vec<&Item> =
        assets().filter(|r| r.replacement.is_some() || r.removed).flat_map(|r| &r.findings).chain(head.iter().chain(&tail).filter(table_fixed)).collect();
    let fixed = |s| fixed_items.iter().filter(|f| f.severity == s).count();
    let verb = match args.analyse {
        true => tr!("fixable", "behebbar", "corrigeables"),
        false => tr!("fixed", "behoben", "corrigés"),
    };
    let (fixed_errors, fixed_warnings, fixed_infos) = (fixed(Severity::Error), fixed(Severity::Warning), fixed(Severity::Info));
    say!(
        "{}",
        paint(if fixed_items.is_empty() { color::DIM } else { color::GOOD }, tr!(
            "   {verb} by the optimization: {fixed_errors} errors, {fixed_warnings} warnings, {fixed_infos} notes",
            "   davon durch die Optimierung {verb}: {fixed_errors} Fehler, {fixed_warnings} Warnungen, {fixed_infos} Hinweise", "   dont {verb} par l'optimisation : {fixed_errors} erreurs, {fixed_warnings} avertissements, {fixed_infos} remarques"
        ))
    );
    if errors + warnings + infos > fixed_items.len() {
        let (left_errors, left_warnings) = (errors - fixed_errors, warnings - fixed_warnings);
        let (e, w, i) = (painted_count(color::ERROR_TAG, left_errors), painted_count(color::WARNING_TAG, left_warnings), infos - fixed_infos);
        let why = paint(color::DIM, tr!("(script and parts, to be fixed in the VPX editor)", "(Script und Objekte, nur im VPX-Editor zu beheben)", "(script et objets, à corriger dans l'éditeur VPX)"));
        say!("   {}", tr!("remaining: {e} errors, {w} warnings, {i} notes {why}", "bleiben: {e} Fehler, {w} Warnungen, {i} Hinweise {why}", "restent : {e} erreurs, {w} avertissements, {i} remarques {why}"));
    }
    if let Some(why) = &table_fix_problem {
        say!("   {}", paint(color::ERROR, tr!("Fixes of the table and its parts not applied: {why}", "Korrekturen an Tisch und Objekten nicht angewendet: {why}", "Corrections de la table et des objets non appliquées : {why}")));
    }
    let unfixed_ball = head.iter().any(|i| i.text.contains("'spherical mapping'") && i.fix.is_empty());
    if unfixed_ball && !args.no_table_fixes {
        say!(
            "   {}",
            paint(
                color::DIM,
                tr!(
                    "(the ball's 'spherical mapping' is only changed with --ball-mapping, as it changes how the ball looks)",
                    "(die Kugel-Darstellung 'spherical mapping' wird nur mit --ball-mapping umgestellt, das ändert das Aussehen der Kugel)", "(le 'spherical mapping' de la bille n'est modifié qu'avec --ball-mapping, car cela change l'aspect de la bille)"
                )
            )
        );
    }
    if args.verbose && table_fixes.applied && !args.no_table_fixes {
        let fixes: Vec<_> = head.iter().chain(&tail).filter(|i| !i.fix.is_empty()).collect();
        if !fixes.is_empty() {
            say!("\n{}", paint(color::HEADING, tr!("Fixes of the table and its parts:", "Korrekturen an Tisch und Objekten:", "Corrections de la table et des objets :")));
            for i in fixes {
                say!("  {} {}", paint(color::GOOD_BOLD, "+"), i.text);
            }
        }
    }
    // The changed script lines, in red
    let new_script = table_fixes.replacements.get(Path::new(GAME_DATA)).and_then(|gd| audit::script_of(gd));
    let old_script = file.stream(GAME_DATA).and_then(audit::script_of);
    if let (Some(old_script), Some(new_script)) = (old_script, new_script) {
        let (changes, appended) = audit::script_changes(old_script, new_script);
        if !changes.is_empty() || !appended.is_empty() {
            let heading = match args.analyse {
                true => tr!("Script optimizations (applied when writing):", "Script-Optimierungen (werden beim Schreiben angewendet):", "Optimisations du script (appliquées à l'écriture) :"),
                false => tr!("Script optimizations:", "Script-Optimierungen:", "Optimisations du script :"),
            };
            say!("\n{}", paint(color::HEADING, heading));
            for c in &changes {
                let label = tr!("line {}", "Zeile {}", "ligne {}", c.line);
                say!("  {} {}", paint(color::ERROR_TAG, format!("{label:>11}:")), paint(color::DIM, c.before.trim()));
                say!("  {} {}", paint(color::ERROR_TAG, format!("{:>11} ", "->")), paint(color::ERROR, c.after.trim()));
            }
            if !appended.is_empty() {
                // The names of the appended Subs and Functions
                let names: Vec<&str> = appended
                    .iter()
                    .filter_map(|l| {
                        let l = l.trim();
                        let rest = l.strip_prefix("Function ").or_else(|| l.strip_prefix("Sub "))?;
                        rest.split('(').next()
                    })
                    .collect();
                let text = tr!(
                    "{} lines appended at the end of the script ({})",
                    "{} Zeilen am Ende des Scripts angehängt ({})",
                    "{} lignes ajoutées à la fin du script ({})",
                    appended.len(),
                    names.join(", ")
                );
                say!("  {} {}", paint(color::ERROR_TAG, format!("{:>11} ", "+")), paint(color::ERROR, text));
                if args.verbose {
                    for l in &appended {
                        say!("  {:>11}  {}", "", paint(color::ERROR, l));
                    }
                }
            }
        }
    }
    let not_converted: Vec<_> = assets().filter(|r| !r.findings.is_empty() && r.replacement.is_none() && !r.removed && !r.note.is_empty()).collect();
    if !not_converted.is_empty() {
        say!("\n{}", paint(color::HEADING, tr!("Not converted:", "Nicht umgewandelt:", "Non converti :")));
        for r in not_converted {
            say!("  {}: {}", paint(color::WARNING_TAG, &r.name), paint(color::WARNING, &r.note));
        }
    }
    if args.verbose {
        say!("\n{}", paint(color::HEADING, tr!("Conversions:", "Umwandlungen:", "Conversions :")));
        for r in assets().filter(|r| r.replacement.is_some()) {
            say!("  {}: {} ({} -> {})", paint(color::NAME, &r.name), r.note, mb(r.before), paint(color::GOOD, mb(r.after)));
        }
    }

    if unreadable {
        say!("\n{}", paint(color::WARNING, tr!("Nothing removed or merged: the table's script cannot be read.", "Nichts entfernt oder zusammengeführt: das Script des Tischs ist nicht lesbar.", "Rien retiré ni fusionné : le script de la table est illisible.")));
    }
    if args.remove_unused || args.merge_duplicates {
        let bytes: usize = assets_plan.removed.iter().map(|r| r.bytes).sum();
        say!("\n{}", paint(color::HEADING, tr!("Unused and duplicate assets: {} ({})", "Unbenutzte und doppelte Assets: {} ({})", "Assets inutilisés et en double : {} ({})", assets_plan.removed.len(), mb(bytes))));
        for r in &assets_plan.removed {
            let kind = if r.sound { tr!("sound", "Sound", "son") } else { tr!("image", "Bild", "image") };
            let why = match &r.into {
                Some(into) => tr!("same as '{into}'", "gleich wie '{into}'", "identique à '{into}'"),
                None => tr!("unused", "unbenutzt", "inutilisé"),
            };
            say!("  - {kind} '{}': {why} ({})", paint(color::NAME, &r.name), mb(r.bytes));
        }
    }
    let resized: Vec<&AssetResult> = assets().filter(|r| r.resized.is_some()).collect();
    if !resized.is_empty() {
        say!("\n{}", paint(color::HEADING, tr!("Scaled down images:", "Verkleinerte Bilder:", "Images réduites :")));
        for r in &resized {
            say!("  {}: {} ({} -> {})", paint(color::NAME, &r.name), r.note, mb(r.before), mb(r.after));
        }
    }

    // Sizes
    let mut replacements = table_fixes.replacements.clone();
    for (path, r) in sound_results.iter().chain(&image_results) {
        if let Some(stream) = &r.replacement {
            replacements.insert(path.clone(), stream.clone());
        }
    }
    let heading = match args.analyse {
        true => tr!("Sizes before -> after the optimization (computed):", "Größen vorher -> nach der Optimierung (berechnet):", "Tailles avant -> après l'optimisation (calculées) :"),
        false => tr!("Sizes before -> after the optimization:", "Größen vorher -> nach der Optimierung:", "Tailles avant -> après l'optimisation :"),
    };
    say!("\n{}", paint(color::HEADING, heading));
    for (title, results) in [(tr!("Sounds", "Sounds", "Sons"), &sound_results), (tr!("Images", "Bilder", "Images"), &image_results)] {
        let before: usize = results.iter().map(|(_, r)| r.before).sum();
        let after: usize = results.iter().map(|(_, r)| r.after).sum();
        let converted = results.iter().filter(|(_, r)| r.replacement.is_some()).count();
        say!(
            "  {} {:>9} -> {}{}   {}",
            paint(color::BOLD, format!("{title:11}")),
            mb(before),
            paint(if after < before { color::GOOD_BOLD } else { color::BOLD }, format!("{:>9}", mb(after))),
            percent(before, after),
            paint(color::DIM, tr!("({converted} of {} converted)", "({converted} von {} umgewandelt)", "({converted} sur {} convertis)", results.len()))
        );
    }
    let file_before = std::fs::metadata(&args.table)?.len() as usize;
    let added = &table_fixes.added;
    let changed = !replacements.is_empty() || !added.is_empty() || !removed.is_empty();
    let file_after = if !changed {
        file_before
    } else if args.analyse {
        file.to_bytes(&replacements, added, &removed)?.len()
    } else {
        file.write(&output, &replacements, added, &removed)?
    };
    say!(
        "  {} {:>9} -> {}{}",
        paint(color::BOLD, format!("{:11}", tr!("VPX file", "VPX-Datei", "Fichier VPX"))),
        mb(file_before),
        paint(if file_after < file_before { color::GOOD_BOLD } else { color::BOLD }, format!("{:>9}", mb(file_after))),
        percent(file_before, file_after)
    );

    if args.analyse {
        say!("\n{}", paint(color::NOTE, tr!("Analysis only (-a): nothing written.", "Nur Analyse (-a): nichts geschrieben.", "Analyse seule (-a) : rien n'a été écrit.")));
    } else if !changed {
        say!("\n{}", paint(color::NOTE, tr!("Nothing to optimize in the table.", "Im Tisch nichts zu optimieren.", "Rien à optimiser dans la table.")));
    } else if args.backup {
        swap_names(&args.table, &old, &output)?;
        say!("\n{} {}", paint(color::GOOD_BOLD, tr!("Original renamed:", "Original umbenannt:", "Original renommé :")), paint(color::NAME, old.display()));
        say!("{} {}", paint(color::GOOD_BOLD, tr!("Written:", "Geschrieben:", "Écrit :")), paint(color::NAME, args.table.display()));
    } else {
        say!("\n{} {}", paint(color::GOOD_BOLD, tr!("Written:", "Geschrieben:", "Écrit :")), paint(color::NAME, output.display()));
    }
    let written = (!args.analyse && changed).then(|| if args.backup { args.table.clone() } else { output.clone() });
    // The table is done: a backglass that fails is reported, not an error of the table
    let backglass = process_backglass(args, &output, &old, changed).unwrap_or_else(|e| {
        say!("  {}", paint(color::ERROR, format!("directb2s: {e:#}")));
        json!({ "error": format!("{e:#}") })
    });

    let sizes = |results: &[(PathBuf, AssetResult)]| {
        json!({
            "before": results.iter().map(|(_, r)| r.before).sum::<usize>(),
            "after": results.iter().map(|(_, r)| r.after).sum::<usize>(),
            "count": results.len(),
            "converted": results.iter().filter(|(_, r)| r.replacement.is_some()).count(),
        })
    };
    let severity = |s| match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
    };
    Ok(json!({
        "table": args.table,
        "status": "ok",
        "format_version": version,
        "written": written,
        "findings": findings.iter().map(|i| json!({
            "severity": severity(i.severity),
            "text": i.text,
            "fixable": fixed_items.iter().any(|f| std::ptr::eq(*f, *i)),
        })).collect::<Vec<_>>(),
        "counts": { "errors": errors, "warnings": warnings, "notes": infos, "fixed_errors": fixed_errors, "fixed_warnings": fixed_warnings, "fixed_notes": fixed_infos },
        "sizes": { "sounds": sizes(&sound_results), "images": sizes(&image_results), "file": { "before": file_before, "after": file_after } },
        "removed": assets_plan.removed.iter().map(|r| json!({ "kind": if r.sound { "sound" } else { "image" }, "name": r.name, "bytes": r.bytes, "merged_into": r.into })).collect::<Vec<_>>(),
        "resized": image_results.iter().filter_map(|(_, r)| r.resized.map(|(from, to)| json!({ "name": r.name, "from": [from.0, from.1], "to": [to.0, to.1] }))).collect::<Vec<_>>(),
        "directb2s": backglass,
        "table_fix_problem": table_fix_problem,
    }))
}
