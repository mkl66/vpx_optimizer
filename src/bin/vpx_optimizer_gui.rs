//! Graphical front end of VPX Optimizer. Three tabs:
//! - single tables: pick tables and options, run `vpx_optimizer` on each and show its output,
//! - analysis: the function of VPX-Ersparnis.ps1 (analyse a folder, results in `analyze.csv` there),
//! - optimization: the function of VPX-Optimieren.ps1 (optimize the tables above a saving threshold).
//!
//! The optimizer itself stays the command line program next to this one.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[path = "../gui/batch.rs"]
mod batch;
#[path = "../gui/metal.rs"]
mod metal;
#[path = "../gui/table.rs"]
mod table;
#[path = "../gui/theme.rs"]
mod theme;

use table::Cell;
use batch::{AnalyseJob, Lang, Msg, OptRow, OptimizeJob, Row, ScriptFix, ScriptJob, tr};
use eframe::egui;
use eframe::egui::RichText;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

/// The limits offered for '--max-texture'
const TEXTURE_SIZES: [u32; 4] = [1024, 2048, 4096, 8192];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Tables,
    Analyse,
    Optimize,
}

struct App {
    lang: Lang,
    look: theme::Look,
    tab: Tab,
    // options shared by all tabs
    no_sounds: bool,
    no_images: bool,
    mono_only: bool,
    force_images: bool,
    no_table_fixes: bool,
    ball_mapping: bool,
    remove_unused: bool,
    merge_duplicates: bool,
    limit_texture: bool,
    max_texture: u32,
    directb2s: bool,
    // single tables
    tables: Vec<PathBuf>,
    analyse_only: bool,
    backup: bool,
    verbose: bool,
    log: String,
    /// The folder of the analysis and the optimization
    path: String,
    // analysis
    a_recurse: bool,
    /// Ignore the folders stored in analyze.csv
    any_path: bool,
    a_include_optimized: bool,
    rows: Vec<Row>,
    rows_for: String,
    // optimization
    o_recurse: bool,
    o_threshold: String,
    o_backup: bool,
    o_scripts: bool,
    opt_rows: Vec<OptRow>,
    // run state
    status: String,
    progress: String,
    table_no: (usize, usize),
    running: bool,
    stop: Arc<AtomicBool>,
    rx: Option<Receiver<Msg>>,
    saved_config: String,
    logo: Option<egui::TextureHandle>,
    metal: Option<metal::Metal>,
}

fn config_file() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.map(|b| b.join("vpx_optimizer").join("gui.ini"))
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let default_lang = match std::env::var("LANG").unwrap_or_default().to_lowercase() {
            l if l.starts_with("de") => Lang::German,
            l if l.starts_with("fr") => Lang::French,
            l if l.starts_with("en") => Lang::English,
            _ if cfg!(windows) => Lang::German,
            _ => Lang::English,
        };
        let mut app = Self {
            lang: default_lang,
            look: theme::Look::Dark,
            tab: Tab::Tables,
            no_sounds: false,
            no_images: false,
            mono_only: false,
            force_images: false,
            no_table_fixes: false,
            ball_mapping: false,
            remove_unused: false,
            merge_duplicates: false,
            limit_texture: false,
            max_texture: 4096,
            directb2s: false,
            tables: Vec::new(),
            analyse_only: false,
            backup: false,
            verbose: false,
            log: String::new(),
            path: String::new(),
            a_recurse: false,
            any_path: false,
            a_include_optimized: false,
            rows: Vec::new(),
            rows_for: String::new(),
            o_recurse: false,
            o_threshold: "20".into(),
            o_backup: false,
            o_scripts: false,
            opt_rows: Vec::new(),
            status: String::new(),
            progress: String::new(),
            table_no: (0, 0),
            running: false,
            stop: Arc::new(AtomicBool::new(false)),
            rx: None,
            saved_config: String::new(),
            logo: None,
            metal: None,
        };
        if let Some(text) = config_file().and_then(|f| std::fs::read_to_string(f).ok()) {
            app.apply_config(&text);
        }
        theme::apply(ctx, app.look);
        app.saved_config = app.config_text();
        app
    }

    /// What the program remembers: language, the last paths and the settings of the analysis / optimization
    fn config_text(&self) -> String {
        let b = |v: bool| if v { "1" } else { "0" };
        let lang = match self.lang {
            Lang::English => "en",
            Lang::German => "de",
            Lang::French => "fr",
        };
        let tab = match self.tab {
            Tab::Tables => 0,
            Tab::Analyse => 1,
            Tab::Optimize => 2,
        };
        [
            format!("lang={lang}"),
            format!("look={}", self.look.code()),
            format!("tab={tab}"),
            format!("path={}", self.path),
            format!("analyse_recurse={}", b(self.a_recurse)),
            format!("any_path={}", b(self.any_path)),
            format!("analyse_include_optimized={}", b(self.a_include_optimized)),
            format!("optimize_recurse={}", b(self.o_recurse)),
            format!("threshold_mb={}", self.o_threshold),
            format!("optimize_backup={}", b(self.o_backup)),
            format!("optimize_scripts={}", b(self.o_scripts)),
            format!("no_sounds={}", b(self.no_sounds)),
            format!("no_images={}", b(self.no_images)),
            format!("mono_only={}", b(self.mono_only)),
            format!("force_images={}", b(self.force_images)),
            format!("no_table_fixes={}", b(self.no_table_fixes)),
            format!("ball_mapping={}", b(self.ball_mapping)),
            format!("remove_unused={}", b(self.remove_unused)),
            format!("merge_duplicates={}", b(self.merge_duplicates)),
            format!("limit_texture={}", b(self.limit_texture)),
            format!("max_texture={}", self.max_texture),
            format!("directb2s={}", b(self.directb2s)),
            String::new(),
        ]
        .join("\n")
    }

    fn apply_config(&mut self, text: &str) {
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let on = v == "1";
            match k {
                "lang" => {
                    self.lang = match v {
                        "de" => Lang::German,
                        "fr" => Lang::French,
                        _ => Lang::English,
                    }
                }
                "look" => self.look = theme::Look::from_code(v).unwrap_or(self.look),
                "tab" => {
                    self.tab = match v {
                        "1" => Tab::Analyse,
                        "2" => Tab::Optimize,
                        _ => Tab::Tables,
                    }
                }
                "path" => self.path = v.into(),
                // Up to 1.0.0 analysis and optimization had their own folder
                "analyse_path" | "optimize_path" if self.path.is_empty() => self.path = v.into(),
                "analyse_recurse" => self.a_recurse = on,
                "any_path" => self.any_path = on,
                "analyse_include_optimized" => self.a_include_optimized = on,
                "optimize_recurse" => self.o_recurse = on,
                "threshold_mb" => self.o_threshold = v.into(),
                "optimize_backup" => self.o_backup = on,
                "optimize_scripts" => self.o_scripts = on,
                "no_sounds" => self.no_sounds = on,
                "no_images" => self.no_images = on,
                "mono_only" => self.mono_only = on,
                "force_images" => self.force_images = on,
                "no_table_fixes" => self.no_table_fixes = on,
                "ball_mapping" => self.ball_mapping = on,
                "remove_unused" => self.remove_unused = on,
                "merge_duplicates" => self.merge_duplicates = on,
                "limit_texture" => self.limit_texture = on,
                "max_texture" => self.max_texture = v.parse().ok().filter(|n| TEXTURE_SIZES.contains(n)).unwrap_or(4096),
                "directb2s" => self.directb2s = on,
                _ => {}
            }
        }
    }

    fn save_config(&mut self) {
        let text = self.config_text();
        if text != self.saved_config {
            if let Some(f) = config_file() {
                if let Some(dir) = f.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(f, &text);
            }
            self.saved_config = text;
        }
    }

    fn t(&self, en: &'static str, de: &'static str, fr: &'static str) -> &'static str {
        tr(self.lang, en, de, fr)
    }

    fn comma(&self) -> bool {
        self.lang != Lang::English
    }

    fn size(&self, bytes: Option<f64>) -> String {
        let Some(v) = bytes else { return "-".into() };
        let (a, sign) = (v.abs(), if v < 0.0 { "-" } else { "" });
        let text = if a >= 1073741824.0 {
            format!("{sign}{:.2} GB", a / 1073741824.0)
        } else if a >= 1048576.0 {
            format!("{sign}{:.1} MB", a / 1048576.0)
        } else {
            format!("{sign}{:.0} KB", a / 1024.0)
        };
        if self.comma() { text.replace('.', ",") } else { text }
    }

    fn add(&mut self, path: PathBuf) {
        let is_vpx = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vpx"));
        if is_vpx && !self.tables.contains(&path) {
            self.tables.push(path);
        }
    }

    /// The options every tab passes to the optimizer
    fn common_args(&self) -> Vec<String> {
        [
            (self.no_sounds, "--no-sounds"),
            (self.no_images, "--no-images"),
            (self.mono_only, "--mono-only"),
            (self.force_images, "--force-images"),
            (self.no_table_fixes, "--no-table-fixes"),
            (self.ball_mapping, "--ball-mapping"),
            (self.remove_unused, "--remove-unused"),
            (self.merge_duplicates, "--merge-duplicates"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, f)| f.to_string())
        .chain(self.limit_texture.then(|| format!("--max-texture={}", self.max_texture)))
        .collect()
    }

    /// The options of the analysis and of a run that writes
    fn write_args(&self) -> Vec<String> {
        let mut args = self.common_args();
        if self.directb2s {
            args.push("--directb2s".into());
        }
        args
    }

    fn begin(&mut self) -> (Sender<Msg>, Arc<AtomicBool>) {
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.running = true;
        self.status.clear();
        self.progress.clear();
        self.table_no = (0, 0);
        self.stop.store(false, Ordering::Relaxed);
        (tx, self.stop.clone())
    }

    fn start_tables(&mut self) {
        self.log.clear();
        let mut args = vec!["--no-color".to_string()];
        args.extend(self.write_args());
        for (on, f) in [(self.analyse_only, "-a"), (self.backup && !self.analyse_only, "-b"), (self.verbose, "-v")] {
            if on {
                args.push(f.into());
            }
        }
        match self.lang {
            Lang::English => {}
            Lang::German => args.push("-g".into()),
            Lang::French => args.push("-f".into()),
        }
        let tables = self.tables.clone();
        let (tx, stop) = self.begin();
        std::thread::spawn(move || worker(tables, args, stop, tx));
    }

    fn start_analyse(&mut self) {
        let job = AnalyseJob {
            any_path: self.any_path,
            exe: optimizer_path(),
            dir: PathBuf::from(self.path.trim()),
            recurse: self.a_recurse,
            include_optimized: self.a_include_optimized,
            extra: self.write_args(),
            comma: self.comma(),
            lang: self.lang,
        };
        let (tx, stop) = self.begin();
        std::thread::spawn(move || batch::analyse(job, stop, tx));
    }

    fn start_script_fix(&mut self, fix: ScriptFix) {
        let job = ScriptJob { any_path: self.any_path, fix, exe: optimizer_path(), dir: PathBuf::from(self.path.trim()), recurse: self.a_recurse, comma: self.comma(), lang: self.lang };
        let (tx, stop) = self.begin();
        std::thread::spawn(move || batch::fix_scripts(job, stop, tx));
    }

    fn start_optimize(&mut self) {
        let threshold = self.o_threshold.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0).max(0.0);
        let job = OptimizeJob {
            any_path: self.any_path,
            exe: optimizer_path(),
            dir: PathBuf::from(self.path.trim()),
            recurse: self.o_recurse,
            threshold_mb: threshold,
            backup: self.o_backup,
            scripts: self.o_scripts,
            extra: self.write_args(),
            comma: self.comma(),
            lang: self.lang,
        };
        self.opt_rows.clear();
        let (tx, stop) = self.begin();
        std::thread::spawn(move || batch::optimize(job, stop, tx));
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        let mut finished = false;
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Line(l) => {
                    self.log.push_str(&l);
                    self.log.push('\n');
                }
                Msg::Progress(p) => self.progress = p,
                Msg::Status(s) => self.status = s,
                Msg::Table(n, m) => self.table_no = (n, m),
                Msg::Rows(r) => self.rows = r,
                Msg::OptRows(r) => self.opt_rows = r,
                Msg::Finished => finished = true,
            }
        }
        if finished {
            self.running = false;
            self.progress.clear();
            self.rx = None;
        }
    }

    fn pick_folder(&self, current: &str) -> Option<String> {
        let mut dialog = rfd::FileDialog::new();
        if !current.trim().is_empty() && Path::new(current.trim()).is_dir() {
            dialog = dialog.set_directory(current.trim());
        }
        dialog.pick_folder().map(|p| p.display().to_string())
    }

    fn option_boxes(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        egui::ScrollArea::vertical().id_salt("options").max_height((ui.ctx().content_rect().height() * 0.42).max(90.0)).auto_shrink([false, true]).show(ui, |ui| {
        ui.add_enabled_ui(!self.running, |ui| {
            ui.checkbox(&mut self.no_sounds, tr(l, "Leave sounds alone", "Sounds nicht anfassen", "Ne pas toucher aux sons"));
            ui.checkbox(&mut self.no_images, tr(l, "Leave images alone", "Bilder nicht anfassen", "Ne pas toucher aux images"));
            ui.checkbox(&mut self.mono_only, tr(l, "Sounds: only fix the mono error", "Sounds: nur den Mono-Fehler beheben", "Sons : corriger seulement l'erreur mono"));
            ui.checkbox(&mut self.force_images, tr(l, "Convert images even if not smaller", "Bilder auch umwandeln, wenn nicht kleiner", "Convertir les images même si plus grandes"));
            ui.checkbox(&mut self.no_table_fixes, tr(l, "No fixes of the table and its parts", "Keine Korrekturen an Tisch und Objekten", "Pas de corrections de la table et des objets"));
            ui.checkbox(&mut self.ball_mapping, tr(l, "Also turn off the ball's spherical mapping (changes its look)", "Auch 'spherical mapping' der Kugel abschalten (ändert das Aussehen)", "Désactiver aussi le 'spherical mapping' de la bille (change l'aspect)"));
            ui.checkbox(&mut self.remove_unused, tr(l, "Remove unused sounds and images", "Unbenutzte Sounds und Bilder entfernen", "Retirer les sons et images inutilisés"))
                .on_hover_text(tr(l, "Keeps everything the parts or the script name, also names the script puts together. Test the table afterwards.", "Behält alles, was Objekte oder Script nennen, auch im Script zusammengesetzte Namen. Den Tisch danach testen.", "Garde tout ce que les objets ou le script nomment, aussi les noms composés par le script. Tester la table ensuite."));
            ui.checkbox(&mut self.merge_duplicates, tr(l, "Merge duplicate sounds and images", "Doppelte Sounds und Bilder zusammenführen", "Fusionner les sons et images en double"));
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.limit_texture, tr(l, "Scale down images larger than", "Bilder verkleinern, die größer sind als", "Réduire les images plus grandes que"));
                ui.add_enabled_ui(self.limit_texture, |ui| {
                    egui::ComboBox::from_id_salt("max_texture").selected_text(format!("{} px", self.max_texture)).show_ui(ui, |ui| {
                        for size in TEXTURE_SIZES {
                            ui.selectable_value(&mut self.max_texture, size, format!("{size} px"));
                        }
                    });
                });
            });
            ui.checkbox(&mut self.directb2s, tr(l, "Also compress the backglass (.directb2s)", "Auch das Backglass (.directb2s) komprimieren", "Compresser aussi le backglass (.directb2s)"));
        });
        });
    }

    fn run_bar(&mut self, ui: &mut egui::Ui, label: &str, can_start: bool, start: fn(&mut App)) {
        ui.horizontal(|ui| {
            if self.running {
                if theme::action_button(ui, true, self.t("Stop", "Abbrechen", "Arrêter")) {
                    self.stop.store(true, Ordering::Relaxed);
                }
                ui.spinner();
                ui.label(RichText::new(&self.status).strong().color(theme::yellow()));
                ui.label(RichText::new(&self.progress).color(theme::gray()));
            } else {
                if theme::action_button(ui, can_start, label) {
                    start(self);
                }
                if self.tab == Tab::Analyse {
                    let hint = self.t(
                        "Comments out 'NVOffset' in the script of all tables of the folder. The originals are kept as '(old).vpx'.",
                        "Kommentiert 'NVOffset' im Script aller Tische des Verzeichnisses aus. Die Originale bleiben als '(old).vpx' erhalten.",
                        "Met 'NVOffset' en commentaire dans le script de toutes les tables du dossier. Les originaux restent en '(old).vpx'.",
                    );
                    if theme::hinted_action_button(ui, can_start, "NVOffset remove", hint) {
                        self.start_script_fix(ScriptFix::NvOffset);
                    }
                    let hint = self.t(
                        "Writes the .vbs files of the folder into their tables and deletes them. The originals are kept as '(old).vpx'.",
                        "Übernimmt die .vbs-Dateien des Verzeichnisses in ihre Tische und löscht sie. Die Originale bleiben als '(old).vpx' erhalten.",
                        "Intègre les fichiers .vbs du dossier dans leurs tables et les supprime. Les originaux restent en '(old).vpx'.",
                    );
                    if theme::hinted_action_button(ui, can_start, "VBS embed", hint) {
                        self.start_script_fix(ScriptFix::Vbs);
                    }
                }
                ui.label(RichText::new(&self.status).color(theme::yellow()));
            }
        });
        let (n, m) = self.table_no;
        if self.running && m > 0 {
            // The tables finished before the current one
            let done = (n - 1) as f32 / m as f32;
            ui.add(egui::ProgressBar::new(done).fill(theme::teal()).text(RichText::new(format!("{n}/{m}")).strong().color(egui::Color32::BLACK)));
        }
    }

    fn folder_row(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(l, "Folder:", "Verzeichnis:", "Dossier :")).strong().color(theme::yellow()));
            let running = self.running;
            let width = (ui.available_width() - 110.0).max(100.0);
            ui.add_enabled(!running, egui::TextEdit::singleline(&mut self.path).desired_width(width));
            if theme::folder_button(ui, !running, tr(l, "Browse ...", "Wählen ...", "Parcourir ...")) {
                if let Some(p) = self.pick_folder(&self.path) {
                    self.path = p;
                }
            }
        });
    }

    fn tables_tab(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!self.running, |ui| {
                if theme::button(ui, true, tr(l, "Add tables ...", "Tische hinzufügen ...", "Ajouter des tables ...")) {
                    if let Some(files) = rfd::FileDialog::new().add_filter("VPX", &["vpx"]).pick_files() {
                        for f in files {
                            self.add(f);
                        }
                    }
                }
                if theme::button(ui, true, tr(l, "Clear list", "Liste leeren", "Vider la liste")) {
                    self.tables.clear();
                }
            });
            ui.label(tr(l, "(or drop .vpx files here)", "(oder .vpx-Dateien hierher ziehen)", "(ou déposer des fichiers .vpx ici)"));
        });
        let mut remove = None;
        egui::ScrollArea::vertical().id_salt("tables").max_height(110.0).auto_shrink([false, true]).show(ui, |ui| {
            if self.tables.is_empty() {
                ui.weak(tr(l, "No tables selected", "Keine Tische ausgewählt", "Aucune table sélectionnée"));
            }
            for (i, t) in self.tables.iter().enumerate() {
                ui.horizontal(|ui| {
                    if theme::button(ui, !self.running, "x") {
                        remove = Some(i);
                    }
                    ui.label(t.display().to_string());
                });
            }
        });
        if let Some(i) = remove {
            self.tables.remove(i);
        }
        theme::card(ui, theme::pink(), |ui| {
        ui.add_enabled_ui(!self.running, |ui| {
            ui.checkbox(&mut self.analyse_only, tr(l, "Analysis only (write nothing)", "Nur analysieren (nichts schreiben)", "Analyse seule (ne rien écrire)"));
            ui.add_enabled(
                !self.analyse_only,
                egui::Checkbox::new(&mut self.backup, tr(l, "Keep the original as '(old).vpx', optimized table gets the original name", "Original als '(old).vpx' behalten, optimierter Tisch bekommt den Originalnamen", "Garder l'original en '(old).vpx', la table optimisée prend son nom")),
            );
            ui.checkbox(&mut self.verbose, tr(l, "Verbose output (notes and every conversion)", "Ausführliche Ausgabe (Hinweise und jede Umwandlung)", "Sortie détaillée (remarques et chaque conversion)"));
        });
        self.option_boxes(ui);
        });
        let label = if self.analyse_only { self.t("Analyse", "Analysieren", "Analyser") } else { self.t("Optimize", "Optimieren", "Optimiser") };
        let can = !self.tables.is_empty();
        self.run_bar(ui, label, can, App::start_tables);
        if !self.running && !self.log.is_empty() && theme::button(ui, true, self.t("Copy output", "Ausgabe kopieren", "Copier la sortie")) {
            ui.ctx().copy_text(self.log.clone());
        }
        egui::ScrollArea::both().id_salt("log").stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for line in self.log.lines() {
                ui.add(egui::Label::new(RichText::new(line).monospace().color(log_color(line))).wrap_mode(egui::TextWrapMode::Extend));
            }
        });
    }

    fn any_path_box(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        ui.checkbox(&mut self.any_path, tr(l, "Do not check the path of the tables (analyze.csv from another computer)", "Pfad der Tische nicht prüfen (analyze.csv von einem anderen Rechner)", "Ne pas vérifier le chemin des tables (analyze.csv d'un autre ordinateur)"))
            .on_hover_text(tr(l, "Tables are recognized by their name below the chosen folder, so analyses made under Windows also count under Linux. Turn it on on both computers.", "Die Tische werden am Namen unterhalb des gewählten Verzeichnisses erkannt, so gelten Analysen aus Windows auch unter Linux. Auf beiden Rechnern einschalten.", "Les tables sont reconnues par leur nom sous le dossier choisi : les analyses faites sous Windows valent aussi sous Linux. À activer sur les deux ordinateurs."));
    }

    fn analyse_tab(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        theme::card(ui, theme::cyan(), |ui| {
        ui.add_enabled_ui(!self.running, |ui| {
            ui.checkbox(&mut self.a_recurse, tr(l, "Include subfolders", "Unterverzeichnisse einbeziehen", "Inclure les sous-dossiers"));
            self.any_path_box(ui);
            ui.checkbox(&mut self.a_include_optimized, tr(l, "Also analyse '(old)' and '(optimized)' files", "Auch '(old)'- und '(optimized)'-Dateien analysieren", "Analyser aussi les fichiers '(old)' et '(optimized)'"));
        });
        ui.collapsing(tr(l, "More options", "Weitere Optionen", "Autres options"), |ui| self.option_boxes(ui));
        ui.weak(tr(
            l,
            "The results are kept in analyze.csv in this folder; tables that are already analysed and unchanged are skipped.",
            "Die Ergebnisse stehen in analyze.csv in diesem Verzeichnis; bereits analysierte, unveränderte Tische werden übersprungen.",
            "Les résultats sont dans analyze.csv dans ce dossier ; les tables déjà analysées et inchangées sont ignorées.",
        ));
        });
        let can = Path::new(self.path.trim()).is_dir();
        self.run_bar(ui, self.t("Analyse", "Analysieren", "Analyser"), can, App::start_analyse);
        ui.separator();

        if !self.rows.is_empty() {
            let sums = batch::sums(&self.rows);
            let failed = self.rows.iter().filter(|r| r.status.starts_with("Fehler")).count();
            // (size, saved) of the tables and of the backglasses that get smaller
            let both = [Some((sums.table_size, sums.table_saved)), sums.backglass.map(|b| (b.1, b.2))];
            let counts = [sums.tables, sums.backglass.map_or(0, |b| b.0)];
            let sizes = |value: fn((f64, f64)) -> f64| both.map(|sums| self.size(sums.map(value)));
            let percent = both.map(|sums| match sums {
                Some((old, saved)) if old > 0.0 => {
                    let text = format!("{:.1} %", 100.0 * saved / old);
                    if self.comma() { text.replace('.', ",") } else { text }
                }
                _ => "-".into(),
            });
            let chip = |ui: &mut egui::Ui, caption: &str, values: &[String; 2], color| theme::stacked_chip(ui, caption, None, [&values[0], &values[1]], color);
            ui.horizontal_top(|ui| {
                let names = [format!("{}:", self.t("Tables", "Tische", "Tables")), self.t("Backglasses:", "Backglasses:", "Backglass :").to_string()];
                theme::stacked_chip(ui, "", Some([&names[0], &names[1]]), [&counts[0].to_string(), &counts[1].to_string()], theme::teal());
                chip(ui, self.t("Size", "Größe", "Taille"), &sizes(|s| s.0), theme::cyan());
                chip(ui, self.t("Optimized", "Optimiert", "Optimisé"), &sizes(|s| s.0 - s.1), theme::pink());
                chip(ui, self.t("Saved", "Eingespart", "Économie"), &sizes(|s| s.1), theme::green());
                chip(ui, "%", &percent, theme::yellow());
                if failed > 0 {
                    theme::chip(ui, self.t("Errors", "Fehler", "Erreurs"), &failed.to_string(), theme::red());
                }
            });
        }
        let assets_hint = self.t("Size of the unused and duplicate sounds and images (part of the saving)", "Größe der unbenutzten und doppelten Sounds und Bilder (Teil der Ersparnis)", "Taille des sons et images inutilisés et en double (inclus dans l'économie)");
        let backglass_hint = self.t("Saved by compressing the .directb2s (part of the saving)", "Durch Komprimieren der .directb2s eingespart (Teil der Ersparnis)", "Économie sur le .directb2s compressé (inclus dans l'économie)");
        let headers = [
            (self.t("Table", "Tisch", "Table"), ""),
            (self.t("Date", "Datum", "Date"), ""),
            (self.t("Size", "Größe", "Taille"), ""),
            (self.t("New size", "Neue Größe", "Nouvelle taille"), ""),
            (self.t("Saved", "Eingespart", "Économie"), ""),
            ("%", ""),
            ("Assets", assets_hint),
            ("Backglass", backglass_hint),
            ("Status", ""),
            ("NVOffset", ""),
            ("VBS", ""),
        ];
        let mark = |text: &str| Cell::left(text, if text.starts_with("Fehler") { theme::red() } else { theme::green() });
        let rows: Vec<Vec<Cell>> = self
            .rows
            .iter()
            .map(|r| {
                let color = theme::saving_color(r.saved.unwrap_or(0.0));
                let percent = match (r.saved, r.old) {
                    (Some(s), Some(o)) if o > 0.0 => {
                        let pct = format!("{:.1} %", 100.0 * s / o);
                        Cell::bar((s / o) as f32, if self.comma() { pct.replace('.', ",") } else { pct }, color)
                    }
                    _ => Cell::left("-", theme::gray()),
                };
                vec![
                    Cell::left(&r.name, theme::strong()),
                    Cell::left(r.stamp.format("%d.%m.%Y %H:%M").to_string(), theme::gray()),
                    Cell::right(self.size(r.old), theme::cyan()),
                    Cell::right(self.size(r.new), theme::pink()),
                    Cell::right(self.size(r.saved), color),
                    percent,
                    Cell::right(self.size(r.assets), theme::saving_color(r.assets.unwrap_or(0.0))),
                    Cell::right(self.size(r.backglass), theme::saving_color(r.backglass.unwrap_or(0.0))),
                    Cell::left(&r.status, if r.status == "OK" { theme::green() } else { theme::red() }),
                    mark(&r.nvoffset),
                    mark(&r.vbs),
                ]
            })
            .collect();
        table::show(ui, "rows", &headers, theme::teal(), &rows);
    }

    fn optimize_tab(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        theme::card(ui, theme::orange(), |ui| {
        ui.add_enabled_ui(!self.running, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr(l, "Optimize tables that save more than", "Tische optimieren, die mehr einsparen als", "Optimiser les tables qui économisent plus de"));
                ui.add(egui::TextEdit::singleline(&mut self.o_threshold).desired_width(50.0));
                ui.label("MB");
            });
            ui.checkbox(&mut self.o_recurse, tr(l, "Include subfolders", "Unterverzeichnisse einbeziehen", "Inclure les sous-dossiers"));
            self.any_path_box(ui);
            ui.add_enabled_ui(!self.no_table_fixes, |ui| {
                ui.checkbox(&mut self.o_scripts, tr(l, "Optimize the script also below the threshold", "Script auch unterhalb der Schwelle optimieren", "Optimiser le script aussi sous le seuil"))
                    .on_hover_text(tr(l, "Of the tables not above the threshold only the script is changed; sounds, images and parts stay as they are.", "Bei Tischen unterhalb der Schwelle wird nur das Script geändert; Sounds, Bilder und Objekte bleiben unverändert.", "Pour les tables sous le seuil, seul le script est modifié ; sons, images et objets restent inchangés."));
            });
            theme::toggle(
                ui,
                &mut self.o_backup,
                tr(l, "No backup", "Kein Backup", "Pas de sauvegarde"),
                tr(l, "Keep the original as '(old).vpx'", "Original als '(old).vpx' behalten", "Garder l'original en '(old).vpx'"),
                tr(
                    l,
                    "Off: the optimized table is written next to the original as '(optimized).vpx'. On: the original becomes '(old).vpx' and the optimized table gets the original name.",
                    "Aus: der optimierte Tisch wird als '(optimized).vpx' neben das Original geschrieben. An: das Original wird zu '(old).vpx', der optimierte Tisch bekommt den Originalnamen.",
                    "Désactivé : la table optimisée est écrite à côté de l'original en '(optimized).vpx'. Activé : l'original devient '(old).vpx' et la table optimisée prend son nom.",
                ),
            );
        });
        ui.collapsing(tr(l, "More options", "Weitere Optionen", "Autres options"), |ui| self.option_boxes(ui));
        ui.weak(tr(
            l,
            "New and changed tables are analysed first; the results are kept in analyze.csv of the folder.",
            "Neue und geänderte Tische werden zuerst analysiert; die Ergebnisse stehen in analyze.csv des Verzeichnisses.",
            "Les tables nouvelles et modifiées sont d'abord analysées ; les résultats sont dans analyze.csv du dossier.",
        ));
        });
        let can = Path::new(self.path.trim()).is_dir();
        self.run_bar(ui, self.t("Optimize", "Optimieren", "Optimiser"), can, App::start_optimize);
        ui.separator();

        let done: Vec<&OptRow> = self.opt_rows.iter().filter(|r| r.ok).collect();
        if !self.opt_rows.is_empty() {
            let saved: f64 = done.iter().map(|r| r.before.unwrap_or(0.0) - r.after.unwrap_or(0.0)).sum();
            let skipped = self.t("skipped", "übersprungen", "ignorée");
            let expected: f64 = self.opt_rows.iter().filter(|r| !r.status.starts_with(skipped)).map(|r| r.expected).sum();
            ui.horizontal_wrapped(|ui| {
                theme::chip(ui, self.t("Optimized", "Optimiert", "Optimisées"), &done.len().to_string(), theme::teal());
                theme::chip(ui, self.t("Expected", "Erwartet", "Attendu"), &self.size(Some(expected)), theme::cyan());
                theme::chip(ui, self.t("Saved", "Eingespart", "Économie"), &self.size(Some(saved)), theme::green());
            });
        }
        let headers = [self.t("Table", "Tisch", "Table"), self.t("Expected", "Erwartet", "Attendu"), self.t("Before", "Vorher", "Avant"), self.t("After", "Nachher", "Après"), self.t("Saved", "Eingespart", "Économie"), "Status"].map(|h| (h, ""));
        let error = self.t("error", "Fehler", "erreur");
        let rows: Vec<Vec<Cell>> = self
            .opt_rows
            .iter()
            .map(|r| {
                let saved = r.before.zip(r.after).map(|(b, a)| b - a);
                let color = if r.ok {
                    theme::green()
                } else if r.status.starts_with(error) {
                    theme::red()
                } else {
                    theme::yellow()
                };
                vec![
                    Cell::left(&r.name, theme::strong()),
                    Cell::right(self.size(Some(r.expected)), theme::cyan()),
                    Cell::right(self.size(r.before), theme::gray()),
                    Cell::right(self.size(r.after), theme::pink()),
                    Cell::right(self.size(saved), theme::saving_color(saved.unwrap_or(0.0))),
                    Cell::left(&r.status, color),
                ]
            })
            .collect();
        table::show(ui, "opt_rows", &headers, theme::teal(), &rows);
    }

    fn tab_text(&self, tab: Tab) -> &'static str {
        match tab {
            Tab::Analyse => self.t("Analysis", "Analyse", "Analyse"),
            Tab::Optimize => self.t("Optimization", "Optimierung", "Optimisation"),
            Tab::Tables => self.t("Single tables", "Einzelne Tische", "Tables seules"),
        }
    }
}

/// Color of a line of the optimizer's output (which is run without colors)
fn log_color(line: &str) -> egui::Color32 {
    let t = line.trim_start();
    if t.starts_with("===") {
        theme::pink()
    } else if t.starts_with(". Error") {
        theme::red()
    } else if t.starts_with(". Warning") {
        theme::orange()
    } else if t.starts_with("=>") || t.ends_with(':') {
        theme::cyan()
    } else if t.contains(" -> ") {
        theme::green()
    } else {
        theme::text()
    }
}

/// The optimizer next to this program, else the one in PATH
fn optimizer_path() -> PathBuf {
    let name = if cfg!(windows) { "vpx_optimizer.exe" } else { "vpx_optimizer" };
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(name)))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Splits a pipe into lines; '\r' ends a progress update, '\n' a line
fn pump(mut pipe: impl Read, tx: Sender<Msg>, is_stderr: bool) {
    let mut buf = [0u8; 4096];
    let mut line = Vec::new();
    let flush = |line: &mut Vec<u8>| {
        let text = String::from_utf8_lossy(line).trim_end().to_string();
        line.clear();
        if text.is_empty() {
            return;
        }
        let _ = tx.send(if is_stderr { Msg::Progress(text) } else { Msg::Line(text) });
    };
    while let Ok(n) = pipe.read(&mut buf) {
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            match b {
                b'\n' | b'\r' => flush(&mut line),
                _ => line.push(b),
            }
        }
    }
    flush(&mut line);
}

fn worker(tables: Vec<PathBuf>, args: Vec<String>, stop: Arc<AtomicBool>, tx: Sender<Msg>) {
    let exe = optimizer_path();
    for (i, table) in tables.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let _ = tx.send(Msg::Table(i + 1, tables.len()));
        let _ = tx.send(Msg::Status(table.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
        let _ = tx.send(Msg::Line(format!("=== {} ===", table.display())));
        let mut cmd = Command::new(&exe);
        cmd.arg(table).args(&args).stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(Msg::Line(format!("{}: {e}", exe.display())));
                break;
            }
        };
        let readers = [
            child.stdout.take().map(|p| {
                let tx = tx.clone();
                std::thread::spawn(move || pump(p, tx, false))
            }),
            child.stderr.take().map(|p| {
                let tx = tx.clone();
                std::thread::spawn(move || pump(p, tx, true))
            }),
        ];
        loop {
            if stop.load(Ordering::Relaxed) {
                let _ = child.kill();
            }
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        }
        for r in readers.into_iter().flatten() {
            let _ = r.join();
        }
        let _ = tx.send(Msg::Line(String::new()));
    }
    let _ = tx.send(Msg::Finished);
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        self.poll();
        if self.running {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.tab == Tab::Tables && !self.running {
            let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
            for p in dropped {
                self.add(p);
            }
        }
        // Show the results already stored in the folder
        let shown = format!("{}|{}", self.any_path, self.path);
        if !self.running && self.rows_for != shown {
            self.rows = batch::visible(batch::load_rows(Path::new(self.path.trim()), self.any_path).into_values().collect());
            self.opt_rows.clear();
            self.status.clear();
            self.rows_for = shown;
        }

        metal::background(root, &mut self.metal);
        egui::CentralPanel::default().frame(metal::panel()).show(root, |ui| {
            ui.horizontal(|ui| {
                let logo = self.logo.get_or_insert_with(|| {
                    let (w, h, data) = theme::logo_rgba();
                    let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &data);
                    ui.ctx().load_texture("logo", image, egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)))
                });
                ui.image((logo.id(), egui::vec2(67.0, 67.0)));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    theme::title(ui, "VPX Optimizer");
                    ui.label(RichText::new(concat!("Version ", env!("CARGO_PKG_VERSION"))).size(11.0).color(theme::gray()));
                });
                ui.add_space(14.0);
                ui.add_enabled_ui(!self.running, |ui| {
                    for tab in [Tab::Analyse, Tab::Optimize, Tab::Tables] {
                        let text = self.tab_text(tab);
                        if theme::tab_button(ui, self.tab == tab, text) {
                            self.tab = tab;
                        }
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().interact_size.y = 30.0;
                    egui::ComboBox::from_id_salt("lang")
                        .selected_text(match self.lang {
                            Lang::English => "English",
                            Lang::German => "Deutsch",
                            Lang::French => "Français",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.lang, Lang::English, "English");
                            ui.selectable_value(&mut self.lang, Lang::German, "Deutsch");
                            ui.selectable_value(&mut self.lang, Lang::French, "Français");
                        });
                    // the look: dark, light, blue or green
                    let mut look = self.look;
                    egui::ComboBox::from_id_salt("look").selected_text(look.name(self.lang)).show_ui(ui, |ui| {
                        for choice in theme::Look::ALL {
                            ui.selectable_value(&mut look, choice, choice.name(self.lang));
                        }
                    });
                    if look != self.look {
                        self.look = look;
                        theme::apply(ui.ctx(), look);
                    }
                });
            });
            theme::groove(ui);
            ui.add_space(4.0);
            if self.tab != Tab::Tables {
                self.folder_row(ui);
                ui.add_space(2.0);
            }
            match self.tab {
                Tab::Tables => self.tables_tab(ui),
                Tab::Analyse => self.analyse_tab(ui),
                Tab::Optimize => self.optimize_tab(ui),
            }
        });
        self.save_config();
    }
}

fn main() -> eframe::Result {
    let (width, height, rgba) = theme::logo_rgba();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(egui::IconData { rgba, width, height }).with_inner_size([1060.0, 760.0]).with_min_inner_size([640.0, 420.0]).with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("VPX Optimizer", options, Box::new(|cc| {
        Ok(Box::new(App::new(&cc.egui_ctx)))
    }))
}
