//! Thin OS layer. Real implementations on Windows (the only platform the app targets);
//! harmless stand-ins elsewhere so the portable logic can still be built and tested.

use std::path::PathBuf;

// ───────────────────────── Windows ─────────────────────────
#[cfg(windows)]
mod imp {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{CloseHandle, HWND};
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::SystemInformation::GetLocalTime;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, SW_SHOWNORMAL};
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    pub fn open_url(url: &str) {
        unsafe {
            ShellExecuteW(HWND::default(), &HSTRING::from("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL);
        }
    }

    /// `Process.GetProcessesByName("LightUpTheTown-Win64-Shipping").Length > 0`
    pub fn game_running() -> bool {
        unsafe {
            let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                Ok(h) => h,
                Err(_) => return false,
            };
            let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut found = false;
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    let stem = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(&name);
                    if stem.eq_ignore_ascii_case("LightUpTheTown-Win64-Shipping") {
                        found = true;
                        break;
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
            found
        }
    }

    pub fn steam_registry_paths() -> Vec<String> {
        let mut out = Vec::new();
        for hive in [RegKey::predef(HKEY_CURRENT_USER), RegKey::predef(HKEY_LOCAL_MACHINE)] {
            for key in [r"Software\Valve\Steam", r"SOFTWARE\WOW6432Node\Valve\Steam"] {
                if let Ok(k) = hive.open_subkey(key) {
                    let v: Option<String> = k
                        .get_value::<String, _>("SteamPath")
                        .ok()
                        .or_else(|| k.get_value::<String, _>("InstallPath").ok());
                    if let Some(v) = v {
                        if !v.is_empty() {
                            out.push(v);
                        }
                    }
                }
            }
        }
        out
    }

    /// Dark title bar tinted to match the window (Win10 dark / Win11 caption colour). Silently ignored where unsupported.
    pub fn style_title_bar(hwnd: isize, bg: (u8, u8, u8), text: (u8, u8, u8)) {
        let hwnd = HWND(hwnd as *mut core::ffi::c_void);
        let colorref = |c: (u8, u8, u8)| c.0 as u32 | ((c.1 as u32) << 8) | ((c.2 as u32) << 16);
        let set = |attr: i32, value: u32| unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(attr),
                &value as *const u32 as *const core::ffi::c_void,
                4,
            );
        };
        set(20, 1); // immersive dark mode (Win10 20H1+)
        set(19, 1); // older builds
        set(35, colorref(bg)); // caption colour (Win11)
        set(34, colorref(bg)); // border colour
        set(36, colorref(text)); // caption text colour (Win11)
    }

    pub fn pick_folder(title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folder()
    }

    pub fn local_hms() -> String {
        let t = unsafe { GetLocalTime() };
        format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
    }

    pub fn error_box(text: &str, title: &str) {
        unsafe {
            MessageBoxW(HWND::default(), &HSTRING::from(text), &HSTRING::from(title), MB_OK | MB_ICONERROR);
        }
    }
}

// ───────────────────────── everything else (dev/CI only) ─────────────────────────
#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn open_url(url: &str) {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
    pub fn game_running() -> bool {
        false
    }
    pub fn steam_registry_paths() -> Vec<String> {
        Vec::new()
    }
    pub fn style_title_bar(_hwnd: isize, _bg: (u8, u8, u8), _text: (u8, u8, u8)) {}
    pub fn pick_folder(_title: &str) -> Option<PathBuf> {
        None
    }
    pub fn local_hms() -> String {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("{:02}:{:02}:{:02}", (secs / 3600) % 24, (secs / 60) % 60, secs % 60)
    }
    pub fn error_box(text: &str, title: &str) {
        eprintln!("{title}: {text}");
    }
}

pub use imp::*;
