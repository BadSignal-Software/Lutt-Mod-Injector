#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod csharp_bridge;
mod events;
mod installer;
mod intro;
mod locator;
mod manifest;
mod process_check;
mod theme;
mod updater;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let icon = load_icon();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Light Up The Town – Mod Injector")
            .with_inner_size([940.0, 740.0])
            .with_min_inner_size([860.0, 660.0])
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        "Light Up The Town – Mod Injector",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}

fn load_icon() -> egui::IconData {
    let bytes = include_bytes!("../assets/badsignal-logo.png");
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let img = img.to_rgba8();
            let (width, height) = img.dimensions();
            egui::IconData {
                rgba: img.into_raw(),
                width,
                height,
            }
        }
        Err(_) => egui::IconData {
            rgba: vec![255, 255, 255, 255],
            width: 1,
            height: 1,
        },
    }
}
