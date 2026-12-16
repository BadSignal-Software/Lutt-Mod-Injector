// Light Up The Town - Mod Injector (Rust build)
//
// Same job as the original C# build (LuttInjector.exe): finds the game's Win64 folder,
// downloads/merges the mod repos listed in mods.json, installs/repairs the UE4SS
// runtime, and tracks everything it writes so Uninstall is exact. See each module's own
// doc comment for the parts that map 1:1 to the C# source (Program.cs / MainForm.cs /
// Updater.cs), and `app.rs` / `intro.rs` for the parts that are deliberately simplified
// (no literal video playback, no rotated "tilt" buttons -- see intro.rs's doc comment).
//
// This build and the original C# build are meant to ship side by side in the same
// release: this exe as `LuttInjectorRust.exe`, the C# exe unchanged as `LuttInjector.exe`.
// Settings lets the user pick either one; csharp_bridge.rs is the only place that cares
// about the other engine's exe name.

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
            .with_title("Light Up The Town - Mod Injector")
            .with_inner_size([980.0, 760.0])
            .with_min_inner_size([860.0, 660.0])
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        "Light Up The Town - Mod Injector",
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
