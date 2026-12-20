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

    selected: Option<usize>,
    logo: egui::TextureHandle,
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
            .or_else(|| {
                crate::locator::find_win64(&cfg.game_folder_name).map(|p| p.display().to_string())
            })
            .unwrap_or_default();

        let mut log_lines = Vec::new();
        if win64_input.is_empty() {
            log_lines.push(
                "Could not auto-detect the game. Use Browse… to pick the Win64 folder.".to_string(),
            );
        } else {
            log_lines.push(format!("Found game: {win64_input}"));
        }
        log_lines.push(
            "Tip: run the game once after installing the loader so UE4SS generates its folders."
                .to_string(),
        );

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
            selected: None,
            logo: cc.egui_ctx.load_texture(
                "badge",
                crate::intro::load_logo_image(),
                Default::default(),
            ),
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
        let line = s.into();
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.exe_dir.join("LuttInjector.log"))
        {
            let _ = writeln!(file, "{line}");
        }
        self.log_lines.push(line);
    }

    fn drain_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AppEvent::Log(s) => {
                    if s.starts_with("ERROR") {
                        self.last_error_popup = Some(s.clone());
                    }
                    self.push_log(s)
                }
                AppEvent::UpdateAvailable(info) => {
                    self.pending_update = Some(info);
                    self.show_update_dialog = true;
                }
                AppEvent::OperationFinished => self.busy = false,
            }
        }
    }

    fn selected_mods(&self) -> Vec<ModDef> {
        self.mods
            .iter()
            .filter(|m| m.checked)
            .map(|m| m.def.clone())
            .collect()
    }

    fn run_install_or_uninstall(&mut self, install: bool) {
        if self.busy {
            return;
        }
        let win64 = PathBuf::from(self.win64_input.trim());
        if !win64.is_dir() {
            self.last_error_popup = Some("Pick a valid game Win64 folder first.".into());
            return;
        }
        if is_game_running() {
            self.push_log("Close the game before installing or removing mods.");
            return;
        }
        let selected = self.selected_mods();
        if selected.is_empty() {
            self.last_error_popup = Some("Tick at least one mod.".into());
            return;
        }

        self.settings.win64_path = Some(self.win64_input.trim().to_string());
        let _ = self.settings.save(&self.exe_dir);

        self.busy = true;
        let tx = self.tx.clone();
        let branch = self.cfg.branch.clone();

        std::thread::spawn(move || {
            let run = || -> anyhow::Result<()> {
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
            if let Err(e) = run() {
                let _ = tx.send(AppEvent::Log(format!("ERROR: {e:#}")));
            }
            let _ = tx.send(AppEvent::OperationFinished);
        });
    }

    fn run_ue4ss_repair(&mut self) {
        if self.busy {
            return;
        }
        let win64 = PathBuf::from(self.win64_input.trim());
        if !win64.is_dir() {
            self.last_error_popup = Some("Pick a valid game Win64 folder first.".into());
            return;
        }
        if is_game_running() {
            self.push_log("Close the game first.");
            return;
        }
        self.busy = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            match Installer::new(win64, tx.clone()) {
                Err(e) => {
                    let _ = tx.send(AppEvent::Log(format!("ERROR: {e:#}")));
                }
                Ok(installer) => {
                    if let Err(e) = installer.ensure_ue4ss(true) {
                        let _ = tx.send(AppEvent::Log(format!("ERROR (UE4SS): {e}")));
                    }
                }
            }
            let _ = tx.send(AppEvent::OperationFinished);
        });
    }

    fn start_update_download(&mut self) {
        let Some(info) = self.pending_update.clone() else {
            return;
        };
        self.busy = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(AppEvent::Log(format!(
                "=== Updating to v{} ===",
                info.version_text
            )));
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
        let name = repo.split('/').nth(1).unwrap_or(&repo).replace('-', " ");
        let def = ModDef {
            name,
            repo,
            note: Some("Custom repo".to_string()),
            requires_python: false,
            folder: None,
        };
        self.mods.push(ModRow {
            def: def.clone(),
            checked: true,
        });
        self.cfg.mods.push(def);
    }

    fn main_ui(&mut self, ctx: &egui::Context) {
        use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Stroke};
        use theme::*;
        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                let w = ui.max_rect().width();
                let h = ui.max_rect().height();
                let rect =
                    |x, y, width, height| Rect::from_min_size(pos2(x, y), vec2(width, height));
                let label = |ui: &egui::Ui, y, text: &str| {
                    ui.painter().text(
                        pos2(38., y),
                        Align2::LEFT_TOP,
                        text,
                        FontId::proportional(19.),
                        CREAM_DIM,
                    );
                };
                let y = scene(ui, self.busy, &self.version_text);
                if ui
                    .put(
                        rect(w - 124., 36., 92., 26.),
                        egui::Button::new("settings").frame(false),
                    )
                    .clicked()
                {
                    self.settings_open = true;
                }
                label(ui, y, r"game folder  (…\Binaries\Win64)");
                let y = y + 26.;
                let path = rect(32., y, w - 238., 48.);
                ui.painter().rect_filled(path, 22., CARD);
                let edit = ui.put(
                    path.shrink2(vec2(22., 12.)),
                    egui::TextEdit::singleline(&mut self.win64_input)
                        .frame(false)
                        .font(FontId::proportional(14.))
                        .desired_width(f32::INFINITY)
                        .hint_text(r"…\Binaries\Win64"),
                );
                ui.painter().rect_stroke(
                    path,
                    22.,
                    Stroke::new(2.0_f32, if edit.has_focus() { CREAM } else { MUTED }),
                );
                if action(
                    ui,
                    rect(w - 192., y - 3., 160., 54.),
                    "browse…",
                    TAN,
                    1.6,
                    19.,
                    true,
                ) {
                    if let Some(folder) = rfd::FileDialog::new()
                        .set_title("Select the Win64 folder of Light Up The Town")
                        .pick_folder()
                    {
                        self.win64_input = folder.display().to_string();
                    }
                }
                let top = y + 72.;
                let left_w = w - 410.;
                label(ui, top, "mods");
                let list_y = top + 32.;
                let list_h = (self.mods.len() as f32 * 72. - 2.)
                    .min((h - 28. - list_y) * 0.55)
                    .max(110.);
                ui.allocate_ui_at_rect(rect(32., list_y, left_w, list_h), |ui| {
                    egui::ScrollArea::vertical()
                        .id_source("mods")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 8.;
                            for (i, row) in self.mods.iter_mut().enumerate() {
                                let (r, res) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), 64.),
                                    egui::Sense::click(),
                                );
                                if res.clicked() {
                                    row.checked = !row.checked;
                                    self.selected = Some(i);
                                }
                                let selected = self.selected == Some(i);
                                let r = r.shrink2(vec2(3., 1.5));
                                let p = ui.painter();
                                p.rect(
                                    r,
                                    19.,
                                    if res.hovered() {
                                        Color32::from_rgb(58, 42, 60)
                                    } else {
                                        Color32::from_rgb(41, 29, 43)
                                    },
                                    if selected {
                                        Stroke::new(3.0_f32, CREAM)
                                    } else {
                                        Stroke::new(
                                            2.0_f32,
                                            Color32::from_rgba_unmultiplied(214, 198, 180, 110),
                                        )
                                    },
                                );
                                let b = r.left_center() + vec2(33., 0.);
                                p.rect(
                                    Rect::from_center_size(b, vec2(30., 30.)),
                                    10.,
                                    if row.checked { VIOLET } else { CARD },
                                    Stroke::new(2.50_f32, CREAM),
                                );
                                if row.checked {
                                    p.add(egui::Shape::line(
                                        vec![
                                            b + vec2(-7.5, 0.5),
                                            b + vec2(-2., 6.),
                                            b + vec2(8., -6.),
                                        ],
                                        Stroke::new(3.60_f32, Color32::WHITE),
                                    ));
                                }
                                let mut note = row.def.note.clone().unwrap_or_default();
                                if selected {
                                    note = if note.is_empty() {
                                        row.def.repo.clone()
                                    } else {
                                        format!("{}  –  {}", row.def.repo, note)
                                    };
                                }
                                for (text, size, offset, c) in [
                                    (&row.def.name, 19., 7., CREAM),
                                    (&note, 12.5, 34., if selected { CREAM_DIM } else { MUTED }),
                                ] {
                                    let mut job = egui::text::LayoutJob::simple_singleline(
                                        text.clone(),
                                        FontId::proportional(size),
                                        c,
                                    );
                                    job.wrap.max_width = r.width() - 80.;
                                    job.wrap.max_rows = 1;
                                    p.galley(r.min + vec2(66., offset), p.layout_job(job), c);
                                }
                                res.on_hover_text(note);
                            }
                        });
                });
                let log_y = list_y + list_h + 12.;
                label(ui, log_y, "log");
                let log = rect(32., log_y + 32., left_w, h - log_y - 60.);
                ui.painter()
                    .rect(log, 22., CARD, Stroke::new(2.0_f32, MUTED));
                ui.allocate_ui_at_rect(log.shrink2(vec2(18., 14.)), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.;
                    egui::ScrollArea::vertical()
                        .id_source("log")
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in &self.log_lines {
                                ui.label(
                                    egui::RichText::new(line).color(log_color(line)).size(12.67),
                                );
                            }
                        });
                });
                let bh = ((h - 146. - top) / 6.).clamp(42., 58.);
                for (i, (name, color, dx, angle)) in [
                    ("install / update", VIOLET, 12., -1.4),
                    ("uninstall", SALMON, 42., 1.2),
                    ("install / repair ue4ss", OLIVE, 0., -1.),
                    ("add repo…", TAN, 34., 1.6),
                    ("launch game", LAVENDER, 14., -1.2),
                    ("copy log", TAN, 44., 1.),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = rect(w - 352. + dx, top + i as f32 * (bh + 12.), 268., bh);
                    if action(ui, r, name, color, angle, 21., !self.busy || i == 5) {
                        match i {
                            0 | 1 => self.run_install_or_uninstall(i == 0),
                            2 => self.run_ue4ss_repair(),
                            3 => {
                                self.show_add_repo = true;
                                self.add_repo_input.clear();
                            }
                            4 => {
                                if let Err(e) = open::that(format!(
                                    "steam://rungameid/{}",
                                    self.cfg.steam_app_id
                                )) {
                                    self.last_error_popup = Some(e.to_string());
                                }
                            }
                            _ => ctx.copy_text(self.log_lines.join("\n")),
                        }
                    }
                }
                let badge = rect(w - 168., h - 50., 34., 34.);
                ui.painter().image(
                    self.logo.id(),
                    badge,
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    Color32::WHITE,
                );
                if ui
                    .interact(badge, ui.id().with("logo"), egui::Sense::click())
                    .on_hover_text("BadSignal Software")
                    .clicked()
                {
                    let _ = open::that("https://github.com/BadSignal-Software");
                }
                if action(
                    ui,
                    rect(w - 124., h - 50., 92., 34.),
                    "GitHub",
                    TAN,
                    0.,
                    15.,
                    true,
                ) {
                    let _ = open::that("https://github.com/BadSignal-Software/Lutt-Mod-Injector");
                }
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
                    if theme::cozy_button(ui, "download and install", theme::VIOLET, !self.busy)
                        .clicked()
                    {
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
                ctx.request_repaint();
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
