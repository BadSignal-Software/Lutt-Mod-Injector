#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod config;
mod installer;
mod intro;
mod locator;
mod platform;
mod rng;
mod theme;

fn install_crash_handler() {
    std::panic::set_hook(Box::new(|info| {
        let crash_log = config::exe_dir().join("LuttInjector-crash.log");
        let details = format!("{info}\n\n{}", std::backtrace::Backtrace::force_capture());
        let _ = std::fs::write(&crash_log, &details);
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".to_string());
        platform::error_box(
            &format!(
                "Light Up The Town Mod Injector hit an error:\n\n{msg}\n\nFull details saved to:\n{}",
                crash_log.display()
            ),
            "LuttInjector",
        );
    }));
}

fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../Assets/app-icon.ico")).ok()?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    Some(egui::IconData { rgba: img.into_raw(), width: w, height: h })
}

fn main() -> eframe::Result {
    install_crash_handler();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Light Up The Town \u{2013} Mod Injector")
        .with_inner_size([940.0, 740.0])
        .with_min_inner_size([860.0, 660.0]);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };

    eframe::run_native(
        "LuttInjector",
        options,
        Box::new(|cc| {
            Ok(Box::new(app::App::new(cc)))
        }),
    )
}
