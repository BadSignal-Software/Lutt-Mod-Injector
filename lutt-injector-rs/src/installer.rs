//! Downloads mod repos / the UE4SS runtime from GitHub and merges them into the game's
//! Win64 folder. This is a line-for-line port of the `Installer` class in the original
//! Program.cs: same folder-layout detection (ue4ss/, Mods/, or bare mod folders), same
//! "never overwrite the user's .ini / mods.txt / mods.json" rule, same manifest-based
//! uninstall. Nothing about *how* mods are laid out changes between the C# and Rust
//! builds, so the two remain fully interchangeable on the same game install.

use crate::config::ModDef;
use crate::events::AppEvent;
use crate::manifest::Manifest;
use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

const SKIP_DISCOVER: &[&str] = &[".git", ".github", "Github data", "old"];
const SKIP_COPY: &[&str] = &[".git", ".github", "Github data"];
const REPO_ROOT_JUNK: &[&str] = &["dwmapi.dll", "README.md", ".gitattributes", ".gitignore", "LICENSE"];

pub struct Installer {
    win64: PathBuf,
    ue4ss: PathBuf,
    mods_dir: PathBuf,
    client: reqwest::blocking::Client,
    log_tx: Sender<AppEvent>,
    manifest: Manifest,
}

impl Installer {
    pub fn new(win64: PathBuf, log_tx: Sender<AppEvent>) -> Result<Installer> {
        let ue4ss = win64.join("ue4ss");
        let mods_dir = ue4ss.join("Mods");
        let client = reqwest::blocking::Client::builder()
            .user_agent("LuttInjectorRust/4.0")
            .timeout(Duration::from_secs(300))
            .build()
            .context("building HTTP client")?;
        let manifest = Manifest::load(&win64);
        Ok(Installer {
            win64,
            ue4ss,
            mods_dir,
            client,
            log_tx,
            manifest,
        })
    }

    fn log(&self, s: impl Into<String>) {
        let _ = self.log_tx.send(AppEvent::Log(s.into()));
    }

    pub fn is_installed(&self, repo: &str) -> bool {
        self.manifest.is_installed(repo)
    }

    pub fn ue4ss_present(&self) -> bool {
        self.win64.join("dwmapi.dll").is_file() && self.ue4ss.join("UE4SS.dll").is_file()
    }

    // ───────────────────────── UE4SS runtime ─────────────────────────

    pub fn ensure_ue4ss(&self, force: bool) -> Result<()> {
        self.ensure_ue4ss_from(force, "UE4SS-RE/RE-UE4SS", "experimental-latest")
    }

    pub fn ensure_ue4ss_from(&self, force: bool, repo: &str, tag: &str) -> Result<()> {
        if !force && self.ue4ss_present() {
            self.log("UE4SS already installed.");
            return Ok(());
        }
        self.log("=== UE4SS runtime ===");
        let work = temp_workdir("LuttInjector_ue");
        fs::create_dir_all(&work)?;
        let result = self.ensure_ue4ss_inner(repo, tag, &work);
        let _ = fs::remove_dir_all(&work);
        result
    }

    fn ensure_ue4ss_inner(&self, repo: &str, tag: &str, work: &Path) -> Result<()> {
        let sources = [
            format!("https://api.github.com/repos/{repo}/releases/tags/{tag}"),
            format!("https://api.github.com/repos/{repo}/releases/latest"),
        ];

        let mut picked: Option<(String, String)> = None; // (url, asset name)
        for api in &sources {
            self.log(format!(
                "Looking up UE4SS release: {}",
                api.splitn(2, "/repos/").nth(1).unwrap_or(api)
            ));
            match self.client.get(api).send().and_then(|r| r.error_for_status()) {
                Ok(resp) => match resp.json::<serde_json::Value>() {
                    Ok(json) => {
                        let assets = json["assets"].as_array().cloned().unwrap_or_default();
                        let candidates: Vec<(String, String)> = assets
                            .iter()
                            .filter_map(|a| {
                                let name = a["name"].as_str()?.to_string();
                                let url = a["browser_download_url"].as_str()?.to_string();
                                Some((name, url))
                            })
                            .filter(|(name, _)| {
                                let lower = name.to_ascii_lowercase();
                                lower.ends_with(".zip")
                                    && !lower.contains("zdev")
                                    && !lower.contains("signatures")
                                    && !lower.contains("config")
                            })
                            .collect();
                        let pick = candidates
                            .iter()
                            .find(|(name, _)| name.to_ascii_lowercase().starts_with("ue4ss_v"))
                            .or_else(|| {
                                candidates
                                    .iter()
                                    .find(|(name, _)| name.to_ascii_lowercase().contains("ue4ss"))
                            });
                        if let Some((name, url)) = pick {
                            picked = Some((url.clone(), name.clone()));
                            break;
                        }
                        self.log(format!(
                            "No matching zip. Assets seen: {}",
                            candidates
                                .iter()
                                .map(|(n, _)| n.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    Err(e) => self.log(format!("  lookup failed: {e}")),
                },
                Err(e) => self.log(format!("  lookup failed: {e}")),
            }
        }

        let (url, asset_name) = picked
            .ok_or_else(|| anyhow!("Could not find a UE4SS zip on GitHub (check your internet connection)."))?;

        self.log(format!("Downloading {asset_name}"));
        let zip_path = work.join("ue4ss.zip");
        download_to_file(&self.client, &url, &zip_path)?;

        let root = work.join("x");
        extract_zip(&zip_path, &root)?;

        let ue_sub = root.join("ue4ss");
        let src_root = if ue_sub.is_dir() { ue_sub } else { root.clone() };
        fs::create_dir_all(&self.ue4ss)?;

        let proxy = find_file_top_level(&root, "dwmapi.dll")
            .ok_or_else(|| anyhow!("dwmapi.dll not found in the UE4SS package."))?;
        fs::copy(&proxy, self.win64.join("dwmapi.dll")).context("copying dwmapi.dll")?;
        self.log("Installed dwmapi.dll");

        let mut n2 = 0usize;
        for entry in walkdir::WalkDir::new(&src_root).into_iter().filter_map(|e| e.ok()) {
            if !entry.file_type().is_file() {
                continue;
            }
            let file = entry.path();
            let rel = file.strip_prefix(&src_root).unwrap();
            if src_root == root && rel.to_string_lossy().eq_ignore_ascii_case("dwmapi.dll") {
                continue;
            }
            let dest = self.ue4ss.join(rel);
            let is_core = dest
                .file_name()
                .map(|n| n.to_string_lossy().eq_ignore_ascii_case("UE4SS.dll"))
                .unwrap_or(false);
            if dest.exists() && !is_core {
                continue; // keep the user's settings / mods
            }
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(file, &dest).with_context(|| format!("copying {}", rel.display()))?;
            n2 += 1;
        }

        if !self.ue4ss_present() {
            bail!("Install finished but dwmapi.dll / ue4ss\\UE4SS.dll are still missing.");
        }
        self.log(format!(
            "Installed UE4SS ({n2} file(s)). Verified: dwmapi.dll + ue4ss\\UE4SS.dll present."
        ));
        self.log("Run the game once so UE4SS can finish setting itself up.");
        Ok(())
    }

    // ───────────────────────── Install / update a mod repo ─────────────────────────

    pub fn install(&mut self, m: &ModDef, branch: &str) -> Result<()> {
        self.log(format!("=== {} ===", m.name));
        let work = temp_workdir("LuttInjector");
        fs::create_dir_all(&work)?;
        let result = self.install_inner(m, branch, &work);
        let _ = fs::remove_dir_all(&work);
        result
    }

    fn install_inner(&mut self, m: &ModDef, branch: &str, work: &Path) -> Result<()> {
        let url = format!("https://github.com/{}/archive/refs/heads/{branch}.zip", m.repo);
        self.log(format!("Downloading {url}"));
        let zip_path = work.join("repo.zip");
        download_to_file(&self.client, &url, &zip_path)?;

        let mut repo_dir = work.join("repo");
        extract_zip(&zip_path, &repo_dir)?;
        // GitHub wraps the archive in a single top-level folder.
        if let Some(only_child) = single_subdir_with_no_files(&repo_dir)? {
            repo_dir = only_child;
        }

        self.log("Repo contents:");
        for entry in sorted_dir_entries(&repo_dir)? {
            if entry.is_dir() {
                let kids: Vec<String> = fs::read_dir(&entry)?
                    .filter_map(|e| e.ok())
                    .take(10)
                    .map(|e| {
                        let name = e.file_name().to_string_lossy().to_string();
                        if e.path().is_dir() {
                            format!("{name}/")
                        } else {
                            name
                        }
                    })
                    .collect();
                self.log(format!(
                    "  {}/  [{}]",
                    entry.file_name().unwrap().to_string_lossy(),
                    kids.join(", ")
                ));
            } else {
                let len = fs::metadata(&entry).map(|m| m.len()).unwrap_or(0);
                self.log(format!(
                    "  {} ({len} B)",
                    entry.file_name().unwrap().to_string_lossy()
                ));
            }
        }

        let mut copied: Vec<String> = Vec::new();

        // Loader (UE4SS proxy dll), only if the game doesn't have it yet.
        if let Some(dll) = find_file_top_level(&repo_dir, "dwmapi.dll") {
            let target = self.win64.join("dwmapi.dll");
            if !target.exists() {
                fs::copy(&dll, &target)?;
                self.log("Installed UE4SS loader (dwmapi.dll).");
                copied.push("dwmapi.dll".to_string());
            } else {
                self.log("dwmapi.dll already present, leaving it alone.");
            }
        }

        let repo_name = m.repo.split('/').nth(1).unwrap_or(&m.repo);
        let before_count = copied.len();
        self.install_payload(repo_name, &repo_dir, &mut copied, m.folder.as_deref(), true)?;

        if copied.len() == before_count {
            for z in fs::read_dir(&repo_dir)?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension().map(|e| e.eq_ignore_ascii_case("zip")).unwrap_or(false)
                })
            {
                let stem = z.file_stem().unwrap().to_string_lossy().to_string();
                let d = work.join(format!("pl_{stem}"));
                self.log(format!("Found package {}", z.file_name().unwrap().to_string_lossy()));
                self.ensure_real_zip(&z, &m.repo, branch)?;
                extract_zip(&z, &d)?;
                self.install_payload(&stem, &d, &mut copied, m.folder.as_deref(), false)?;
            }
        }

        if copied.is_empty() {
            self.log("WARNING: nothing recognisable as a UE4SS mod was found in this repo.");
        }

        // Verify: which mod folders did this install, and will they load?
        let prefix = "ue4ss/Mods/";
        let mut seen_mods: HashSet<String> = HashSet::new();
        for c in &copied {
            let norm = c.replace('\\', "/");
            if let Some(rest) = norm.strip_prefix(prefix) {
                if let Some(mod_name) = rest.split('/').next() {
                    if seen_mods.insert(mod_name.to_ascii_lowercase()) {
                        let enabled = self.mods_dir.join(mod_name).join("enabled.txt").is_file();
                        self.log(format!(
                            "  mod folder '{mod_name}': enabled.txt {}",
                            if enabled { "present" } else { "MISSING (mod will not load)" }
                        ));
                    }
                }
            }
        }

        if m.requires_python && !python_available() {
            self.log("NOTE: Python 3 was not found on PATH. Install it from python.org (tick 'Add to PATH').");
        }

        self.manifest.record(&m.repo, copied.clone());
        self.manifest.save(&self.win64)?;
        self.log(format!("Done: {} file(s) installed.", copied.len()));
        Ok(())
    }

    /// GitHub's repo archive replaces Git-LFS files with a small text "pointer". Detect
    /// that and fetch the real bytes through `github.com/<repo>/raw/<branch>/<file>`.
    fn ensure_real_zip(&self, zip_path: &Path, repo: &str, branch: &str) -> Result<()> {
        let name = zip_path.file_name().unwrap().to_string_lossy().to_string();
        let len = fs::metadata(zip_path)?.len();
        if len < 4096 && !is_zip(zip_path)? {
            let head = fs::read_to_string(zip_path).unwrap_or_default();
            if head.starts_with("version https://git-lfs") {
                self.log(format!("{name} is a Git LFS pointer - downloading the real file..."));
                let url = format!(
                    "https://github.com/{repo}/raw/{branch}/{}",
                    urlencode(&name)
                );
                download_to_file(&self.client, &url, zip_path)?;
            }
        }
        if !is_zip(zip_path)? {
            bail!("{name} is not a valid zip file (download failed or file is corrupt).");
        }
        Ok(())
    }

    // ───────────────────────── Payload layout detection ─────────────────────────

    /// All mods share one structure (`Mods\<Name>\` with `enabled.txt` / `modmanager.json`
    /// / scripts), wherever they sit in the repo: inside a `ue4ss\` folder, a `Mods\`
    /// folder, or as plain sub-folders.
    fn install_payload(
        &self,
        name: &str,
        dir: &Path,
        copied: &mut Vec<String>,
        folder_override: Option<&str>,
        is_repo_root: bool,
    ) -> Result<()> {
        // Case A: contains a ue4ss folder -> merge into Win64/ue4ss
        if let Some(ue) = find_dir(dir, "ue4ss", 5) {
            self.log(format!(
                "[{name}] ue4ss layout ({}) -> merging",
                ue.strip_prefix(dir).unwrap_or(&ue).display()
            ));
            let before = self.existing_mods();
            self.merge_tree(&ue, &self.ue4ss, copied, true, false)?;
            self.enable_new_mods(&ue.join("Mods"), &before);
            return Ok(());
        }

        // Case B: contains a Mods folder
        if let Some(mods) = find_dir(dir, "Mods", 5) {
            self.log(format!(
                "[{name}] Mods layout ({}) -> merging",
                mods.strip_prefix(dir).unwrap_or(&mods).display()
            ));
            let before = self.existing_mods();
            self.merge_tree(&mods, &self.mods_dir, copied, true, false)?;
            self.enable_new_mods(&mods, &before);
            return Ok(());
        }

        // Case C: the payload itself and/or sub-folders are mod folders. Outermost matches only.
        let mut mod_folders: Vec<PathBuf> = Vec::new();
        let root_is_mod = if is_repo_root {
            dir.join("Scripts").is_dir() || dir.join("dlls").is_dir()
        } else {
            looks_like_mod(dir)
        };
        if root_is_mod {
            mod_folders.push(dir.to_path_buf());
        } else {
            let mut all_dirs: Vec<PathBuf> = walkdir::WalkDir::new(dir)
                .into_iter()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_dir() && e.path() != dir)
                .map(|e| e.into_path())
                .collect();
            all_dirs.sort_by_key(|p| p.as_os_str().len());
            for sub in all_dirs {
                if skipped(dir, &sub) {
                    continue;
                }
                if !looks_like_mod(&sub) {
                    continue;
                }
                let nested = mod_folders.iter().any(|m| sub.starts_with(m) && sub != *m);
                if !nested {
                    mod_folders.push(sub);
                }
            }
        }

        if mod_folders.is_empty() {
            self.log(format!("[{name}] no mod folders found."));
            return Ok(());
        }
        let desc: Vec<String> = mod_folders
            .iter()
            .map(|f| {
                if f == dir {
                    "(repo root)".to_string()
                } else {
                    f.strip_prefix(dir).unwrap_or(f).display().to_string()
                }
            })
            .collect();
        self.log(format!(
            "[{name}] found {} mod folder(s): {}",
            mod_folders.len(),
            desc.join(", ")
        ));

        for mf in &mod_folders {
            let mod_name = if folder_override.is_some() && mod_folders.len() == 1 {
                folder_override.unwrap().to_string()
            } else if mf == dir {
                name.to_string()
            } else {
                mf.file_name().unwrap().to_string_lossy().to_string()
            };
            let dest = self.mods_dir.join(&mod_name);
            self.log(format!("[{name}] -> ue4ss\\Mods\\{mod_name}"));
            let skip_root_junk = mf == dir && is_repo_root;
            self.merge_tree(mf, &dest, copied, false, skip_root_junk)?;
            self.enable_mod(&mod_name);
        }
        Ok(())
    }

    fn existing_mods(&self) -> HashSet<String> {
        if !self.mods_dir.is_dir() {
            return HashSet::new();
        }
        fs::read_dir(&self.mods_dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().to_ascii_lowercase())
            .collect()
    }

    /// Enables only mods that are NEW and carry a `modmanager.json` (the BadSignal
    /// convention). Mods that already existed keep whatever enabled/disabled state the
    /// user chose. `mods_src` is read from the *extracted archive*, purely to discover
    /// names; `enable_mod` always writes into the real destination Mods folder.
    fn enable_new_mods(&self, mods_src: &Path, before: &HashSet<String>) {
        if !mods_src.is_dir() {
            return;
        }
        let Ok(entries) = fs::read_dir(mods_src) else { return };
        for e in entries.filter_map(|e| e.ok()) {
            if !e.path().is_dir() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if before.contains(&name.to_ascii_lowercase()) {
                continue;
            }
            if e.path().join("modmanager.json").is_file() {
                self.enable_mod(&name);
            }
        }
    }

    /// Mods load via `enabled.txt` (UE4SS honours it regardless of mods.txt / mods.json).
    fn enable_mod(&self, mod_name: &str) {
        let mod_path = self.mods_dir.join(mod_name);
        let f = mod_path.join("enabled.txt");
        if mod_path.is_dir() && !f.is_file() {
            match fs::write(&f, "") {
                Ok(()) => self.log(format!("Enabled {mod_name} (enabled.txt)")),
                Err(e) => self.log(format!("Could not enable {mod_name}: {e}")),
            }
        }
    }

    fn merge_tree(
        &self,
        src: &Path,
        dst: &Path,
        copied: &mut Vec<String>,
        protect_existing_ini: bool,
        skip_root_junk: bool,
    ) -> Result<()> {
        for entry in walkdir::WalkDir::new(src).into_iter().filter_map(|e| e.ok()) {
            if !entry.file_type().is_file() {
                continue;
            }
            let file = entry.path();
            let rel = file.strip_prefix(src).unwrap();
            if path_has_skip_segment(rel, SKIP_COPY) {
                continue;
            }
            let rel_str = rel.to_string_lossy();
            if skip_root_junk
                && !rel_str.contains(std::path::MAIN_SEPARATOR)
                && REPO_ROOT_JUNK.iter().any(|j| rel_str.eq_ignore_ascii_case(j))
            {
                continue;
            }
            let target = dst.join(rel);
            if protect_existing_ini && target.is_file() {
                let fname = target.file_name().unwrap().to_string_lossy();
                let is_ini = target
                    .extension()
                    .map(|e| e.eq_ignore_ascii_case("ini"))
                    .unwrap_or(false);
                if is_ini || fname.eq_ignore_ascii_case("mods.txt") || fname.eq_ignore_ascii_case("mods.json") {
                    continue; // keep the user's own UE4SS settings / mod load list
                }
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(file, &target).with_context(|| format!("copying to {}", target.display()))?;
            let rel_to_win64 = target
                .strip_prefix(&self.win64)
                .unwrap_or(&target)
                .to_string_lossy()
                .replace('\\', "/");
            copied.push(rel_to_win64);
        }
        Ok(())
    }

    // ───────────────────────── Uninstall ─────────────────────────

    pub fn uninstall(&mut self, m: &ModDef) -> Result<()> {
        self.log(format!("=== Uninstalling {} ===", m.name));
        let Some(files) = self.manifest.installed.get(&m.repo).cloned() else {
            self.log("Not installed by this tool.");
            return Ok(());
        };
        let others = self.manifest.files_owned_by_others(&m.repo);
        let mut n = 0;
        for rel in files.iter().filter(|f| !others.contains(&f.replace('\\', "/"))) {
            let p = self.win64.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            match fs::remove_file(&p) {
                Ok(()) => n += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => self.log(format!("Skip {rel}: {e}")),
            }
        }
        // Prune now-empty directories under ue4ss, deepest first.
        if self.ue4ss.is_dir() {
            let mut dirs: Vec<PathBuf> = walkdir::WalkDir::new(&self.ue4ss)
                .into_iter()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_dir())
                .map(|e| e.into_path())
                .collect();
            dirs.sort_by_key(|b| std::cmp::Reverse(b.as_os_str().len()));
            for d in dirs {
                let _ = fs::remove_dir(&d); // fails silently if not empty
            }
        }
        self.manifest.remove(&m.repo);
        self.manifest.save(&self.win64)?;
        self.log(format!("Removed {n} file(s)."));
        Ok(())
    }
}

// ───────────────────────── free helper functions ─────────────────────────

fn temp_workdir(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{prefix}_{}", uuid::Uuid::new_v4().simple()))
}

fn download_to_file(client: &reqwest::blocking::Client, url: &str, dest: &Path) -> Result<()> {
    let resp = client
        .get(url)
        .send()
        .with_context(|| format!("GET {url}"))?
        .error_for_status()
        .with_context(|| format!("GET {url}"))?;
    let bytes = resp.bytes().with_context(|| format!("reading body of {url}"))?;
    fs::write(dest, &bytes).with_context(|| format!("writing {}", dest.display()))?;
    Ok(())
}

fn extract_zip(zip_path: &Path, dest: &Path) -> Result<()> {
    let file = fs::File::open(zip_path).with_context(|| format!("opening {}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("reading zip archive")?;
    archive.extract(dest).context("extracting zip archive")?;
    Ok(())
}

fn is_zip(p: &Path) -> Result<bool> {
    let mut f = fs::File::open(p)?;
    let mut buf = [0u8; 2];
    let n = f.read(&mut buf).unwrap_or(0);
    Ok(n == 2 && &buf == b"PK")
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn find_file_top_level(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.is_file()
                && p.file_name()
                    .map(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
                    .unwrap_or(false)
        })
}

fn sorted_dir_entries(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    v.sort();
    Ok(v)
}

/// If `dir` contains exactly one sub-directory and no files of its own, returns that
/// sub-directory (this is how GitHub's `archive/refs/heads/<branch>.zip` wraps a repo).
fn single_subdir_with_no_files(dir: &Path) -> Result<Option<PathBuf>> {
    let entries: Vec<PathBuf> = fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    let dirs: Vec<&PathBuf> = entries.iter().filter(|p| p.is_dir()).collect();
    let files: Vec<&PathBuf> = entries.iter().filter(|p| p.is_file()).collect();
    if dirs.len() == 1 && files.is_empty() {
        Ok(Some(dirs[0].clone()))
    } else {
        Ok(None)
    }
}

fn skipped(root: &Path, path: &Path) -> bool {
    let rel = path.strip_prefix(root).unwrap_or(path);
    path_has_skip_segment(rel, SKIP_DISCOVER)
}

fn path_has_skip_segment(rel: &Path, list: &[&str]) -> bool {
    rel.components().any(|c| {
        let s = c.as_os_str().to_string_lossy();
        list.iter().any(|skip| s.eq_ignore_ascii_case(skip))
    })
}

fn looks_like_mod(d: &Path) -> bool {
    d.join("Scripts").is_dir()
        || d.join("dlls").is_dir()
        || d.join("enabled.txt").is_file()
        || d.join("modmanager.json").is_file()
}

fn find_dir(root: &Path, name: &str, max_depth: usize) -> Option<PathBuf> {
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> = std::collections::VecDeque::new();
    queue.push_back((root.to_path_buf(), 0));
    while let Some((cur, depth)) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&cur) else { continue };
        for e in entries.filter_map(|e| e.ok()) {
            let sub = e.path();
            if !sub.is_dir() {
                continue;
            }
            let n = e.file_name().to_string_lossy().to_string();
            if SKIP_DISCOVER.iter().any(|s| n.eq_ignore_ascii_case(s)) {
                continue;
            }
            if n.eq_ignore_ascii_case(name) {
                return Some(sub);
            }
            if depth + 1 < max_depth {
                queue.push_back((sub, depth + 1));
            }
        }
    }
    None
}

pub fn python_available() -> bool {
    for exe in ["python", "py"] {
        if let Ok(output) = std::process::Command::new(exe).arg("--version").output() {
            if output.status.success() {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lutt_installer_test_{name}_{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn looks_like_mod_detects_scripts_dir() {
        let d = scratch("lookslikemod1");
        fs::create_dir_all(d.join("Scripts")).unwrap();
        assert!(looks_like_mod(&d));
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn looks_like_mod_detects_enabled_txt() {
        let d = scratch("lookslikemod2");
        fs::write(d.join("enabled.txt"), "").unwrap();
        assert!(looks_like_mod(&d));
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn find_dir_locates_nested_ue4ss_folder() {
        let d = scratch("finddir1");
        fs::create_dir_all(d.join("a/b/ue4ss")).unwrap();
        let found = find_dir(&d, "ue4ss", 5).unwrap();
        assert_eq!(found, d.join("a/b/ue4ss"));
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn find_dir_skips_dot_git() {
        let d = scratch("finddir2");
        fs::create_dir_all(d.join(".git/ue4ss")).unwrap();
        assert!(find_dir(&d, "ue4ss", 5).is_none());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn single_subdir_with_no_files_detects_github_wrapper() {
        let d = scratch("wrapper1");
        fs::create_dir_all(d.join("repo-main/inner")).unwrap();
        let found = single_subdir_with_no_files(&d).unwrap().unwrap();
        assert_eq!(found, d.join("repo-main"));
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn single_subdir_with_no_files_returns_none_when_files_present() {
        let d = scratch("wrapper2");
        fs::create_dir_all(&d.join("sub")).unwrap();
        fs::write(d.join("README.md"), "hi").unwrap();
        assert!(single_subdir_with_no_files(&d).unwrap().is_none());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn urlencode_escapes_spaces_and_keeps_safe_chars() {
        assert_eq!(urlencode("MultiplayerMod 9.zip"), "MultiplayerMod%209.zip");
        assert_eq!(urlencode("abc-DEF_123.ext~"), "abc-DEF_123.ext~");
    }

    #[test]
    fn is_zip_detects_pk_signature() {
        let d = scratch("iszip1");
        let good = d.join("good.zip");
        fs::write(&good, b"PK\x03\x04restofzip").unwrap();
        assert!(is_zip(&good).unwrap());
        let bad = d.join("bad.zip");
        fs::write(&bad, b"not a zip").unwrap();
        assert!(!is_zip(&bad).unwrap());
        fs::remove_dir_all(&d).ok();
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use std::sync::mpsc;

    fn fake_win64() -> PathBuf {
        let d = std::env::temp_dir().join(format!("lutt_integ_{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn install_payload_merges_ue4ss_layout_and_enables_new_mod() {
        let win64 = fake_win64();
        let (tx, _rx) = mpsc::channel();
        let installer = Installer::new(win64.clone(), tx).unwrap();

        // Fake extracted repo: repo/ue4ss/Mods/CoolMod/{modmanager.json, Scripts/main.lua}
        let repo = win64.join("fake_repo_src");
        let modroot = repo.join("ue4ss").join("Mods").join("CoolMod");
        fs::create_dir_all(modroot.join("Scripts")).unwrap();
        fs::write(modroot.join("modmanager.json"), "{}").unwrap();
        fs::write(modroot.join("Scripts").join("main.lua"), "-- hi").unwrap();

        let mut copied = Vec::new();
        installer
            .install_payload("CoolRepo", &repo, &mut copied, None, true)
            .unwrap();

        assert!(win64.join("ue4ss/Mods/CoolMod/modmanager.json").is_file());
        assert!(win64.join("ue4ss/Mods/CoolMod/Scripts/main.lua").is_file());
        assert!(win64.join("ue4ss/Mods/CoolMod/enabled.txt").is_file(), "new mod should auto-enable");
        assert!(copied.iter().any(|c| c.contains("CoolMod/modmanager.json")));

        fs::remove_dir_all(&win64).ok();
    }

    #[test]
    fn install_payload_bare_mod_folder_uses_folder_override() {
        let win64 = fake_win64();
        let (tx, _rx) = mpsc::channel();
        let installer = Installer::new(win64.clone(), tx).unwrap();

        // Bare repo root that IS the mod (has Scripts/ at the top).
        let repo = win64.join("fake_repo_src2");
        fs::create_dir_all(repo.join("Scripts")).unwrap();
        fs::write(repo.join("Scripts").join("main.lua"), "-- hi").unwrap();
        fs::write(repo.join("dwmapi.dll"), "junk").unwrap(); // should be skipped as root junk

        let mut copied = Vec::new();
        installer
            .install_payload("WeirdRepoName", &repo, &mut copied, Some("NiceName"), true)
            .unwrap();

        assert!(win64.join("ue4ss/Mods/NiceName/Scripts/main.lua").is_file());
        assert!(!win64.join("ue4ss/Mods/NiceName/dwmapi.dll").exists(), "root junk must not be copied into the mod folder");
        assert!(win64.join("ue4ss/Mods/NiceName/enabled.txt").is_file());

        fs::remove_dir_all(&win64).ok();
    }

    #[test]
    fn merge_tree_protects_existing_ini_but_not_other_files() {
        let win64 = fake_win64();
        let (tx, _rx) = mpsc::channel();
        let installer = Installer::new(win64.clone(), tx).unwrap();

        let dest = win64.join("ue4ss");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("UE4SS-settings.ini"), "user customised = true").unwrap();
        fs::write(dest.join("README.md"), "old").unwrap();

        let src = win64.join("new_ue4ss_pkg");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("UE4SS-settings.ini"), "fresh default").unwrap();
        fs::write(src.join("README.md"), "new").unwrap();

        let mut copied = Vec::new();
        installer.merge_tree(&src, &dest, &mut copied, true, false).unwrap();

        assert_eq!(
            fs::read_to_string(dest.join("UE4SS-settings.ini")).unwrap(),
            "user customised = true",
            "existing .ini must be preserved"
        );
        assert_eq!(fs::read_to_string(dest.join("README.md")).unwrap(), "new", "non-ini file should be overwritten");

        fs::remove_dir_all(&win64).ok();
    }

    #[test]
    fn uninstall_does_not_remove_files_shared_with_another_mod() {
        let win64 = fake_win64();
        let (tx, _rx) = mpsc::channel();
        let mut installer = Installer::new(win64.clone(), tx).unwrap();

        let shared_rel = "ue4ss/Mods/Shared/common.lua";
        let only_rel = "ue4ss/Mods/A/a_only.lua";
        fs::create_dir_all(win64.join("ue4ss/Mods/Shared")).unwrap();
        fs::create_dir_all(win64.join("ue4ss/Mods/A")).unwrap();
        fs::write(win64.join(shared_rel), "x").unwrap();
        fs::write(win64.join(only_rel), "y").unwrap();

        installer.manifest.record("Owner/A", vec![shared_rel.to_string(), only_rel.to_string()]);
        installer.manifest.record("Owner/B", vec![shared_rel.to_string()]);
        installer.manifest.save(&win64).unwrap();

        let m = ModDef { name: "A".into(), repo: "Owner/A".into(), note: None, requires_python: false, folder: None };
        installer.uninstall(&m).unwrap();

        assert!(win64.join(shared_rel).is_file(), "file shared with mod B must survive");
        assert!(!win64.join(only_rel).exists(), "file only owned by A must be removed");

        fs::remove_dir_all(&win64).ok();
    }
}
