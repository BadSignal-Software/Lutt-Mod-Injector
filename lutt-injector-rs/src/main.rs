#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod config;
mod csharp_bridge;
mod events;
mod installer;
mod intro;
mod lights;
mod locator;
mod manifest;
mod process_check;
mod theme;
mod updater;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let icon = load_icon();
    let mut options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        vsync: true,
        viewport: egui::ViewportBuilder::default()
            .with_title("Light Up The Town – Mod Injector")
            .with_inner_size([940.0, 740.0])
            .with_min_inner_size([860.0, 660.0])
            .with_transparent(false)
            .with_icon(icon),
        ..Default::default()
    };

    // Present complete, opaque frames through the Windows compositor.
    options.wgpu_options.present_mode = eframe::wgpu::PresentMode::Fifo;
    options.wgpu_options.desired_maximum_frame_latency = Some(2);
    #[cfg(windows)]
    {
        options.wgpu_options.supported_backends =
            eframe::wgpu::Backends::DX12 | eframe::wgpu::Backends::VULKAN;
    }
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

fn helper_command(name: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(name);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
