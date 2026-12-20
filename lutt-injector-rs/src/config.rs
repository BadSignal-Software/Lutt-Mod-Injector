//! Mod catalogue and EXE-attached game preferences.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// One installable mod repo, exactly as it appears in mods.json.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModDef {
    pub name: String,
    pub repo: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub requires_python: bool,
    #[serde(default)]
    pub folder: Option<String>,
}

/// The whole mods.json document.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub game_folder_name: String,
    pub steam_app_id: String,
    pub branch: String,
    pub mods: Vec<ModDef>,
}

impl Config {
    /// Loads mods.json: an external copy next to the exe wins (lets users override the
    /// mod list without rebuilding), otherwise the copy bundled into the binary is used.
    pub fn load(exe_dir: &Path) -> Result<Config> {
        let external = exe_dir.join("mods.json");
        let json = if external.exists() {
            fs::read_to_string(&external)
                .with_context(|| format!("reading {}", external.display()))?
        } else {
            include_str!("../mods.json").to_string()
        };
        let cfg: Config =
            serde_json::from_str(&json).context("parsing mods.json (external or bundled)")?;
        Ok(cfg)
    }
}

/// Which installer engine the user wants to run mod operations with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Engine {
    Rust,
    CSharp,
}

impl Default for Engine {
    fn default() -> Self {
        Engine::Rust
    }
}

/// Game preferences in the LuttSettings NTFS stream on the EXE.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub engine: Engine,
    /// Last known-good Win64 path, so we don't have to re-detect / re-browse every launch.
    pub win64_path: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            engine: Engine::Rust,
            win64_path: None,
        }
    }
}

impl Settings {
    fn stream(exe: &Path) -> PathBuf {
        let mut path = exe.as_os_str().to_owned();
        path.push(":LuttSettings");
        path.into()
    }

    fn read(path: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub fn load(exe_dir: &Path) -> Self {
        std::env::current_exe()
            .ok()
            .and_then(|exe| Self::read(&Self::stream(&exe)))
            // Read legacy preferences without creating or overwriting the sidecar.
            .or_else(|| Self::read(&exe_dir.join("settings.json")))
            .unwrap_or_default()
    }

    fn save_to(&self, exe: &Path) -> Result<()> {
        let stream = Self::stream(exe);
        let bytes = serde_json::to_vec(self)?;
        if fs::read(&stream).ok().as_ref() != Some(&bytes) {
            fs::write(&stream, &bytes)
                .context("saving game preferences requires a writable NTFS drive")?;
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&std::env::current_exe()?)
    }
}

#[cfg(windows)]
#[test]
fn preferences_preserve_executable_and_lighting() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("LuttInjectorRust.exe");
    fs::write(&exe, b"fixture").unwrap();
    let bulbs = dir.join("LuttInjectorRust.exe:LuttLights");
    fs::write(&bulbs, b"lighting").unwrap();
    let legacy = dir.join("settings.json");
    fs::write(&legacy, br#"{"engine":"Rust","win64_path":"Example"}"#).unwrap();
    let prefs = Settings::load(&dir);
    assert_eq!(prefs.win64_path.as_deref(), Some("Example"));
    fs::remove_file(legacy).unwrap();
    prefs.save_to(&exe).unwrap();
    let restored = Settings::read(&Settings::stream(&exe)).unwrap();
    assert_eq!(restored.win64_path, prefs.win64_path);
    assert_eq!(fs::read(&exe).unwrap(), b"fixture");
    assert_eq!(fs::read(bulbs).unwrap(), b"lighting");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_file(exe).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bundled_mods_json() {
        let json = include_str!("../mods.json");
        let cfg: Config = serde_json::from_str(json).expect("bundled mods.json must parse");
        assert_eq!(cfg.game_folder_name, "Light Up The Town");
        assert!(!cfg.mods.is_empty());
        assert!(cfg.mods.iter().any(|m| m.requires_python));
    }

    #[test]
    fn settings_default_is_rust_engine() {
        let s = Settings::default();
        assert_eq!(s.engine, Engine::Rust);
    }

    #[test]
    fn settings_round_trip_through_json() {
        let s = Settings {
            engine: Engine::CSharp,
            win64_path: Some(r"C:\Games\LUTT\Win64".to_string()),
        };
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.engine, Engine::CSharp);
        assert_eq!(back.win64_path.as_deref(), Some(r"C:\Games\LUTT\Win64"));
    }
}
