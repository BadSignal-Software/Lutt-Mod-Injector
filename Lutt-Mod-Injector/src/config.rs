//! mods.json configuration (embedded at build time; a `mods.json` next to the exe overrides it).

use serde::{Deserialize, Serialize};

pub const EMBEDDED_MODS_JSON: &str = include_str!("../mods.json");

#[derive(Debug, Clone, Deserialize, Serialize)]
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

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub game_folder_name: String,
    pub steam_app_id: String,
    pub branch: String,
    pub mods: Vec<ModDef>,
}

/// Directory that contains the running exe (what the C# build called `AppContext.BaseDirectory`).
pub fn exe_dir() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

pub fn load_config() -> Config {
    let ext = exe_dir().join("mods.json");
    let json = match std::fs::read_to_string(&ext) {
        Ok(s) => s,
        Err(_) => EMBEDDED_MODS_JSON.to_string(),
    };
    // Tolerate a UTF-8 BOM, like .NET's File.ReadAllText does.
    let json = json.trim_start_matches('\u{feff}');
    parse_config(json).unwrap_or_else(|_| parse_config(EMBEDDED_MODS_JSON).expect("embedded mods.json is valid"))
}

pub fn parse_config(json: &str) -> Result<Config, serde_json::Error> {
    serde_json::from_str(json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_config_parses() {
        let c = parse_config(EMBEDDED_MODS_JSON).unwrap();
        assert_eq!(c.game_folder_name, "Light Up The Town");
        assert_eq!(c.steam_app_id, "3419910");
        assert_eq!(c.branch, "main");
        assert_eq!(c.mods.len(), 3);
        assert!(c.mods[0].requires_python);
        assert_eq!(c.mods[0].folder.as_deref(), Some("LUTTNet"));
        assert_eq!(c.mods[1].requires_python, false);
    }
}
