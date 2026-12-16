//! The brief logo splash shown before the mod menu.
//!
//! NOTE ON SCOPE: the C# build plays the embedded `intro.mp4` inline via a WPF
//! `MediaElement`. Decoding and playing video inline in an `egui`/`eframe` window needs a
//! real video pipeline (e.g. the `egui_video` crate, which wraps GStreamer) and a
//! GStreamer runtime install on the end user's machine. That's a heavier dependency than
//! the rest of this app needs, so this port shows a themed logo splash with the same
//! "click or press any key to skip" behaviour instead of decoding the mp4.
//!
//! If you do want the literal video back: add `egui_video` behind a `video-intro`
//! feature, extract `assets/intro.mp4` (bytes are easy to embed with `include_bytes!`,
//! exactly like the C# build's embedded resource) to a temp file on startup, and swap
//! `Intro::ui` below for a widget that drives that player. Everything else in this file
//! (the skip handling, the timer, the fade) carries over unchanged.

use eframe::egui;
use std::time::{Duration, Instant};

const MIN_DURATION: Duration = Duration::from_millis(2200);
const FADE_OUT: Duration = Duration::from_millis(350);

pub struct Intro {
    started: Instant,
    skip_requested: bool,
    logo: egui::TextureHandle,
}

impl Intro {
    pub fn new(ctx: &egui::Context) -> Intro {
        let image = load_logo_image();
        let logo = ctx.load_texture("badsignal-logo", image, egui::TextureOptions::LINEAR);
        Intro {
            started: Instant::now(),
            skip_requested: false,
            logo,
        }
    }

    /// Draws the splash and returns `true` once it should be removed.
    pub fn ui(&mut self, ctx: &egui::Context) -> bool {
        let elapsed = self.started.elapsed();

        ctx.input(|i| {
            if i.pointer.any_click() || !i.events.is_empty() {
                self.skip_requested = true;
            }
        });

        let done = self.skip_requested || elapsed >= MIN_DURATION + FADE_OUT;
        if done {
            return true;
        }

        let fade_in = (elapsed.as_secs_f32() / 0.6).min(1.0);
        let fade_out = if elapsed > MIN_DURATION {
            1.0 - ((elapsed - MIN_DURATION).as_secs_f32() / FADE_OUT.as_secs_f32()).min(1.0)
        } else {
            1.0
        };
        let alpha = (fade_in * fade_out).clamp(0.0, 1.0);

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(crate::theme::BG_BOTTOM))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.28);
                    let size = egui::vec2(160.0, 160.0);
                    let tint = egui::Color32::from_white_alpha((alpha * 255.0) as u8);
                    ui.add(egui::Image::new((self.logo.id(), size)).tint(tint));
                    ui.add_space(18.0);
                    ui.label(
                        egui::RichText::new("Light Up The Town")
                            .size(30.0)
                            .color(crate::theme::CREAM.gamma_multiply(alpha)),
                    );
                    ui.label(
                        egui::RichText::new("mod injector")
                            .size(16.0)
                            .color(crate::theme::CREAM_DIM.gamma_multiply(alpha)),
                    );
                    ui.add_space(26.0);
                    ui.label(
                        egui::RichText::new("click anywhere to skip")
                            .size(12.0)
                            .color(crate::theme::MUTED.gamma_multiply(alpha * 0.8)),
                    );
                });
            });

        ctx.request_repaint(); // keep animating the fade
        false
    }
}

fn load_logo_image() -> egui::ColorImage {
    let bytes = include_bytes!("../assets/badsignal-logo.png");
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let img = img.to_rgba8();
            let (w, h) = img.dimensions();
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw())
        }
        Err(_) => egui::ColorImage::new([1, 1], egui::Color32::TRANSPARENT),
    }
}
