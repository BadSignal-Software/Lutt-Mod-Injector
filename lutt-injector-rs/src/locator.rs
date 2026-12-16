//! Finds the game's `Binaries\Win64` folder: checks the Steam registry keys, the usual
//! default install locations, then every library listed in each root's
//! `steamapps/libraryfolders.vdf`. Mirrors `GameLocator` in the original Program.cs.

use regex::Regex;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Finds `<library>/steamapps/common/<gameFolderName>/LightUpTheTown/Binaries/Win64`
/// under any detected Steam library. Returns the first one that actually exists.
pub fn find_win64(game_folder_name: &str) -> Option<PathBuf> {
    for lib in steam_libraries() {
        let candidate = lib
            .join("steamapps")
            .join("common")
            .join(game_folder_name)
            .join("LightUpTheTown")
            .join("Binaries")
            .join("Win64");
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

/// Every Steam library root we can find: the registry-reported Steam install dir(s),
/// a couple of common fallback paths, and anything listed in each root's
/// `steamapps/libraryfolders.vdf`.
fn steam_libraries() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    roots.extend(registry_steam_paths());
    roots.push(PathBuf::from(r"C:\SteamLibrary"));
    roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));

    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();

    let mut i = 0;
    let mut queue = roots;
    while i < queue.len() {
        let r = queue[i].clone();
        i += 1;
        let key = r.to_string_lossy().to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        out.push(r.clone());

        let vdf = r.join("steamapps").join("libraryfolders.vdf");
        if let Ok(text) = std::fs::read_to_string(&vdf) {
            for extra in parse_library_folders_vdf(&text) {
                queue.push(extra);
            }
        }
    }
    out
}

/// Pulls every `"path"  "C:\\some\\dir"` entry out of a `libraryfolders.vdf` file.
/// Steam escapes backslashes in the VDF, so `\\` is unescaped back to `\`.
fn parse_library_folders_vdf(text: &str) -> Vec<PathBuf> {
    // Lazily-compiled: this only ever runs a handful of times per launch.
    let re = Regex::new(r#""path"\s+"([^"]+)""#).expect("static regex is valid");
    re.captures_iter(text)
        .map(|c| PathBuf::from(c[1].replace("\\\\", "\\")))
        .collect()
}

#[cfg(windows)]
fn registry_steam_paths() -> Vec<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    let mut out = Vec::new();
    let hives = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE];
    let keys = [r"Software\Valve\Steam", r"SOFTWARE\WOW6432Node\Valve\Steam"];

    for hive in hives {
        let root = RegKey::predef(hive);
        for key in keys {
            if let Ok(k) = root.open_subkey(key) {
                let value: Option<String> = k
                    .get_value("SteamPath")
                    .ok()
                    .or_else(|| k.get_value("InstallPath").ok());
                if let Some(v) = value {
                    if !v.trim().is_empty() {
                        out.push(PathBuf::from(v.replace('/', "\\")));
                    }
                }
            }
        }
    }
    out
}

/// This tool only ever ships for Windows (the game is a Windows/Steam title and we read
/// the Windows registry), but keeping a stub here means `cargo check` and unit tests for
/// the pure VDF-parsing logic still run on any host.
#[cfg(not(windows))]
fn registry_steam_paths() -> Vec<PathBuf> {
    Vec::new()
}

/// Lets the UI's "browse…" button validate a manually-picked folder the same way
/// auto-detection does: it just needs to exist and look vaguely like a Win64 folder.
pub fn looks_like_win64(p: &Path) -> bool {
    p.is_dir()
        && p.file_name()
            .map(|n| n.eq_ignore_ascii_case("Win64"))
            .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simple_vdf() {
        let vdf = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
	}
}
"#;
        let paths = parse_library_folders_vdf(vdf);
        assert_eq!(
            paths,
            vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\SteamLibrary"),
            ]
        );
    }

    #[test]
    fn parses_vdf_with_no_libraries() {
        assert!(parse_library_folders_vdf("\"libraryfolders\"\n{\n}\n").is_empty());
    }

    #[test]
    fn looks_like_win64_checks_folder_name() {
        let dir = std::env::temp_dir().join("lutt_test_Win64").join("Win64");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(looks_like_win64(&dir));
        assert!(!looks_like_win64(&std::env::temp_dir()));
        std::fs::remove_dir_all(dir.parent().unwrap()).ok();
    }
}
