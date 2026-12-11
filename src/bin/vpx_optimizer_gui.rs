//! Graphical front end of VPX Optimizer: picks tables and options, runs `vpx_optimizer` for each table
//! and shows its output. The optimizer itself stays the command line program next to this one.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    English,
    German,
    French,
}

enum Msg {
    /// A line of the optimizer's output
    Line(String),
    /// Progress text of the optimizer (the line that is rewritten in place)
    Progress(String),
    /// Starting table n of m
    Table(usize, usize),
    Finished,
}

struct App {
    lang: Lang,
    tables: Vec<PathBuf>,
    analyse: bool,
    backup: bool,
    no_sounds: bool,
    no_images: bool,
    mono_only: bool,
    force_images: bool,
    no_table_fixes: bool,
    ball_mapping: bool,
    verbose: bool,
    log: String,
    progress: String,
    table_no: (usize, usize),
    running: bool,
    stop: Arc<AtomicBool>,
    rx: Option<Receiver<Msg>>,
}

impl App {
    fn new() -> Self {
        let lang = match std::env::var("LANG").or_else(|_| std::env::var("LC_ALL")).unwrap_or_default().to_lowercase() {
            l if l.starts_with("de") => Lang::German,
            l if l.starts_with("fr") => Lang::French,
            _ => Lang::English,
        };
        Self {
            lang,
            tables: Vec::new(),
            analyse: false,
            backup: false,
            no_sounds: false,
            no_images: false,
            mono_only: false,
            force_images: false,
            no_table_fixes: false,
            ball_mapping: false,
            verbose: false,
            log: String::new(),
            progress: String::new(),
            table_no: (0, 0),
            running: false,
            stop: Arc::new(AtomicBool::new(false)),
            rx: None,
        }
    }

    fn t<'a>(&self, en: &'a str, de: &'a str, fr: &'a str) -> &'a str {
        match self.lang {
            Lang::English => en,
            Lang::German => de,
            Lang::French => fr,
        }
    }

    fn add(&mut self, path: PathBuf) {
        let is_vpx = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vpx"));
        if is_vpx && !self.tables.contains(&path) {
            self.tables.push(path);
        }
    }

    fn arguments(&self) -> Vec<String> {
        let mut a = vec!["--no-color".to_string()];
        let flags = [
            (self.analyse, "-a"),
            (self.backup && !self.analyse, "-b"),
            (self.no_sounds, "--no-sounds"),
            (self.no_images, "--no-images"),
            (self.mono_only, "--mono-only"),
            (self.force_images, "--force-images"),
            (self.no_table_fixes, "--no-table-fixes"),
            (self.ball_mapping, "--ball-mapping"),
            (self.verbose, "-v"),
        ];
        a.extend(flags.iter().filter(|(on, _)| *on).map(|(_, f)| f.to_string()));
        match self.lang {
            Lang::English => {}
            Lang::German => a.push("-g".into()),
            Lang::French => a.push("-f".into()),
        }
        a
    }

    fn start(&mut self) {
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.running = true;
        self.log.clear();
        self.progress.clear();
        self.stop.store(false, Ordering::Relaxed);
        let (tables, args, stop) = (self.tables.clone(), self.arguments(), self.stop.clone());
        std::thread::spawn(move || worker(tables, args, stop, tx));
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
                Msg::Table(n, m) => self.table_no = (n, m),
                Msg::Finished => finished = true,
            }
        }
        if finished {
            self.running = false;
            self.progress.clear();
            self.rx = None;
        }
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
                b'\n' => flush(&mut line),
                b'\r' => flush(&mut line),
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
            child.stdout.take().map(|p| { let tx = tx.clone(); std::thread::spawn(move || pump(p, tx, false)) }),
            child.stderr.take().map(|p| { let tx = tx.clone(); std::thread::spawn(move || pump(p, tx, true)) }),
        ];
        loop {
            if stop.load(Ordering::Relaxed) {
                let _ = child.kill();
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    let _ = status;
                    break;
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
                Err(_) => break,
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
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for p in dropped {
            self.add(p);
        }

        egui::CentralPanel::default().show(root, |ui| {
            ui.horizontal(|ui| {
                ui.heading("VPX Optimizer");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                });
            });
            ui.separator();

            // Tables
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!self.running, |ui| {
                    if ui.button(self.t("Add tables ...", "Tische hinzufügen ...", "Ajouter des tables ...")).clicked() {
                        if let Some(files) = rfd::FileDialog::new().add_filter("VPX", &["vpx"]).pick_files() {
                            for f in files {
                                self.add(f);
                            }
                        }
                    }
                    if ui.button(self.t("Clear list", "Liste leeren", "Vider la liste")).clicked() {
                        self.tables.clear();
                    }
                });
                ui.label(self.t("(or drop .vpx files here)", "(oder .vpx-Dateien hierher ziehen)", "(ou déposer des fichiers .vpx ici)"));
            });
            let mut remove = None;
            egui::ScrollArea::vertical().id_salt("tables").max_height(110.0).auto_shrink([false, true]).show(ui, |ui| {
                if self.tables.is_empty() {
                    ui.weak(self.t("No tables selected", "Keine Tische ausgewählt", "Aucune table sélectionnée"));
                }
                for (i, t) in self.tables.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!self.running, egui::Button::new("x").small()).clicked() {
                            remove = Some(i);
                        }
                        ui.label(file_label(t));
                    });
                }
            });
            if let Some(i) = remove {
                self.tables.remove(i);
            }
            ui.separator();

            // Options
            ui.add_enabled_ui(!self.running, |ui| {
                let (analyse, backup, no_sounds, no_images, mono, force, nofix, ball, verbose) = (
                    self.t("Analysis only (write nothing)", "Nur analysieren (nichts schreiben)", "Analyse seule (ne rien écrire)").to_string(),
                    self.t("Keep the original as '(old).vpx', optimized table gets the original name", "Original als '(old).vpx' behalten, optimierter Tisch bekommt den Originalnamen", "Garder l'original en '(old).vpx', la table optimisée prend son nom").to_string(),
                    self.t("Leave sounds alone", "Sounds nicht anfassen", "Ne pas toucher aux sons").to_string(),
                    self.t("Leave images alone", "Bilder nicht anfassen", "Ne pas toucher aux images").to_string(),
                    self.t("Sounds: only fix the mono error", "Sounds: nur den Mono-Fehler beheben", "Sons : corriger seulement l'erreur mono").to_string(),
                    self.t("Convert images even if not smaller", "Bilder auch umwandeln, wenn nicht kleiner", "Convertir les images même si plus grandes").to_string(),
                    self.t("No fixes of the table and its parts", "Keine Korrekturen an Tisch und Objekten", "Pas de corrections de la table et des objets").to_string(),
                    self.t("Also turn off the ball's spherical mapping (changes its look)", "Auch 'spherical mapping' der Kugel abschalten (ändert das Aussehen)", "Désactiver aussi le 'spherical mapping' de la bille (change l'aspect)").to_string(),
                    self.t("Verbose output (notes and every conversion)", "Ausführliche Ausgabe (Hinweise und jede Umwandlung)", "Sortie détaillée (remarques et chaque conversion)").to_string(),
                );
                ui.checkbox(&mut self.analyse, analyse);
                ui.add_enabled(!self.analyse, egui::Checkbox::new(&mut self.backup, backup));
                ui.checkbox(&mut self.no_sounds, no_sounds);
                ui.checkbox(&mut self.no_images, no_images);
                ui.checkbox(&mut self.mono_only, mono);
                ui.checkbox(&mut self.force_images, force);
                ui.checkbox(&mut self.no_table_fixes, nofix);
                ui.checkbox(&mut self.ball_mapping, ball);
                ui.checkbox(&mut self.verbose, verbose);
            });
            ui.separator();

            // Run
            ui.horizontal(|ui| {
                if self.running {
                    if ui.button(self.t("Stop", "Abbrechen", "Arrêter")).clicked() {
                        self.stop.store(true, Ordering::Relaxed);
                    }
                    ui.spinner();
                    ui.label(format!("{} {}/{}  {}", self.t("Table", "Tisch", "Table"), self.table_no.0, self.table_no.1, self.progress));
                } else {
                    let label = if self.analyse { self.t("Analyse", "Analysieren", "Analyser") } else { self.t("Optimize", "Optimieren", "Optimiser") };
                    if ui.add_enabled(!self.tables.is_empty(), egui::Button::new(label)).clicked() {
                        self.start();
                    }
                    if !self.log.is_empty() && ui.button(self.t("Copy output", "Ausgabe kopieren", "Copier la sortie")).clicked() {
                        ctx.copy_text(self.log.clone());
                    }
                }
            });

            // Output
            egui::ScrollArea::both().id_salt("log").stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(&self.log).monospace()).wrap_mode(egui::TextWrapMode::Extend));
            });
        });
    }
}

fn file_label(p: &Path) -> String {
    p.display().to_string()
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([900.0, 700.0]).with_min_inner_size([600.0, 400.0]).with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("VPX Optimizer", options, Box::new(|_cc| Ok(Box::new(App::new()))))
}
