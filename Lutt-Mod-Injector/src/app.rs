#![allow(deprecated)]
//! Main window: layout, painting and button wiring (port of MainForm.cs + the canvas/widget code in CozyUI.cs).
//! All install / uninstall work is done by `installer::Installer`, exactly as before.

use crate::config::{self, Config, ModDef};
use crate::installer::{Installer, Logger};
use crate::intro::Intro;
use crate::rng::DotNetRandom;
use crate::theme::*;
use crate::{locator, platform};
use egui::{pos2, vec2, Color32, Context, CursorIcon, Painter, Pos2, Rect, Sense, TextureHandle};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TITLE_TEXT: &str = "L\u{131}ght Up The Town"; // dotless ı: the candle flame is the dot of the "i"
const GITHUB_PAGE: &str = "https://github.com/BadSignal-Software/Lutt-Mod-Injector";
const GITHUB_ORG: &str = "https://github.com/BadSignal-Software";
const LOGO_PNG: &[u8] = include_bytes!("../Assets/badsignal-logo.png");
const LOG_FILE_NAME: &str = "LuttInjector.log";

// ───────────────────────── logging ─────────────────────────
pub fn log_to_file(line: &str) {
    use std::io::Write;
    let path = config::exe_dir().join(LOG_FILE_NAME);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{}] {}", platform::local_hms(), line);
    }
}

fn log_color(s: &str) -> Color32 {
    if s.starts_with("===") {
        return Color32::from_rgb(190, 186, 245); // section headers
    }
    if s.contains("ERROR") || s.starts_with("FAILED") {
        return Color32::from_rgb(240, 160, 140);
    }
    if s.contains("WARNING") || s.starts_with("NOTE") {
        return Color32::from_rgb(226, 214, 140);
    }
    if s.starts_with("OK:") || s.starts_with("Done") || s.starts_with("Installed") || s.starts_with("Found game") {
        return Color32::from_rgb(172, 214, 156);
    }
    Color32::from_rgb(231, 221, 209)
}

// ───────────────────────── fonts ─────────────────────────
pub fn install_fonts(ctx: &Context) {
    use egui::{FontData, FontDefinitions, FontFamily};
    let mut fonts = FontDefinitions::default();
    let exe = config::exe_dir();
    let external = |names: &[&str]| -> Option<Vec<u8>> {
        names.iter().find_map(|n| std::fs::read(exe.join(n)).ok())
    };
    // Handwritten face (title / subtitle): drop "ui-font.ttf" (or .otf) next to the exe to use any font you like.
    let hand = external(&["ui-font.ttf", "ui-font.otf"])
        .unwrap_or_else(|| include_bytes!("../Assets/title-font.ttf").to_vec());
    // Chunky rounded button-label face: "button-font.ttf/.otf" next to the exe overrides the bundled Fredoka.
    let button = external(&["button-font.ttf", "button-font.otf"])
        .unwrap_or_else(|| include_bytes!("../Assets/button-font.ttf").to_vec());
    fonts.font_data.insert("hand".to_owned(), Arc::new(FontData::from_owned(hand)));
    fonts.font_data.insert("button".to_owned(), Arc::new(FontData::from_owned(button)));
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for name in ["hand", "button"] {
        let mut list = vec![name.to_owned()];
        list.extend(fallback.iter().cloned());
        fonts.families.insert(FontFamily::Name(name.into()), list);
    }
    ctx.set_fonts(fonts);
}

// ───────────────────────── state ─────────────────────────
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum W {
    List,
    Browse,
    Install,
    Uninstall,
    Ue4ss,
    Add,
    Launch,
    Copy,
    Logo,
    Github,
    DlgOk,
    DlgCancel,
}

struct WRt {
    id: W,
    bounds: Rect,
    enabled: bool,
}

struct ModItem {
    name: String,
    note: String,
    repo: String,
    checked: bool,
}

#[derive(Default)]
struct ListState {
    scroll: f32,
    hot_row: Option<usize>,
    selected: Option<usize>,
    dragging: bool,
    drag_dy: f32,
}

struct Mote {
    x: f32,
    y: f32,
    r: f32,
    speed: f32,
    phase: f32,
    alpha: i32,
}

enum Dialog {
    Info { title: String, text: String },
    Prompt { title: String, label: String, input: String, focus_pending: bool },
}

enum Msg {
    Log(String),
    Done { failed: Vec<String>, show_failed_dialog: bool },
}

struct Layout {
    title_pos: Pos2,
    sub_y: f32,
    folder_label_y: f32,
    mods_label_y: f32,
    log_label_y: f32,
    path_card: Rect,
    log_card: Rect,
    list: Rect,
    browse: Rect,
    menu: [Rect; 6], // install, uninstall, ue4ss, add, launch, copy
    github: Rect,
    logo: Rect,
}

#[derive(Default)]
struct Input {
    pos: Option<Pos2>,
    pressed: bool,
    released: bool,
    wheel: f32,
}

const ROW_H: f32 = 64.0;
const ROW_GAP: f32 = 8.0;
const LIST_PAD: f32 = 3.0;

pub struct App {
    cfg: Config,
    items: Vec<ModItem>,
    path: String,
    log: Vec<(String, Color32)>,
    busy: bool,

    hot: Option<W>,
    captured: Option<W>,
    list: ListState,
    copy_until: Option<Instant>,
    dialog: Option<Dialog>,

    intro: Option<Intro>,
    intro_started: bool,
    hwnd: Option<isize>,
    titlebar_styled: bool,

    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    motes: Vec<Mote>,
    start: Instant,
    logo: Option<TextureHandle>,
    version_text: String,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        let cfg = config::load_config();
        let (tx, rx) = channel();

        let mut rnd = DotNetRandom::new(11);
        let motes = (0..34)
            .map(|_| Mote {
                x: rnd.next_double() as f32,
                y: rnd.next_double() as f32,
                r: 1.0 + rnd.next_double() as f32 * 2.2,
                speed: 0.004 + rnd.next_double() as f32 * 0.012,
                phase: rnd.next_double() as f32 * 6.28,
                alpha: 40 + rnd.next_below(90),
            })
            .collect();

        let logo = image::load_from_memory(LOGO_PNG).ok().map(|img| {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            cc.egui_ctx.load_texture("badsignal-logo", ci, egui::TextureOptions::LINEAR)
        });

        let v: Vec<&str> = env!("CARGO_PKG_VERSION").split('.').collect();
        let version_text = format!("v{}.{}.{}", v[0], v[1], v.get(2).copied().unwrap_or("0"));

        let mut app = Self {
            cfg,
            items: Vec::new(),
            path: String::new(),
            log: Vec::new(),
            busy: false,
            hot: None,
            captured: None,
            list: ListState::default(),
            copy_until: None,
            dialog: None,
            intro: None,
            intro_started: false,
            hwnd: None,
            titlebar_styled: false,
            tx,
            rx,
            motes,
            start: Instant::now(),
            logo,
            version_text,
        };
        app.refresh_list();
        match locator::find_win64(&app.cfg.game_folder_name) {
            Some(found) => {
                app.path = found.to_string_lossy().into_owned();
                app.log_line(&format!("Found game: {}", app.path));
            }
            None => app.log_line("Could not auto-detect the game. Use Browse… to pick the Win64 folder."),
        }
        app.log_line("Tip: run the game once after installing the loader so UE4SS generates its folders.");
        app
    }

    // ── log ──
    fn log_line(&mut self, s: &str) {
        log_to_file(s);
        self.log.push((s.to_string(), log_color(s)));
    }

    // ── mods list ──
    fn refresh_list(&mut self) {
        let old: Vec<bool> = self.items.iter().map(|i| i.checked).collect();
        self.items = self
            .cfg
            .mods
            .iter()
            .enumerate()
            .map(|(i, m)| ModItem {
                name: m.name.clone(),
                note: m.note.clone().unwrap_or_default(),
                repo: m.repo.clone(),
                checked: old.get(i).copied().unwrap_or(true),
            })
            .collect();
        if let Some(s) = self.list.selected {
            if s >= self.items.len() {
                self.list.selected = None;
            }
        }
    }

    // ── layout (logical pixels) ──
    fn compute_layout(&self, painter: &Painter, w: i32, h: i32) -> Layout {
        let (w, h) = (w as f32, h as f32);
        const M: f32 = 32.0;
        let title_h = galley(painter, TITLE_TEXT, hand(44.0), CREAM).size().y;
        let sub_h = galley(painter, "Ag", hand(20.0), CREAM).size().y;

        let title_pos = pos2(M, 14.0);
        let sub_y = title_pos.y + title_h + 2.0;
        let mut y = (sub_y + sub_h).floor() + 4.0;

        let folder_label_y = y;
        y += 26.0;

        // game folder row
        const BROWSE_W: f32 = 160.0;
        const ROW: f32 = 48.0;
        let path_card = Rect::from_min_size(pos2(M, y), vec2(w - M * 2.0 - BROWSE_W - 14.0, ROW));
        let browse = Rect::from_min_size(pos2(w - M - BROWSE_W, y - 3.0), vec2(BROWSE_W, ROW + 6.0));
        y += ROW + 24.0;

        let body_top = y;
        let body_bottom = h - 28.0;

        // right column: the staggered menu buttons
        const RIGHT_W: f32 = 320.0;
        let col_x = w - M - RIGHT_W;
        let stagger = [12.0, 42.0, 0.0, 34.0, 14.0, 44.0];
        let gap = 12.0;
        const BADGE_CLEARANCE: f32 = 58.0; // keep the menu column clear of the GitHub badge, bottom-right
        let menu_bottom = body_bottom - BADGE_CLEARANCE;
        let bh = (((menu_bottom - body_top - gap * 5.0) / 6.0).floor()).clamp(42.0, 58.0);
        let mut menu = [Rect::NOTHING; 6];
        for (i, m) in menu.iter_mut().enumerate() {
            *m = Rect::from_min_size(
                pos2(col_x + stagger[i], body_top + i as f32 * (bh + gap)),
                vec2(RIGHT_W - 52.0, bh),
            );
        }

        // left column: mods + log
        let lx = M;
        let lw = col_x - 26.0 - M;
        let mods_label_y = body_top;
        let list_top = body_top + 32.0;
        let ideal = (110.0f32)
            .max(self.items.len() as f32 * (ROW_H + ROW_GAP) - ROW_GAP + LIST_PAD * 2.0)
            .max(110.0);
        let cap = ((body_bottom - list_top) * 0.55).floor();
        let list_h = (110.0f32).max(ideal.min(cap));
        let list = Rect::from_min_size(pos2(lx, list_top), vec2(lw, list_h));

        let log_label_y = list_top + list_h + 12.0;
        let log_top = log_label_y.floor() + 32.0;
        let log_card = Rect::from_min_size(pos2(lx, log_top), vec2(lw, (80.0f32).max(body_bottom - log_top)));

        // BadSignal Software logo (icon only) + a small "GitHub" button next to it, bottom-right corner
        const BADGE_H: f32 = 34.0;
        const ICON_W: f32 = 34.0;
        const BTN_W: f32 = 92.0;
        const PAIR_GAP: f32 = 10.0;
        let pair_right = w - M;
        let pair_bottom = h - 16.0;
        let github = Rect::from_min_size(pos2(pair_right - BTN_W, pair_bottom - BADGE_H), vec2(BTN_W, BADGE_H));
        let logo = Rect::from_min_size(
            pos2(pair_right - BTN_W - PAIR_GAP - ICON_W, pair_bottom - BADGE_H),
            vec2(ICON_W, BADGE_H),
        );

        Layout {
            title_pos,
            sub_y,
            folder_label_y,
            mods_label_y,
            log_label_y,
            path_card,
            log_card,
            list,
            browse,
            menu,
            github,
            logo,
        }
    }

    // ───────────────────────── input ─────────────────────────
    fn widget_list(&self, l: &Layout) -> Vec<WRt> {
        let b = !self.busy;
        vec![
            WRt { id: W::List, bounds: l.list, enabled: true },
            WRt { id: W::Browse, bounds: l.browse, enabled: true },
            WRt { id: W::Install, bounds: l.menu[0], enabled: b },
            WRt { id: W::Uninstall, bounds: l.menu[1], enabled: b },
            WRt { id: W::Ue4ss, bounds: l.menu[2], enabled: b },
            WRt { id: W::Add, bounds: l.menu[3], enabled: b },
            WRt { id: W::Launch, bounds: l.menu[4], enabled: true },
            WRt { id: W::Copy, bounds: l.menu[5], enabled: true },
            WRt { id: W::Logo, bounds: l.logo, enabled: true },
            WRt { id: W::Github, bounds: l.github, enabled: true },
        ]
    }

    fn read_input(ctx: &Context, origin: Pos2) -> Input {
        ctx.input(|i| Input {
            pos: i.pointer.latest_pos().map(|p| {
                let q = p - origin.to_vec2();
                pos2(q.x.floor(), q.y.floor())
            }),
            pressed: i.pointer.button_pressed(egui::PointerButton::Primary),
            released: i.pointer.button_released(egui::PointerButton::Primary),
            wheel: i.smooth_scroll_delta.y,
        })
    }

    fn hit(ws: &[WRt], p: Pos2) -> Option<W> {
        ws.iter().rev().find(|w| w.bounds.contains(p)).map(|w| w.id)
    }

    fn list_content_h(&self) -> f32 {
        if self.items.is_empty() {
            0.0
        } else {
            self.items.len() as f32 * (ROW_H + ROW_GAP) - ROW_GAP + LIST_PAD * 2.0
        }
    }
    fn list_max_scroll(&self, b: Rect) -> f32 {
        (self.list_content_h() - b.height()).max(0.0)
    }
    fn list_row_rect(&self, b: Rect, i: usize) -> Rect {
        let bar = if self.list_max_scroll(b) > 0.0 { 14.0 } else { 0.0 };
        Rect::from_min_size(
            pos2(b.min.x + LIST_PAD, b.min.y + LIST_PAD + i as f32 * (ROW_H + ROW_GAP) - self.list.scroll),
            vec2(b.width() - LIST_PAD * 2.0 - bar, ROW_H),
        )
    }
    fn list_thumb(&self, b: Rect) -> Rect {
        let track_y = b.min.y + 4.0;
        let track_h = b.height() - 8.0;
        let content = self.list_content_h().max(1.0);
        let thumb_h = (track_h * b.height() / content).floor().max(36.0);
        let max = self.list_max_scroll(b);
        let thumb_y = track_y + if max == 0.0 { 0.0 } else { ((track_h - thumb_h) * self.list.scroll / max).floor() };
        Rect::from_min_size(pos2(b.max.x - 10.0, thumb_y), vec2(6.0, thumb_h))
    }
    fn list_row_at(&self, b: Rect, p: Pos2) -> Option<usize> {
        (0..self.items.len()).find(|&i| self.list_row_rect(b, i).contains(p))
    }

    /// Mouse handling shared by the main window and the dialogs. Returns the widgets that were clicked.
    fn process_input(&mut self, ws: &[WRt], inp: &Input) -> Vec<W> {
        let mut clicks = Vec::new();
        let list_b = ws.iter().find(|w| w.id == W::List).map(|w| w.bounds);

        // move
        if let Some(cap) = self.captured {
            if cap == W::List && self.list.dragging {
                if let (Some(p), Some(b)) = (inp.pos, list_b) {
                    let track_y = b.min.y + 4.0;
                    let track_h = b.height() - 8.0;
                    let span = (track_h - self.list_thumb(b).height()).max(1.0);
                    let new_y = p.y - self.list.drag_dy - track_y;
                    self.list.scroll = (new_y * self.list_max_scroll(b) / span).clamp(0.0, self.list_max_scroll(b));
                }
            }
        } else {
            self.hot = inp.pos.and_then(|p| Self::hit(ws, p));
            self.list.hot_row = match (self.hot, inp.pos, list_b) {
                (Some(W::List), Some(p), Some(b)) => self.list_row_at(b, p),
                _ => None,
            };
        }

        // wheel
        if let (Some(p), Some(b)) = (inp.pos, list_b) {
            if Self::hit(ws, p) == Some(W::List) && inp.wheel != 0.0 {
                let max = self.list_max_scroll(b);
                self.list.scroll = (self.list.scroll - inp.wheel).clamp(0.0, max);
            }
        }

        // press
        if inp.pressed {
            if let Some(p) = inp.pos {
                if let Some(id) = Self::hit(ws, p) {
                    let wr = ws.iter().find(|w| w.id == id).unwrap();
                    if wr.enabled {
                        self.captured = Some(id);
                        if id == W::List {
                            let b = wr.bounds;
                            let bar = self.list_max_scroll(b) > 0.0;
                            let thumb = self.list_thumb(b).expand2(vec2(8.0, 4.0));
                            if bar && thumb.contains(p) {
                                self.list.dragging = true;
                                self.list.drag_dy = p.y - self.list_thumb(b).min.y;
                            } else if let Some(i) = self.list_row_at(b, p) {
                                self.list.selected = Some(i);
                                self.items[i].checked = !self.items[i].checked;
                            }
                        }
                    }
                }
            }
        }

        // release
        if inp.released {
            if let Some(cap) = self.captured.take() {
                if cap == W::List {
                    self.list.dragging = false;
                } else if let (Some(p), Some(wr)) = (inp.pos, ws.iter().find(|w| w.id == cap)) {
                    if wr.enabled && wr.bounds.contains(p) {
                        clicks.push(cap);
                    }
                }
                self.hot = inp.pos.and_then(|p| Self::hit(ws, p));
            }
        }

        if inp.pos.is_none() && self.captured.is_none() {
            self.hot = None;
            self.list.hot_row = None;
        }
        clicks
    }

    // ───────────────────────── painting ─────────────────────────
    fn paint_background(&self, painter: &Painter, rect: Rect, t: f32) {
        let p = painter.with_clip_rect(rect);
        let (w, h) = (rect.width(), rect.height());
        let s = w.max(h * 1.4);
        let at = |fx: f32, fy: f32| (rect.min.x + w * fx, rect.min.y + h * fy);

        vertical_gradient(&p, rect, BG_TOP, BG_BOTTOM);

        // warm window light + violet night haze
        let g = |fx: f32, fy: f32, rad: f32, c: Color32, a: i32| {
            let (x, y) = at(fx, fy);
            glow(&p, x, y, s * rad, c, a);
        };
        g(0.55, 0.50, 0.34, Color32::from_rgb(150, 90, 50), 38);
        g(0.90, 0.76, 0.32, Color32::from_rgb(70, 60, 170), 90);
        g(0.78, 0.10, 0.20, Color32::from_rgb(90, 70, 160), 55);

        // red paper lanterns
        let red = Color32::from_rgb(214, 40, 28);
        let hot_red = Color32::from_rgb(255, 96, 52);
        g(0.10, 0.30, 0.20, red, 150);
        g(0.10, 0.30, 0.10, hot_red, 150);
        g(0.36, 0.10, 0.12, red, 130);
        g(0.36, 0.10, 0.06, hot_red, 120);
        g(0.80, 0.36, 0.11, red, 70);

        // candle glow, bottom left
        g(0.05, 0.84, 0.17, Color32::from_rgb(255, 150, 40), 120);
        g(0.05, 0.84, 0.07, Color32::from_rgb(255, 210, 120), 110);

        // vignette
        vignette(&p, rect.expand(2.0), rgba(8, 4, 12, 150));

        // drifting dust motes
        for m in &self.motes {
            let x = rect.min.x + (m.x + 0.015 * (t * 0.6 + m.phase).sin()) * w;
            let y = rect.min.y + (((m.y - t * m.speed) % 1.0) + 1.0) % 1.0 * h;
            let tw = 0.55 + 0.45 * (t * 1.3 + m.phase * 3.0).sin();
            let a = (m.alpha as f32 * tw) as i32;
            p.circle_filled(pos2(x, y), m.r * 2.2, rgba(255, 214, 150, (a / 4).clamp(0, 255) as u8));
            p.circle_filled(pos2(x, y), m.r, rgba(255, 226, 170, a.clamp(0, 255) as u8));
        }
    }

    fn paint_scene(&self, painter: &Painter, l: &Layout, t: f32, path_focused: bool) {
        let title_font = hand(44.0);
        let sub_font = hand(20.0);
        let label_font = button_face(19.0);
        let tp = l.title_pos;

        // title (soft shadow + white), with a candle flame flickering above the "i" of "Light"
        text_at(painter, tp + vec2(3.0, 4.0), TITLE_TEXT, title_font.clone(), rgba(0, 0, 0, 110));
        text_at(painter, tp, TITLE_TEXT, title_font.clone(), Color32::WHITE);

        let line_h = galley(painter, TITLE_TEXT, title_font.clone(), Color32::WHITE).size().y;
        let w_l = galley(painter, "L", title_font.clone(), Color32::WHITE).size().x;
        let w_li = galley(painter, "L\u{131}", title_font.clone(), Color32::WHITE).size().x;
        let fx = tp.x + (w_l + w_li) / 2.0;
        let fh = line_h * 0.30 * (1.0 + 0.07 * (t * 9.0).sin() + 0.04 * (t * 23.0 + 1.0).sin());
        let fw = line_h * 0.30 * 0.42;
        let f_base = tp.y + line_h * 0.31; // sits where the i's dot would be
        let sway = 1.6 * (t * 5.0).sin();
        glow(painter, fx, f_base - fh * 0.4, fh * 1.7, Color32::from_rgb(255, 160, 50), 85);
        flame(painter, fx, f_base, fw, fh, sway, Color32::from_rgb(255, 176, 56));
        flame(painter, fx, f_base - 1.0, fw * 0.5, fh * 0.55, sway * 0.5, Color32::from_rgb(255, 236, 170));

        // subtitle
        let sub = if self.busy { "mod injector  ·  tidying up your mods…" } else { "mod injector" };
        text_at(painter, pos2(tp.x + 4.0, l.sub_y), sub, sub_font, Color32::from_rgb(205, 198, 244));

        // version, top right
        if !self.version_text.is_empty() {
            let vf = button_face(13.0);
            let size = galley(painter, &self.version_text, vf.clone(), MUTED).size();
            let right = painter.clip_rect().max.x;
            text_at(painter, pos2(right - 32.0 - size.x, 14.0), &self.version_text, vf, MUTED);
        }

        // section labels
        text_at(painter, pos2(l.path_card.min.x + 6.0, l.folder_label_y), "game folder  (…\\Binaries\\Win64)", label_font.clone(), CREAM_DIM);
        text_at(painter, pos2(l.list.min.x + 6.0, l.mods_label_y), "mods", label_font.clone(), CREAM_DIM);
        text_at(painter, pos2(l.log_card.min.x + 6.0, l.log_label_y), "log", label_font, CREAM_DIM);

        // cards behind the native text boxes
        card_panel(painter, l.path_card, 22.0, path_focused);
        card_panel(painter, l.log_card, 22.0, false);
    }

    /// Chunky pastel button with a cream outline, like the main-menu buttons.
    #[allow(clippy::too_many_arguments)]
    fn paint_button(&self, painter: &Painter, id: W, b: Rect, text: &str, fill_c: Color32, tilt: f32, font_size: f32, enabled: bool) {
        let hot = self.hot == Some(id);
        let pressed = self.captured == Some(id);
        let (cx, cy) = (b.center().x, b.center().y);
        let (w, h) = (b.width() - 10.0, b.height() - 10.0); // leave room for shadow / hover growth
        let fsize = fit_button(painter, text, font_size, w - 40.0);

        let scale = if !enabled { 1.0 } else if pressed { 0.97 } else if hot { 1.04 } else { 1.0 };
        let tilt = if hot && enabled { tilt * 0.3 } else { tilt };

        // corner radii vary a little per button (stable per label)
        let seed: i32 = text.chars().map(|c| c as i32).sum();
        let mut rnd = DotNetRandom::new(seed);
        let mut radius = || h * (0.30 + 0.16 * rnd.next_double() as f32);
        let radii = [radius(), radius(), radius(), radius()];

        let xf = Xf::new(pos2(cx, cy + if pressed && enabled { 2.0 } else { 0.0 }), tilt, scale);
        let rect = Rect::from_min_size(pos2(-w / 2.0, -h / 2.0), vec2(w, h));

        // soft drop shadow
        let sh = Rect::from_min_size(rect.min + vec2(0.0, 5.0), rect.size());
        fill(painter, xf.all(&rounded_pts(sh, radii)), rgba(0, 0, 0, if enabled { 80 } else { 40 }));

        // thick cream outline
        let outline_c = if !enabled { mix(CREAM, BG_BOTTOM, 0.55) } else if hot { Color32::WHITE } else { CREAM };
        fill(painter, xf.all(&rounded_pts(rect, radii)), outline_c);

        // coloured face with a lighter top band
        const BW: f32 = 5.0;
        let inner = rect.shrink(BW);
        let face = if !enabled {
            mix(fill_c, Color32::from_rgb(70, 58, 72), 0.65)
        } else if pressed {
            darken(fill_c, 0.92)
        } else if hot {
            mix(fill_c, Color32::WHITE, 0.10)
        } else {
            fill_c
        };
        let inner_pts = rounded_pts(inner, radii.map(|r| r - BW));
        fill(painter, xf.all(&inner_pts), face);
        let band = clip_above(&inner_pts, inner.min.y + inner.height() * 0.48);
        if band.len() >= 3 {
            fill(painter, xf.all(&band), rgba(255, 255, 255, if enabled { 46 } else { 20 }));
        }

        // lettering with a soft shadow
        let sh_col = alpha(darken(fill_c, 0.45), if enabled { 120 } else { 60 });
        text_centered_xf(painter, xf, pos2(0.0, 2.0), text, button_face(fsize), sh_col, tilt);
        let txt_col = if enabled { CREAM } else { rgba(255, 249, 238, 150) };
        text_centered_xf(painter, xf, pos2(0.0, 0.0), text, button_face(fsize), txt_col, tilt);
    }

    fn paint_logo(&self, painter: &Painter, b: Rect) {
        let Some(tex) = &self.logo else { return };
        let hot = self.hot == Some(W::Logo);
        let pressed = self.captured == Some(W::Logo);
        let scale = if pressed { 0.95 } else if hot { 1.05 } else { 1.0 };
        let c = b.center();
        if hot {
            glow(painter, c.x, c.y, b.width() * 0.9 * scale, Color32::from_rgb(255, 230, 180), 60);
        }
        let r = Rect::from_center_size(c, b.size() * scale);
        painter.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }

    fn paint_list(&self, painter: &Painter, b: Rect) {
        let p = painter.with_clip_rect(b.intersect(painter.clip_rect()));
        let name_font = button_face(19.0);
        let sub_font = button_face(12.5);
        let name_h = galley(&p, "Ag", name_font.clone(), CREAM).size().y + 2.0;

        for (i, it) in self.items.iter().enumerate() {
            let r = self.list_row_rect(b, i);
            if r.max.y < b.min.y || r.min.y > b.max.y {
                continue;
            }
            let sel = self.list.selected == Some(i);
            let hot = self.list.hot_row == Some(i);

            let mut rnd = DotNetRandom::new(i as i32 * 31 + 7);
            let mut c = || 16.0 + 8.0 * rnd.next_double() as f32;
            let radii = [c(), c(), c(), c()];

            let card_fill = if hot { rgba(58, 42, 60, 246) } else { rgba(41, 29, 43, 240) };
            fill(&p, rounded_pts(r, radii), card_fill);
            let (pen, wdt) = if sel { (CREAM, 3.0) } else { (alpha(CREAM_DIM, 110), 2.0) };
            outline(&p, rounded_pts(r, radii), pen, wdt);

            // tick-box
            let bx = Rect::from_min_size(pos2(r.min.x + 18.0, r.min.y + (r.height() - 30.0) / 2.0), vec2(30.0, 30.0));
            fill(&p, rounded_uniform(bx, 10.0), if it.checked { VIOLET } else { Color32::from_rgb(30, 21, 32) });
            outline(&p, rounded_uniform(bx, 10.0), CREAM, 2.5);
            if it.checked {
                let pts = vec![
                    pos2(bx.min.x + 7.5, bx.min.y + 15.5),
                    pos2(bx.min.x + 13.0, bx.min.y + 21.0),
                    pos2(bx.min.x + 23.0, bx.min.y + 9.0),
                ];
                for q in &pts {
                    p.circle_filled(*q, 1.8, Color32::WHITE);
                }
                p.add(egui::Shape::line(pts, egui::Stroke::new(3.6, Color32::WHITE)));
            }

            // name + note (selected card also shows the repo, like the old note line)
            let tx = r.min.x + 66.0;
            let tw = r.max.x - tx - 14.0;
            text_ellipsized(&p, pos2(tx, r.min.y + 7.0), tw, &it.name, name_font.clone(), CREAM);
            let sub = if sel && !it.repo.is_empty() {
                if !it.note.is_empty() { format!("{}  –  {}", it.repo, it.note) } else { it.repo.clone() }
            } else {
                it.note.clone()
            };
            text_ellipsized(&p, pos2(tx, r.min.y + 7.0 + name_h), tw, &sub, sub_font.clone(), if sel { CREAM_DIM } else { MUTED });
        }

        if self.list_max_scroll(b) > 0.0 {
            fill(&p, rounded_uniform(self.list_thumb(b), 3.0), alpha(CREAM_DIM, 150));
        }
    }

    // ───────────────────────── actions ─────────────────────────
    fn info(&mut self, text: &str, title: &str) {
        self.dialog = Some(Dialog::Info { title: title.to_string(), text: text.to_string() });
    }

    fn set_busy(&mut self, b: bool) {
        self.busy = b;
    }

    fn game_folder(&mut self) -> Option<PathBuf> {
        let p = PathBuf::from(self.path.trim());
        if self.path.trim().is_empty() || !p.is_dir() {
            self.info("Pick a valid game Win64 folder first.", "Light Up The Town");
            return None;
        }
        Some(p)
    }

    fn run(&mut self, ctx: &Context, install: bool) {
        let Some(win64) = self.game_folder() else { return };
        if platform::game_running() {
            self.info("Close the game before installing or removing mods.", "Light Up The Town");
            return;
        }
        let selected: Vec<ModDef> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.checked)
            .map(|(i, _)| self.cfg.mods[i].clone())
            .collect();
        if selected.is_empty() {
            self.info("Tick at least one mod.", "Light Up The Town");
            return;
        }
        self.set_busy(true);
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let branch = self.cfg.branch.clone();
        std::thread::spawn(move || {
            let logger = make_logger(&tx, &ctx);
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut inst = Installer::new(&win64, logger.clone());
                if install {
                    if let Err(e) = inst.ensure_ue4ss(false) {
                        logger(&format!("ERROR (UE4SS): {e}"));
                    }
                }
                let mut ok: Vec<String> = Vec::new();
                let mut failed: Vec<String> = Vec::new();
                for m in &selected {
                    let r = if install { inst.install(m, &branch) } else { inst.uninstall(m) };
                    match r {
                        Ok(()) => ok.push(m.name.clone()),
                        Err(e) => {
                            logger(&format!("ERROR ({}): {e}", m.name));
                            failed.push(m.name.clone());
                        }
                    }
                }
                logger("----- Summary -----");
                for n in &ok {
                    logger(&format!("OK:     {n}"));
                }
                for n in &failed {
                    logger(&format!("FAILED: {n}"));
                }
                failed
            }));
            let failed = outcome.unwrap_or_default();
            let show = !failed.is_empty();
            let _ = tx.send(Msg::Done { failed, show_failed_dialog: show });
            ctx.request_repaint();
        });
    }

    fn run_ue4ss(&mut self, ctx: &Context) {
        let Some(win64) = self.game_folder() else { return };
        if platform::game_running() {
            self.info("Close the game first.", "Light Up The Town");
            return;
        }
        self.set_busy(true);
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let logger = make_logger(&tx, &ctx);
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let inst = Installer::new(&win64, logger.clone());
                if let Err(e) = inst.ensure_ue4ss(true) {
                    logger(&format!("ERROR (UE4SS): {e}"));
                }
            }));
            let _ = tx.send(Msg::Done { failed: Vec::new(), show_failed_dialog: false });
            ctx.request_repaint();
        });
    }

    fn add_repo(&mut self, url: &str) {
        if url.trim().is_empty() {
            return;
        }
        let re = regex::Regex::new(r"(?:github\.com/)?([\w.\-]+/[\w.\-]+?)(?:\.git)?/?$").unwrap();
        match re.captures(url) {
            None => self.info("Couldn't parse that repo.", "Light Up The Town"),
            Some(m) => {
                let repo = m[1].to_string();
                let short = repo.split('/').nth(1).unwrap_or(&repo).replace('-', " ");
                self.cfg.mods.push(ModDef {
                    name: short,
                    repo,
                    note: Some("Custom repo".into()),
                    requires_python: false,
                    folder: None,
                });
                self.refresh_list();
            }
        }
    }

    fn handle_click(&mut self, ctx: &Context, w: W) {
        match w {
            W::Browse => {
                if let Some(p) = platform::pick_folder("Select the Win64 folder of Light Up The Town") {
                    self.path = p.to_string_lossy().into_owned();
                }
            }
            W::Install => self.run(ctx, true),
            W::Uninstall => self.run(ctx, false),
            W::Ue4ss => self.run_ue4ss(ctx),
            W::Add => {
                self.dialog = Some(Dialog::Prompt {
                    title: "Add repo".into(),
                    label: "GitHub repo (owner/repo or full URL):".into(),
                    input: String::new(),
                    focus_pending: true,
                });
            }
            W::Launch => platform::open_url(&format!("steam://rungameid/{}", self.cfg.steam_app_id)),
            W::Copy => {
                if !self.log.is_empty() {
                    let text = self.log.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>().join("\n");
                    ctx.copy_text(text);
                    self.copy_until = Some(Instant::now() + Duration::from_millis(1400));
                }
            }
            W::Logo => platform::open_url(GITHUB_ORG),
            W::Github => platform::open_url(GITHUB_PAGE),
            _ => {}
        }
    }

    fn drain_messages(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Log(s) => self.log.push((s.clone(), log_color(&s))),
                Msg::Done { failed, show_failed_dialog } => {
                    self.set_busy(false);
                    if show_failed_dialog {
                        let text = format!(
                            "These did NOT install:\n\n{}\n\nSee the log window for the reason.",
                            failed.join("\n")
                        );
                        self.info(&text, "Some mods failed");
                    }
                }
            }
        }
    }

    // ───────────────────────── dialogs (replace the grey MessageBox / prompt) ─────────────────────────
    /// Returns `Some(Some(text))` when a prompt was accepted, `Some(None)` when any dialog closed otherwise.
    fn show_dialog(&mut self, ctx: &Context, screen: Rect, t: f32) -> Option<Option<String>> {
        const TITLE_H: f32 = 30.0;
        let mut dialog = self.dialog.take()?;
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("cozy_dialog"));
        let painter = ctx.layer_painter(layer);

        // measure → size
        let (title, w_logical, client_h) = match &dialog {
            Dialog::Info { title, text } => {
                const W_: f32 = 500.0;
                let font = button_face(15.0);
                let mut job = egui::text::LayoutJob::single_section(
                    text.clone(),
                    egui::TextFormat::simple(font, CREAM),
                );
                job.wrap.max_width = W_ - 80.0;
                let text_h = painter.layout_job(job).size().y.ceil() + 4.0;
                (title.clone(), W_, 30.0 + text_h + 28.0 + 50.0 + 28.0)
            }
            Dialog::Prompt { title, .. } => {
                const W_: f32 = 540.0;
                let label_h = galley(&painter, "Ag", button_face(20.0), CREAM).size().y;
                let card_y = 24.0 + label_h + 10.0;
                (title.clone(), W_, card_y + 48.0 + 24.0 + 50.0 + 26.0)
            }
        };
        let win = Rect::from_center_size(screen.center(), vec2(w_logical, client_h + TITLE_H));
        let win = Rect::from_min_size(pos2(win.min.x.floor(), win.min.y.floor()), win.size());
        let client = Rect::from_min_max(win.min + vec2(0.0, TITLE_H), win.max);

        // swallow input for everything beneath
        egui::Area::new(egui::Id::new("cozy_dialog_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.allocate_rect(screen, Sense::click_and_drag());
            });

        painter.rect_filled(screen, 0.0, rgba(0, 0, 0, 150));
        painter.rect_filled(win.expand(1.0), 0.0, alpha(CREAM_DIM, 90));
        // faux title bar
        painter.rect_filled(Rect::from_min_max(win.min, pos2(win.max.x, win.min.y + TITLE_H)), 0.0, BG_TOP);
        text_at(&painter, win.min + vec2(12.0, 5.0), &title, button_face(14.0), CREAM);
        self.paint_background(&painter, client, t);

        let mut result: Option<Option<String>> = None;
        let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));

        let mut ws: Vec<WRt> = Vec::new();
        match &mut dialog {
            Dialog::Info { text, .. } => {
                let ok = Rect::from_min_size(client.min + vec2((w_logical - 180.0) / 2.0, client_h - 28.0 - 50.0), vec2(180.0, 50.0));
                ws.push(WRt { id: W::DlgOk, bounds: ok, enabled: true });
                let mut job = egui::text::LayoutJob::single_section(text.clone(), egui::TextFormat::simple(button_face(15.0), CREAM));
                job.wrap.max_width = w_logical - 80.0;
                let g = painter.layout_job(job);
                painter.galley(client.min + vec2(40.0, 30.0), g, CREAM);
                if enter || escape {
                    result = Some(None);
                }
            }
            Dialog::Prompt { label, input, focus_pending, .. } => {
                let label_font = button_face(20.0);
                let label_h = galley(&painter, "Ag", label_font.clone(), CREAM).size().y;
                let card_y = 24.0 + label_h + 10.0;
                let card = Rect::from_min_size(client.min + vec2(32.0, card_y), vec2(w_logical - 64.0, 48.0));
                let btn_y = card.max.y + 24.0 - client.min.y;
                let ok = Rect::from_min_size(client.min + vec2(w_logical - 32.0 - 170.0, btn_y), vec2(170.0, 50.0));
                let cancel = Rect::from_min_size(client.min + vec2(w_logical - 32.0 - 170.0 - 14.0 - 150.0, btn_y), vec2(150.0, 50.0));
                ws.push(WRt { id: W::DlgCancel, bounds: cancel, enabled: true });
                ws.push(WRt { id: W::DlgOk, bounds: ok, enabled: true });

                text_at(&painter, client.min + vec2(32.0, 24.0), label, label_font, CREAM);
                let tb_id = egui::Id::new("cozy_prompt_box");
                let focused = ctx.memory(|m| m.has_focus(tb_id));
                card_panel(&painter, card, 20.0, focused);
                let edit_rect = Rect::from_min_size(card.min + vec2(20.0, 0.0), vec2(card.width() - 40.0, card.height()));
                egui::Area::new(egui::Id::new("cozy_prompt_area"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(edit_rect.min)
                    .show(ctx, |ui| {
                        ui.set_clip_rect(edit_rect);
                        let te = egui::TextEdit::singleline(input)
                            .id(tb_id)
                            .frame(egui::Frame::NONE)
                            .font(button_face(15.5))
                            .align(egui::Align2::LEFT_CENTER)
                            .text_color(CREAM)
                            .desired_width(edit_rect.width());
                        let resp = ui.add_sized(edit_rect.size(), te);
                        if *focus_pending {
                            resp.request_focus();
                            *focus_pending = false;
                        }
                    });
                if enter {
                    result = Some(Some(input.clone()));
                } else if escape {
                    result = Some(None);
                }
            }
        }

        // buttons
        let inp = Self::read_input(ctx, Pos2::ZERO);
        let clicks = self.process_input(&ws, &inp);
        for wr in &ws {
            let (text, fill_c, tilt) = match wr.id {
                W::DlgOk => ("ok", VIOLET, -1.2),
                _ => ("cancel", TAN, 1.2),
            };
            self.paint_button(&painter, wr.id, wr.bounds, text, fill_c, tilt, 20.0, true);
        }
        for c in clicks {
            match (c, &dialog) {
                (W::DlgOk, Dialog::Prompt { input, .. }) => result = Some(Some(input.clone())),
                (W::DlgOk, _) => result = Some(None),
                (W::DlgCancel, _) => result = Some(None),
                _ => {}
            }
        }

        if result.is_none() {
            self.dialog = Some(dialog);
        } else {
            self.captured = None;
            self.hot = None;
        }
        result
    }
}

fn make_logger(tx: &Sender<Msg>, ctx: &Context) -> Logger {
    let tx = tx.clone();
    let ctx = ctx.clone();
    Arc::new(move |s: &str| {
        log_to_file(s);
        let _ = tx.send(Msg::Log(s.to_string()));
        ctx.request_repaint();
    })
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = BG_TOP;
        [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
    }

    fn ui(&mut self, root_ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = &root_ui.ctx().clone();
        // window handle (Windows only): dark title bar + the intro clip's host
        if self.hwnd.is_none() {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = frame.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    self.hwnd = Some(w.hwnd.get());
                }
            }
        }
        if let (Some(h), false) = (self.hwnd, self.titlebar_styled) {
            self.titlebar_styled = true;
            platform::style_title_bar(h, (BG_TOP.r(), BG_TOP.g(), BG_TOP.b()), (CREAM.r(), CREAM.g(), CREAM.b()));
        }

        self.drain_messages();

        // intro clip: overlays the (already-built) menu, then removes itself
        if let Some(h) = self.hwnd {
            let pending: RefCell<Vec<String>> = RefCell::new(Vec::new());
            let sink = |s: &str| pending.borrow_mut().push(s.to_string());
            if !self.intro_started {
                self.intro_started = true;
                self.intro = Intro::start(h, &sink);
            }
            if let Some(i) = self.intro.as_mut() {
                if i.update(h, &sink) {
                    self.intro = None;
                }
            }
            for s in pending.into_inner() {
                self.log_line(&s);
            }
        }

        let t = self.start.elapsed().as_secs_f32();
        if let Some(until) = self.copy_until {
            if Instant::now() >= until {
                self.copy_until = None;
            }
        }

        let mut dialog_result: Option<Option<String>> = None;
        let mut panel_rect = Rect::NOTHING;

        egui::CentralPanel::default().frame(egui::Frame::NONE).show(root_ui, |ui| {
            let rect = ui.max_rect();
            panel_rect = rect;
            let painter = ui.painter().clone();
            let origin = Pos2::ZERO; // the central panel starts at the window's top-left corner

            let (w, h) = (rect.width().floor() as i32, rect.height().floor() as i32);
            if w < 100 || h < 100 {
                return;
            }
            let layout = self.compute_layout(&painter, w, h);

            // ── input (main window is inert while a dialog is open) ──
            let modal = self.dialog.is_some();
            if !modal {
                let ws = self.widget_list(&layout);
                let inp = Self::read_input(ctx, origin);
                let clicks = self.process_input(&ws, &inp);
                for c in clicks {
                    self.handle_click(ctx, c);
                }
            }

            // ── cursor ──
            if self.busy {
                ctx.set_cursor_icon(CursorIcon::Wait);
            } else if !modal {
                if let Some(id) = self.hot {
                    let hand_cursor = match id {
                        W::List => self.list.hot_row.is_some(),
                        W::Logo => true,
                        _ => self.widget_list(&layout).iter().find(|w| w.id == id).map(|w| w.enabled).unwrap_or(false),
                    };
                    if hand_cursor {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                }
            }

            // ── paint ──
            let path_id = egui::Id::new("path_box");
            let path_focused = ctx.memory(|m| m.has_focus(path_id));
            self.paint_background(&painter, rect, t);
            self.paint_scene(&painter, &layout, t, path_focused);

            // widgets, in the same order the C# canvas painted them
            let tr = |r: Rect| r;
            self.paint_list(&painter, layout.list);
            let en = !self.busy;
            let copy_text = if self.copy_until.is_some() { "copied!" } else { "copy log" };
            self.paint_button(&painter, W::Browse, tr(layout.browse), "browse…", TAN, 1.6, 19.0, true);
            self.paint_button(&painter, W::Install, tr(layout.menu[0]), "install / update", VIOLET, -1.4, 21.0, en);
            self.paint_button(&painter, W::Uninstall, tr(layout.menu[1]), "uninstall", SALMON, 1.2, 21.0, en);
            self.paint_button(&painter, W::Ue4ss, tr(layout.menu[2]), "install / repair ue4ss", OLIVE, -1.0, 21.0, en);
            self.paint_button(&painter, W::Add, tr(layout.menu[3]), "add repo…", TAN, 1.6, 21.0, en);
            self.paint_button(&painter, W::Launch, tr(layout.menu[4]), "launch game", LAVENDER, -1.2, 21.0, true);
            self.paint_button(&painter, W::Copy, tr(layout.menu[5]), copy_text, TAN, 1.0, 21.0, true);
            self.paint_logo(&painter, tr(layout.logo));
            self.paint_button(&painter, W::Github, tr(layout.github), "GitHub", TAN, 0.0, 15.0, true);

            // ── "native" text controls sitting on top of the painted cards ──
            let path_rect = {
                let r = tr(layout.path_card);
                Rect::from_min_size(r.min + vec2(22.0, 0.0), vec2(r.width() - 44.0, r.height()))
            };
            ui.scope_builder(egui::UiBuilder::new().max_rect(path_rect), |ui| {
                ui.visuals_mut().selection.bg_fill = alpha(VIOLET, 140);
                let te = egui::TextEdit::singleline(&mut self.path)
                    .id(path_id)
                    .frame(egui::Frame::NONE)
                    .font(button_face(15.0))
                    .align(egui::Align2::LEFT_CENTER)
                    .text_color(CREAM)
                    .hint_text(egui::RichText::new("…\\Binaries\\Win64").color(MUTED))
                    .desired_width(path_rect.width());
                ui.add_sized(path_rect.size(), te);
            });

            let log_rect = {
                let c = tr(layout.log_card);
                Rect::from_min_size(c.min + vec2(18.0, 14.0), vec2(c.width() - 36.0, c.height() - 28.0))
            };
            ui.scope_builder(egui::UiBuilder::new().max_rect(log_rect), |ui| {
                ui.set_clip_rect(log_rect);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                ui.visuals_mut().widgets.inactive.bg_fill = alpha(CREAM_DIM, 150);
                egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                    ui.set_width(log_rect.width() - 14.0);
                    for (line, col) in &self.log {
                        ui.add(
                            egui::Label::new(egui::RichText::new(line).font(button_face(13.5)).color(*col))
                                .selectable(true),
                        );
                    }
                });
            });
        });

        // dialogs sit above everything
        if self.dialog.is_some() && panel_rect.is_positive() {
            dialog_result = self.show_dialog(ctx, panel_rect, t);
        }
        if let Some(Some(text)) = dialog_result {
            self.add_repo(&text);
        }

        // keep the candle, dust and button wobble animating (the C# canvas ticked every 40 ms)
        ctx.request_repaint_after(Duration::from_millis(40));
    }
}
