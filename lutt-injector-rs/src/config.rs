//! Configuration: the mod catalogue (mods.json) and the app's own settings.json.
//!
//! Mirrors the C# `ModDef` / `Config` records in the original Program.cs, plus a new
//! `Settings` struct (not present in the C# version) that remembers which engine
//! (Rust or C#) the user prefers.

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

/// Persisted app settings. Lives at `settings.json` next to the exe so it survives
/// updates and is easy for a user to hand-edit or delete if something goes wrong.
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
    fn path(exe_dir: &Path) -> PathBuf {
        exe_dir.join("settings.json")
    }

    pub fn load(exe_dir: &Path) -> Settings {
        let p = Self::path(exe_dir);
        fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, exe_dir: &Path) -> Result<()> {
        let p = Self::path(exe_dir);
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&p, json).with_context(|| format!("writing {}", p.display()))?;
        Ok(())
    }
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
