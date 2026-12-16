//! The "Cozy" palette from the original CozyUI.cs, ported to `egui::Color32`, plus a
//! couple of small helpers for drawing the warm, card-panelled look used throughout the
//! window. Pixel-for-pixel parity with the C# build's hand-painted tilted buttons and
//! animated candle flame isn't attempted here (egui doesn't make rotated/animated custom
//! painting cheap) — the goal is the same warm lantern-lit feel, not a bitwise clone.

use eframe::egui::{self, Color32, Rounding, Stroke};

pub const BG_TOP: Color32 = Color32::from_rgb(41, 24, 30);
pub const BG_BOTTOM: Color32 = Color32::from_rgb(22, 15, 32);
pub const CREAM: Color32 = Color32::from_rgb(255, 249, 238);
pub const CREAM_DIM: Color32 = Color32::from_rgb(214, 198, 180);
pub const MUTED: Color32 = Color32::from_rgb(176, 160, 150);
pub const CARD: Color32 = Color32::from_rgb(37, 26, 40);

pub const VIOLET: Color32 = Color32::from_rgb(143, 132, 217); // primary action (install)
pub const LAVENDER: Color32 = Color32::from_rgb(178, 176, 232); // launch game
pub const OLIVE: Color32 = Color32::from_rgb(190, 189, 126); // ue4ss repair
pub const SALMON: Color32 = Color32::from_rgb(217, 152, 136); // uninstall / danger
pub const TAN: Color32 = Color32::from_rgb(201, 184, 160); // secondary / neutral

pub const LOG_HEADER: Color32 = Color32::from_rgb(190, 186, 245);
pub const LOG_ERROR: Color32 = Color32::from_rgb(240, 160, 140);
pub const LOG_WARNING: Color32 = Color32::from_rgb(226, 214, 140);
pub const LOG_OK: Color32 = Color32::from_rgb(172, 214, 156);
pub const LOG_DEFAULT: Color32 = Color32::from_rgb(231, 221, 209);

/// Colours a log line the same way `LogColor` did in MainForm.cs.
pub fn log_color(line: &str) -> Color32 {
    if line.starts_with("===") {
        LOG_HEADER
    } else if line.contains("ERROR") || line.starts_with("FAILED") {
        LOG_ERROR
    } else if line.contains("WARNING") || line.starts_with("NOTE") {
        LOG_WARNING
    } else if line.starts_with("OK:")
        || line.starts_with("Done")
        || line.starts_with("Installed")
        || line.starts_with("Found game")
    {
        LOG_OK
    } else {
        LOG_DEFAULT
    }
}

/// Applies the warm dark palette to egui's global `Visuals`/`Style`. Call once at startup.
pub fn install(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_TOP;
    visuals.window_fill = BG_TOP;
    visuals.extreme_bg_color = CARD;
    visuals.faint_bg_color = CARD;
    visuals.override_text_color = Some(CREAM);
    visuals.widgets.noninteractive.bg_fill = CARD;
    visuals.widgets.inactive.bg_fill = CARD;
    visuals.widgets.inactive.weak_bg_fill = CARD;
    visuals.selection.bg_fill = VIOLET.linear_multiply(0.6);
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    ctx.set_style(style);
}

/// A chunky pill/rounded button filled with `fill`, outlined in cream, matching the
/// game-menu look. Returns the button's `Response` so callers can check `.clicked()`.
pub fn cozy_button(ui: &mut egui::Ui, text: &str, fill: Color32, enabled: bool) -> egui::Response {
    let desired = egui::vec2(ui.available_width(), 46.0);
    let button = egui::Button::new(
        egui::RichText::new(text)
            .color(if enabled { Color32::from_rgb(35, 24, 30) } else { MUTED })
            .strong()
            .size(16.0),
    )
    .rounding(Rounding::same(18.0))
    .fill(if enabled { fill } else { fill.linear_multiply(0.35) })
    .stroke(Stroke::new(2.0, CREAM.linear_multiply(if enabled { 0.9 } else { 0.4 })))
    .min_size(desired);
    ui.add_enabled(enabled, button)
}

/// A card-style frame (rounded, slightly translucent dark panel) matching `Cozy.CardPanel`.
pub fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(CARD)
        .rounding(Rounding::same(16.0))
        .stroke(Stroke::new(1.5, CREAM.linear_multiply(0.25)))
        .inner_margin(egui::Margin::same(12.0))
}
