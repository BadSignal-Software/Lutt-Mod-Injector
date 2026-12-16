use crate::config::{Config, Engine, ModDef, Settings};
use crate::csharp_bridge;
use crate::events::AppEvent;
use crate::installer::Installer;
use crate::intro::Intro;
use crate::process_check::is_game_running;
use crate::theme;
use crate::updater::{self, UpdateInfo};
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

struct ModRow {
    def: ModDef,
    checked: bool,
}

pub struct App {
    exe_dir: PathBuf,
    cfg: Config,
    settings: Settings,
    mods: Vec<ModRow>,

    win64_input: String,
    log_lines: Vec<String>,
    busy: bool,

    tx: Sender<AppEvent>,
    rx: Receiver<AppEvent>,

    intro: Option<Intro>,
    version_text: String,

    pending_update: Option<UpdateInfo>,
    show_update_dialog: bool,
    settings_open: bool,
    show_add_repo: bool,
    add_repo_input: String,
    last_error_popup: Option<String>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> App {
        theme::install(&cc.egui_ctx);

        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));

        let cfg = Config::load(&exe_dir).unwrap_or_else(|e| {
            // Even if mods.json is somehow unreadable, keep the app usable: show the
            // error in the log instead of refusing to start.
            eprintln!("Failed to load mods.json: {e}");
            Config {
                game_folder_name: "Light Up The Town".to_string(),
                steam_app_id: "3419910".to_string(),
                branch: "main".to_string(),
                mods: Vec::new(),
            }
        });
        let settings = Settings::load(&exe_dir);

        let mods = cfg
            .mods
            .iter()
            .cloned()
            .map(|def| ModRow { def, checked: true })
            .collect();

        let (tx, rx) = mpsc::channel();

        let win64_input = settings
            .win64_path
            .clone()
            .or_else(|| crate::locator::find_win64(&cfg.game_folder_name).map(|p| p.display().to_string()))
            .unwrap_or_default();

        let mut log_lines = Vec::new();
        if win64_input.is_empty() {
            log_lines.push("Could not auto-detect the game. Use Browse… to pick the Win64 folder.".to_string());
        } else {
            log_lines.push(format!("Found game: {win64_input}"));
        }
        log_lines.push("Tip: run the game once after installing the loader so UE4SS generates its folders.".to_string());

        // Silent background update check; only interrupts the user if something newer exists.
        {
            let tx = tx.clone();
            std::thread::spawn(move || {
                if let Ok(Some(info)) = updater::check(current_version()) {
                    let _ = tx.send(AppEvent::UpdateAvailable(info));
                }
            });
        }

        App {
            exe_dir,
            cfg,
            settings,
            mods,
            win64_input,
            log_lines,
            busy: false,
            tx,
            rx,
            intro: Some(Intro::new(&cc.egui_ctx)),
            version_text: format!("v{}", env!("CARGO_PKG_VERSION")),
            pending_update: None,
            show_update_dialog: false,
            settings_open: false,
            show_add_repo: false,
            add_repo_input: String::new(),
            last_error_popup: None,
        }
    }

    fn push_log(&mut self, s: impl Into<String>) {
        self.log_lines.push(s.into());
    }

    fn drain_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AppEvent::Log(s) => self.log_lines.push(s),
                AppEvent::UpdateAvailable(info) => {
                    self.pending_update = Some(info);
                    self.show_update_dialog = true;
                }
                AppEvent::OperationFinished => self.busy = false,
            }
        }
    }

    fn selected_mods(&self) -> Vec<ModDef> {
        self.mods.iter().filter(|m| m.checked).map(|m| m.def.clone()).collect()
    }

    fn run_install_or_uninstall(&mut self, install: bool) {
        if self.busy {
            return;
        }
        let win64 = PathBuf::from(self.win64_input.trim());
        if !win64.is_dir() {
            self.push_log("Pick a valid game Win64 folder first.");
            return;
        }
        if is_game_running() {
            self.push_log("Close the game before installing or removing mods.");
            return;
        }
        let selected = self.selected_mods();
        if selected.is_empty() {
            self.push_log("Tick at least one mod.");
            return;
        }

        self.settings.win64_path = Some(self.win64_input.trim().to_string());
        let _ = self.settings.save(&self.exe_dir);

        self.busy = true;
        let tx = self.tx.clone();
        let branch = self.cfg.branch.clone();

        std::thread::spawn(move || {
            let run = move || -> anyhow::Result<()> {
                let mut installer = Installer::new(win64, tx.clone())?;
                if install {
                    if let Err(e) = installer.ensure_ue4ss(false) {
                        let _ = tx.send(AppEvent::Log(format!("ERROR (UE4SS): {e}")));
                    }
                }
                let mut ok = Vec::new();
                let mut failed = Vec::new();
                for m in &selected {
                    let result = if install {
                        installer.install(m, &branch)
                    } else {
                        installer.uninstall(m)
                    };
                    match result {
                        Ok(()) => ok.push(m.name.clone()),
                        Err(e) => {
                            let _ = tx.send(AppEvent::Log(format!("ERROR ({}): {e}", m.name)));
                            failed.push(m.name.clone());
                        }
                    }
                }
                let _ = tx.send(AppEvent::Log("----- Summary -----".to_string()));
                for n in &ok {
                    let _ = tx.send(AppEvent::Log(format!("OK:     {n}")));
                }
                for n in &failed {
                    let _ = tx.send(AppEvent::Log(format!("FAILED: {n}")));
                }
                Ok(())
            };
            let _ = run();
            let _ = tx.send(AppEvent::OperationFinished);
        });
    }

    fn run_ue4ss_repair(&mut self) {
        if self.busy {
            return;
        }
        let win64 = PathBuf::from(self.win64_input.trim());
        if !win64.is_dir() {
            self.push_log("Pick a valid game Win64 folder first.");
            return;
        }
        if is_game_running() {
            self.push_log("Close the game first.");
            return;
        }
        self.busy = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Ok(installer) = Installer::new(win64, tx.clone()) {
                if let Err(e) = installer.ensure_ue4ss(true) {
                    let _ = tx.send(AppEvent::Log(format!("ERROR (UE4SS): {e}")));
                }
            }
            let _ = tx.send(AppEvent::OperationFinished);
        });
    }

    fn start_update_download(&mut self) {
        let Some(info) = self.pending_update.clone() else { return };
        self.busy = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(AppEvent::Log(format!("=== Updating to v{} ===", info.version_text)));
            let log_tx = tx.clone();
            match updater::download_and_install(&info, |s| {
                let _ = log_tx.send(AppEvent::Log(s.to_string()));
            }) {
                Ok(()) => {
                    let _ = tx.send(AppEvent::Log("Restarting...".to_string()));
                    std::process::exit(0);
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Log(format!("ERROR (update): {e}")));
                    let _ = tx.send(AppEvent::OperationFinished);
                }
            }
        });
    }

    fn add_repo(&mut self, input: &str) {
        let re = regex::Regex::new(r"(?:github\.com/)?([\w.\-]+/[\w.\-]+?)(?:\.git)?/?$").unwrap();
        let Some(caps) = re.captures(input.trim()) else {
            self.last_error_popup = Some("Couldn't parse that repo.".to_string());
            return;
        };
        let repo = caps[1].to_string();
        let name = repo
            .split('/')
            .nth(1)
            .unwrap_or(&repo)
            .replace('-', " ");
        let def = ModDef {
            name,
            repo,
            note: Some("Custom repo".to_string()),
            requires_python: false,
            folder: None,
        };
        self.mods.push(ModRow { def: def.clone(), checked: true });
        self.cfg.mods.push(def);
    }

    fn main_ui(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("header")
            .frame(egui::Frame::none().fill(theme::BG_TOP).inner_margin(egui::Margin::symmetric(24.0, 16.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Light Up The Town").size(30.0).strong().color(theme::CREAM));
                        ui.label(
                            egui::RichText::new(if self.busy { "mod injector · tidying up your mods…" } else { "mod injector (Rust)" })
                                .size(15.0)
                                .color(theme::LAVENDER),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("⚙ settings").clicked() {
                            self.settings_open = !self.settings_open;
                        }
                        ui.label(egui::RichText::new(&self.version_text).color(theme::MUTED).size(13.0));
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme::BG_TOP).inner_margin(egui::Margin::same(24.0)))
            .show(ctx, |ui| {
                // game folder row
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("game folder").color(theme::CREAM_DIM));
                        let edit = egui::TextEdit::singleline(&mut self.win64_input)
                            .hint_text("…\\Binaries\\Win64")
                            .desired_width(ui.available_width() - 100.0);
                        ui.add(edit);
                        if ui.button("browse…").clicked() {
                            if let Some(folder) = rfd::FileDialog::new()
                                .set_title("Select the Win64 folder of Light Up The Town")
                                .pick_folder()
                            {
                                self.win64_input = folder.display().to_string();
                            }
                        }
                    });
                });

                ui.add_space(14.0);

                ui.columns(2, |cols| {
                    // left: mods + log
                    cols[0].label(egui::RichText::new("mods").color(theme::CREAM_DIM).size(16.0));
                    theme::card_frame().show(&mut cols[0], |ui| {
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                            for row in &mut self.mods {
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut row.checked, "");
                                    ui.vertical(|ui| {
                                        ui.label(egui::RichText::new(&row.def.name).color(theme::CREAM).strong());
                                        if let Some(note) = &row.def.note {
                                            ui.label(egui::RichText::new(note).color(theme::MUTED).size(12.0));
                                        }
                                    });
                                });
                                ui.separator();
                            }
                            if self.mods.is_empty() {
                                ui.label(egui::RichText::new("No mods configured.").color(theme::MUTED));
                            }
                        });
                    });

                    cols[0].add_space(10.0);
                    cols[0].label(egui::RichText::new("log").color(theme::CREAM_DIM).size(16.0));
                    theme::card_frame().show(&mut cols[0], |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(260.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                for line in &self.log_lines {
                                    ui.label(egui::RichText::new(line).color(theme::log_color(line)).monospace().size(12.5));
                                }
                            });
                    });

                    // right: action buttons
                    let col = &mut cols[1];
                    col.add_space(4.0);
                    if theme::cozy_button(col, "install / update", theme::VIOLET, !self.busy).clicked() {
                        self.run_install_or_uninstall(true);
                    }
                    col.add_space(8.0);
                    if theme::cozy_button(col, "uninstall", theme::SALMON, !self.busy).clicked() {
                        self.run_install_or_uninstall(false);
                    }
                    col.add_space(8.0);
                    if theme::cozy_button(col, "install / repair ue4ss", theme::OLIVE, !self.busy).clicked() {
                        self.run_ue4ss_repair();
                    }
                    col.add_space(8.0);
                    if theme::cozy_button(col, "add repo…", theme::TAN, !self.busy).clicked() {
                        self.show_add_repo = true;
                        self.add_repo_input.clear();
                    }
                    col.add_space(8.0);
                    if theme::cozy_button(col, "launch game", theme::LAVENDER, true).clicked() {
                        let _ = open::that(format!("steam://rungameid/{}", self.cfg.steam_app_id));
                    }
                    col.add_space(8.0);
                    if theme::cozy_button(col, "copy log", theme::TAN, true).clicked() {
                        ctx.copy_text(self.log_lines.join("\n"));
                    }
                    col.add_space(16.0);
                    if theme::cozy_button(col, "GitHub", theme::TAN, true).clicked() {
                        let _ = open::that("https://github.com/BadSignal-Software/Lutt-Mod-Injector");
                    }
                });
            });
    }

    fn update_dialog(&mut self, ctx: &egui::Context) {
        let Some(info) = self.pending_update.clone() else {
            self.show_update_dialog = false;
            return;
        };
        let mut open = self.show_update_dialog;
        egui::Window::new("Update available")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(format!(
                    "A new version (v{}) is available (you have {}).",
                    info.version_text, self.version_text
                ));
                if let Some(notes) = &info.notes {
                    ui.add_space(6.0);
                    let trimmed = notes.trim();
                    let shown = if trimmed.chars().count() > 240 {
                        let truncated: String = trimmed.chars().take(240).collect();
                        format!("{}…", truncated.trim_end())
                    } else {
                        trimmed.to_string()
                    };
                    ui.label(egui::RichText::new(shown).color(theme::CREAM_DIM).italics());
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("not now").clicked() {
                        self.show_update_dialog = false;
                        self.push_log("Update postponed.");
                    }
                    if theme::cozy_button(ui, "download and install", theme::VIOLET, !self.busy).clicked() {
                        self.show_update_dialog = false;
                        self.start_update_download();
                    }
                });
            });
        if !open {
            self.show_update_dialog = false;
        }
    }

    fn add_repo_dialog(&mut self, ctx: &egui::Context) {
        let mut open = self.show_add_repo;
        let mut submit = false;
        let mut cancel = false;
        egui::Window::new("Add repo")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label("GitHub repo (owner/repo or full URL):");
                let resp = ui.text_edit_singleline(&mut self.add_repo_input);
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("cancel").clicked() {
                        cancel = true;
                    }
                    if theme::cozy_button(ui, "ok", theme::VIOLET, true).clicked() {
                        submit = true;
                    }
                });
            });
        if submit {
            let input = self.add_repo_input.clone();
            self.add_repo(&input);
            self.show_add_repo = false;
        } else if cancel || !open {
            self.show_add_repo = false;
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.settings_open;
        egui::Window::new("Settings")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("Installer engine").strong());
                ui.label(
                    egui::RichText::new(
                        "Both builds read and write the same luttinjector.json manifest, so switching \
                         engines never loses track of what's installed.",
                    )
                    .color(theme::MUTED)
                    .size(12.0),
                );
                ui.add_space(8.0);

                let mut changed = false;
                changed |= ui
                    .radio_value(&mut self.settings.engine, Engine::Rust, "Rust (this app)")
                    .changed();
                changed |= ui
                    .radio_value(&mut self.settings.engine, Engine::CSharp, "C# (original build)")
                    .changed();
                if changed {
                    let _ = self.settings.save(&self.exe_dir);
                }

                ui.add_space(10.0);
                if self.settings.engine == Engine::CSharp {
                    if csharp_bridge::csharp_available(&self.exe_dir) {
                        if theme::cozy_button(ui, "launch C# version", theme::OLIVE, true).clicked() {
                            match csharp_bridge::launch_csharp(&self.exe_dir) {
                                Ok(_) => self.push_log(format!(
                                    "Launched {}.",
                                    csharp_bridge::CSHARP_EXE_NAME
                                )),
                                Err(e) => self.push_log(format!("Could not launch the C# build: {e}")),
                            }
                        }
                        ui.label(
                            egui::RichText::new(
                                "Note: the C# build is no longer actively updated, but it keeps working \
                                 and stays fully supported for existing installs.",
                            )
                            .color(theme::MUTED)
                            .size(12.0),
                        );
                    } else {
                        ui.colored_label(
                            theme::LOG_WARNING,
                            format!(
                                "{} wasn't found next to this exe. Download the full release zip (it ships both builds) to get it back.",
                                csharp_bridge::CSHARP_EXE_NAME
                            ),
                        );
                    }
                }

                ui.add_space(12.0);
                if ui.button("close").clicked() {
                    self.settings_open = false;
                }
            });
        self.settings_open = open && self.settings_open;
    }
}

fn current_version() -> (u64, u64, u64) {
    let v = env!("CARGO_PKG_VERSION");
    let mut parts = v.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events();

        if let Some(intro) = &mut self.intro {
            let done = intro.ui(ctx);
            if done {
                self.intro = None;
            }
            return;
        }

        self.main_ui(ctx);

        if self.show_update_dialog {
            self.update_dialog(ctx);
        }
        if self.show_add_repo {
            self.add_repo_dialog(ctx);
        }
        if self.settings_open {
            self.settings_window(ctx);
        }

        if let Some(err) = self.last_error_popup.clone() {
            egui::Window::new("Oops")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(&err);
                    if ui.button("ok").clicked() {
                        self.last_error_popup = None;
                    }
                });
        }

        if self.busy {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = self.settings.save(&self.exe_dir);
    }
}
