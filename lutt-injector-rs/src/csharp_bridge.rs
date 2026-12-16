//! The two engines ship side by side in the same release zip: this build as
//! `LuttInjectorRust.exe`, the original C# build unchanged as `LuttInjector.exe`. When the
//! user's settings say they'd rather use the C# engine, we just hand off to that exe
//! directly rather than re-implementing its UI here.

use std::path::{Path, PathBuf};

pub const CSHARP_EXE_NAME: &str = "LuttInjector.exe";

pub fn csharp_exe_path(exe_dir: &Path) -> PathBuf {
    exe_dir.join(CSHARP_EXE_NAME)
}

pub fn csharp_available(exe_dir: &Path) -> bool {
    csharp_exe_path(exe_dir).is_file()
}

/// Launches the bundled C# build as its own process. Does not exit this process itself —
/// the caller decides whether to close the Rust window after launching (the settings
/// panel lets the user run either engine without quitting the launcher).
pub fn launch_csharp(exe_dir: &Path) -> std::io::Result<std::process::Child> {
    std::process::Command::new(csharp_exe_path(exe_dir)).spawn()
}
