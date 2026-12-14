//! Finds the game's Win64 folder (Steam registry + libraryfolders.vdf).

use regex::Regex;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub fn find_win64(game_folder_name: &str) -> Option<PathBuf> {
    for lib in steam_libraries() {
        let p = Path::new(&lib)
            .join("steamapps")
            .join("common")
            .join(game_folder_name)
            .join("LightUpTheTown")
            .join("Binaries")
            .join("Win64");
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

fn steam_libraries() -> Vec<String> {
    let mut roots: Vec<String> = crate::platform::steam_registry_paths()
        .into_iter()
        .map(|v| v.replace('/', "\\"))
        .collect();
    roots.push(r"C:\SteamLibrary".to_string());
    roots.push(r"C:\Program Files (x86)\Steam".to_string());
    libraries_from_roots(&roots)
}

pub fn libraries_from_roots(roots: &[String]) -> Vec<String> {
    let re = Regex::new(r#""path"\s+"([^"]+)""#).unwrap();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for r in roots {
        if seen.insert(r.to_lowercase()) {
            out.push(r.clone());
        }
        let vdf = Path::new(r).join("steamapps").join("libraryfolders.vdf");
        if !vdf.is_file() {
            continue;
        }
        let text = match std::fs::read_to_string(&vdf) {
            Ok(t) => t,
            Err(_) => continue,
        };
        for m in re.captures_iter(&text) {
            let p = m[1].replace(r"\\", r"\");
            if seen.insert(p.to_lowercase()) {
                out.push(p);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_libraryfolders_vdf_and_dedupes() {
        let dir = std::env::temp_dir().join(format!("lutt_vdf_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("steamapps")).unwrap();
        std::fs::write(
            dir.join("steamapps").join("libraryfolders.vdf"),
            "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"E:\\\\Games\\\\Steam\"\n\t}\n}\n",
        )
        .unwrap();
        let root = dir.to_string_lossy().into_owned();
        let libs = libraries_from_roots(&[root.clone(), root.to_uppercase()]);
        assert_eq!(libs[0], root);
        assert!(libs.contains(&r"D:\SteamLibrary".to_string()));
        assert!(libs.contains(&r"E:\Games\Steam".to_string()));
    }
}
