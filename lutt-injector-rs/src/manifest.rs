//! Tracks which files each installed mod wrote, so Uninstall removes exactly those files
//! and nothing the user (or another mod) owns. Mirrors the C# `Manifest` class; stored as
//! `luttinjector.json` in the game's Win64 folder, shared with the C# build (same file,
//! same shape) so switching engines doesn't orphan either one's installs.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(rename = "Installed", default)]
    pub installed: HashMap<String, Vec<String>>,
}

impl Manifest {
    pub fn load(win64: &Path) -> Manifest {
        let p = Self::path(win64);
        fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, win64: &Path) -> Result<()> {
        let p = Self::path(win64);
        // Match Path.GetRelativePath on Windows so the C# uninstaller
        // also recognizes shared entries when switching builds.
        let mut disk = self.clone();
        #[cfg(windows)]
        for path in disk.installed.values_mut().flatten() {
            *path = path.replace('/', "\\");
        }
        let json = serde_json::to_string_pretty(&disk)?;
        fs::write(&p, json).with_context(|| format!("writing {}", p.display()))?;
        Ok(())
    }

    fn path(win64: &Path) -> PathBuf {
        win64.join("luttinjector.json")
    }

    pub fn is_installed(&self, repo: &str) -> bool {
        self.installed.contains_key(repo)
    }

    /// Relative paths (to Win64) that belong to some *other* installed mod. Used so
    /// uninstalling one mod never deletes a file another mod still depends on.
    pub fn files_owned_by_others(&self, repo: &str) -> HashSet<String> {
        self.installed
            .iter()
            .filter(|(k, _)| k.as_str() != repo)
            .flat_map(|(_, v)| v.iter().map(|path| path.replace('\\', "/")))
            .collect()
    }

    pub fn record(&mut self, repo: &str, files: Vec<String>) {
        self.installed.insert(repo.to_string(), files);
    }

    pub fn remove(&mut self, repo: &str) {
        self.installed.remove(repo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json_with_pascal_case_key() {
        let mut m = Manifest::default();
        m.record("Owner/Repo", vec!["ue4ss/Mods/Thing/a.lua".to_string()]);
        let json = serde_json::to_string(&m).unwrap();
        assert!(json.contains("\"Installed\""), "json was: {json}");
        let back: Manifest = serde_json::from_str(&json).unwrap();
        assert!(back.is_installed("Owner/Repo"));
    }

    #[test]
    fn files_owned_by_others_excludes_the_named_repo() {
        let mut m = Manifest::default();
        m.record(
            "A",
            vec!["shared.txt".to_string(), "a_only.txt".to_string()],
        );
        m.record("B", vec!["shared.txt".to_string()]);
        let others = m.files_owned_by_others("A");
        assert!(others.contains("shared.txt"));
        assert!(!others.contains("a_only.txt"));
    }

    #[test]
    fn missing_manifest_file_loads_as_empty() {
        let dir = std::env::temp_dir().join("lutt_test_manifest_missing");
        std::fs::create_dir_all(&dir).unwrap();
        let m = Manifest::load(&dir);
        assert!(m.installed.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn csharp_and_rust_paths_share_ownership() {
    let mut m = Manifest::default();
    m.record("owner/one", vec![r"ue4ss\Mods\Shared\file.lua".into()]);
    assert!(m
        .files_owned_by_others("owner/two")
        .contains("ue4ss/Mods/Shared/file.lua"));
}
