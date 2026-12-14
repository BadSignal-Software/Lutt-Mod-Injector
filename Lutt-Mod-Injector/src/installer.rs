//! Download / install / uninstall logic. Behaviour (and every log line) mirrors the original C# `Installer`.

use crate::config::ModDef;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf, MAIN_SEPARATOR};
use std::sync::Arc;
use std::time::Duration;

pub type Res<T> = Result<T, String>;
pub type Logger = Arc<dyn Fn(&str) + Send + Sync>;

/// Tracks which files each mod installed so it can be cleanly uninstalled.
/// (`Installed` keeps its capital I: the on-disk `luttinjector.json` format is unchanged.)
#[derive(Debug, Default, Serialize, Deserialize)]
struct Manifest {
    #[serde(rename = "Installed", default)]
    installed: IndexMap<String, Vec<String>>,
}

pub struct Installer {
    agent: ureq::Agent,
    log: Logger,
    win64: PathBuf,
    ue4ss: PathBuf,
    mods_dir: PathBuf,
    manifest_path: PathBuf,
    manifest: Manifest,
}

const SKIP_DISCOVER: [&str; 4] = [".git", ".github", "Github data", "old"];
const SKIP_COPY: [&str; 3] = [".git", ".github", "Github data"];
const REPO_ROOT_JUNK: [&str; 5] = ["dwmapi.dll", "README.md", ".gitattributes", ".gitignore", "LICENSE"];

// ───────────────────────── small helpers ─────────────────────────

fn eq_ci(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
fn in_ci(list: &[&str], s: &str) -> bool {
    list.iter().any(|x| eq_ci(x, s))
}
fn file_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}
fn io_err(e: std::io::Error) -> String {
    e.to_string()
}
fn sort_key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// `Directory.GetFileSystemEntries` (sorted, like NTFS enumerates).
fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    v.sort_by_key(|p| sort_key(p));
    v
}
fn sub_dirs(dir: &Path) -> Vec<PathBuf> {
    entries(dir).into_iter().filter(|p| p.is_dir()).collect()
}
fn files_in(dir: &Path) -> Vec<PathBuf> {
    entries(dir).into_iter().filter(|p| p.is_file()).collect()
}
/// `Directory.GetDirectories(dir, "*", AllDirectories)` – pre-order.
fn dirs_recursive(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for d in sub_dirs(dir) {
        out.push(d.clone());
        out.extend(dirs_recursive(&d));
    }
    out
}
/// `Directory.GetFiles(dir, "*", AllDirectories)`.
fn files_recursive(dir: &Path) -> Vec<PathBuf> {
    let mut out = files_in(dir);
    for d in sub_dirs(dir) {
        out.extend(files_recursive(&d));
    }
    out
}
/// `Directory.GetFiles(dir, name, TopDirectoryOnly).FirstOrDefault()` (Windows file names are case-insensitive).
fn find_file_top(dir: &Path, name: &str) -> Option<PathBuf> {
    files_in(dir).into_iter().find(|f| eq_ci(&file_name(f), name))
}
fn rel_path(base: &Path, p: &Path) -> PathBuf {
    p.strip_prefix(base).map(|r| r.to_path_buf()).unwrap_or_else(|_| p.to_path_buf())
}
fn rel_str(base: &Path, p: &Path) -> String {
    rel_path(base, p).to_string_lossy().into_owned()
}
fn has_sep(p: &Path) -> bool {
    p.components().count() > 1
}
fn is_empty_dir(p: &Path) -> bool {
    fs::read_dir(p).map(|mut r| r.next().is_none()).unwrap_or(false)
}

/// `{n:N0}`
fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `Uri.EscapeDataString`
fn escape_data_string(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn unique_temp(prefix: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}{:x}{:x}{:x}", std::process::id(), nanos, n))
}

fn http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            format!("Response status code does not indicate success: {} ({}).", code, resp.status_text())
        }
        ureq::Error::Transport(t) => t.to_string(),
    }
}

fn is_zip_file(path: &Path) -> bool {
    let mut b = [0u8; 2];
    match fs::File::open(path).and_then(|mut f| f.read_exact(&mut b)) {
        Ok(()) => b[0] == b'P' && b[1] == b'K',
        Err(_) => false,
    }
}

fn skipped(root: &Path, path: &Path) -> bool {
    rel_path(root, path)
        .components()
        .any(|c| in_ci(&SKIP_DISCOVER, &c.as_os_str().to_string_lossy()))
}

fn looks_like_mod(d: &Path) -> bool {
    d.join("Scripts").is_dir()
        || d.join("dlls").is_dir()
        || d.join("enabled.txt").is_file()
        || d.join("modmanager.json").is_file()
}

/// Breadth-first search for a sub-folder called `name` (case-insensitive), up to `max_depth` levels.
fn find_dir(root: &Path, name: &str, max_depth: usize) -> Option<PathBuf> {
    let mut q: VecDeque<(PathBuf, usize)> = VecDeque::new();
    q.push_back((root.to_path_buf(), 0));
    while let Some((cur, depth)) = q.pop_front() {
        for sub in sub_dirs(&cur) {
            let n = file_name(&sub);
            if in_ci(&SKIP_DISCOVER, &n) {
                continue;
            }
            if eq_ci(&n, name) {
                return Some(sub);
            }
            if depth + 1 < max_depth {
                q.push_back((sub, depth + 1));
            }
        }
    }
    None
}

fn python_available() -> bool {
    for exe in ["python", "py"] {
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        if let Ok(mut child) = cmd.spawn() {
            let start = std::time::Instant::now();
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        if status.success() {
                            return true;
                        }
                        break;
                    }
                    Ok(None) if start.elapsed() < Duration::from_millis(3000) => {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    _ => {
                        let _ = child.kill();
                        break;
                    }
                }
            }
        }
    }
    false
}

// ───────────────────────── Installer ─────────────────────────

impl Installer {
    pub fn new(win64_path: &Path, logger: Logger) -> Self {
        let win64 = win64_path.to_path_buf();
        let ue4ss = win64.join("ue4ss");
        let mods_dir = ue4ss.join("Mods");
        let manifest_path = win64.join("luttinjector.json");
        let agent = ureq::AgentBuilder::new()
            .user_agent("LuttInjector/1.0")
            .timeout(Duration::from_secs(5 * 60))
            .build();
        let mut s = Self { agent, log: logger, win64, ue4ss, mods_dir, manifest_path, manifest: Manifest::default() };
        s.load_manifest();
        s
    }

    fn log(&self, s: &str) {
        (self.log)(s);
    }

    fn load_manifest(&mut self) {
        self.manifest = fs::read_to_string(&self.manifest_path)
            .ok()
            .and_then(|t| serde_json::from_str::<Manifest>(t.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default();
    }

    fn save_manifest(&self) -> Res<()> {
        let text = serde_json::to_string_pretty(&self.manifest).map_err(|e| e.to_string())?;
        fs::write(&self.manifest_path, text).map_err(io_err)
    }

    #[allow(dead_code)]
    pub fn is_installed(&self, repo: &str) -> bool {
        self.manifest.installed.contains_key(repo)
    }

    // ── UE4SS runtime: dwmapi.dll proxy + ue4ss\UE4SS.dll, settings, signatures, default mods ──
    pub fn ue4ss_present(&self) -> bool {
        self.win64.join("dwmapi.dll").is_file() && self.ue4ss.join("UE4SS.dll").is_file()
    }

    fn download(&self, url: &str, dest: &Path) -> Res<()> {
        let resp = self.agent.get(url).call().map_err(http_error)?;
        let mut reader = resp.into_reader();
        let mut f = fs::File::create(dest).map_err(io_err)?;
        std::io::copy(&mut reader, &mut f).map_err(io_err)?;
        f.flush().map_err(io_err)?;
        Ok(())
    }

    fn get_string(&self, url: &str) -> Res<String> {
        self.agent.get(url).call().map_err(http_error)?.into_string().map_err(io_err)
    }

    /// Downloads the official UE4SS build from GitHub when its files are missing (or when `force` is true).
    /// Existing settings, mods, mods.txt/json and signatures are never overwritten; only the two core DLLs are.
    pub fn ensure_ue4ss(&self, force: bool) -> Res<()> {
        self.ensure_ue4ss_from(force, "UE4SS-RE/RE-UE4SS", "experimental-latest")
    }

    pub fn ensure_ue4ss_from(&self, force: bool, repo: &str, tag: &str) -> Res<()> {
        if !force && self.ue4ss_present() {
            self.log("UE4SS already installed.");
            return Ok(());
        }
        self.log("=== UE4SS runtime ===");
        let work = unique_temp("LuttInjector_ue_");
        fs::create_dir_all(&work).map_err(io_err)?;
        let result = self.ensure_ue4ss_inner(&work, repo, tag);
        let _ = fs::remove_dir_all(&work);
        result
    }

    fn ensure_ue4ss_inner(&self, work: &Path, repo: &str, tag: &str) -> Res<()> {
        // Try the experimental build first (matches the dwmapi.dll + ue4ss\ layout), then the latest stable release.
        let sources = [
            format!("https://api.github.com/repos/{repo}/releases/tags/{tag}"),
            format!("https://api.github.com/repos/{repo}/releases/latest"),
        ];
        let mut found: Option<(String, String)> = None; // (url, asset name)
        for api in &sources {
            let attempt = (|| -> Res<Option<(String, String)>> {
                let short = &api[api.find("/repos/").map(|i| i + 7).unwrap_or(0)..];
                self.log(&format!("Looking up UE4SS release: {short}"));
                let doc: serde_json::Value =
                    serde_json::from_str(&self.get_string(api)?).map_err(|e| e.to_string())?;
                let arr = doc
                    .get("assets")
                    .and_then(|a| a.as_array())
                    .ok_or_else(|| "The given key 'assets' was not present in the dictionary.".to_string())?;
                let mut assets: Vec<(String, String)> = Vec::new();
                for a in arr {
                    let name = a
                        .get("name")
                        .ok_or_else(|| "The given key 'name' was not present in the dictionary.".to_string())?
                        .as_str()
                        .unwrap_or("")
                        .to_string();
                    let url = a
                        .get("browser_download_url")
                        .ok_or_else(|| {
                            "The given key 'browser_download_url' was not present in the dictionary.".to_string()
                        })?
                        .as_str()
                        .unwrap_or("")
                        .to_string();
                    assets.push((name, url));
                }
                let assets: Vec<(String, String)> = assets
                    .into_iter()
                    .filter(|(n, _)| {
                        let l = n.to_lowercase();
                        l.ends_with(".zip") && !l.contains("zdev") && !l.contains("signatures") && !l.contains("config")
                    })
                    .collect();
                // Prefer UE4SS_v*.zip, otherwise any remaining UE4SS*.zip
                let pick = assets
                    .iter()
                    .find(|(n, _)| n.to_lowercase().starts_with("ue4ss_v"))
                    .or_else(|| assets.iter().find(|(n, _)| n.to_lowercase().contains("ue4ss")));
                if let Some((n, u)) = pick {
                    return Ok(Some((u.clone(), n.clone())));
                }
                let names: Vec<&str> = assets.iter().map(|(n, _)| n.as_str()).collect();
                self.log(&format!("No matching zip. Assets seen: {}", names.join(", ")));
                Ok(None)
            })();
            match attempt {
                Ok(Some(hit)) => {
                    found = Some(hit);
                    break;
                }
                Ok(None) => {}
                Err(e) => self.log(&format!("  lookup failed: {e}")),
            }
        }
        let (url, asset_name) =
            found.ok_or_else(|| "Could not find a UE4SS zip on GitHub (check your internet connection).".to_string())?;

        self.log(&format!("Downloading {asset_name}"));
        let zip_path = work.join("ue4ss.zip");
        self.download(&url, &zip_path)?;
        let root = work.join("x");
        extract_zip(&zip_path, &root)?;

        // New layout: dwmapi.dll at zip root + ue4ss\ folder. Old layout: everything at root.
        let ue_sub = root.join("ue4ss");
        let src_root = if ue_sub.is_dir() { ue_sub } else { root.clone() };
        fs::create_dir_all(&self.ue4ss).map_err(io_err)?;

        let proxy = find_file_top(&root, "dwmapi.dll")
            .ok_or_else(|| "dwmapi.dll not found in the UE4SS package.".to_string())?;
        fs::copy(&proxy, self.win64.join("dwmapi.dll")).map_err(io_err)?;
        self.log("Installed dwmapi.dll");

        let mut n2 = 0;
        for file in files_recursive(&src_root) {
            let rel = rel_path(&src_root, &file);
            if src_root == root && eq_ci(&rel.to_string_lossy(), "dwmapi.dll") {
                continue;
            }
            let dest = self.ue4ss.join(&rel);
            let is_core = eq_ci(&file_name(&dest), "UE4SS.dll");
            if dest.exists() && !is_core {
                continue; // keep user's settings / mods
            }
            if let Some(p) = dest.parent() {
                fs::create_dir_all(p).map_err(io_err)?;
            }
            fs::copy(&file, &dest).map_err(io_err)?;
            n2 += 1;
        }
        if !self.ue4ss_present() {
            return Err("Install finished but dwmapi.dll / ue4ss\\UE4SS.dll are still missing.".into());
        }
        self.log(&format!("Installed UE4SS ({n2} file(s)). Verified: dwmapi.dll + ue4ss\\UE4SS.dll present."));
        self.log("Run the game once so UE4SS can finish setting itself up.");
        Ok(())
    }

    // ── Install / update one repo ──
    pub fn install(&mut self, m: &ModDef, branch: &str) -> Res<()> {
        self.log(&format!("=== {} ===", m.name));
        let work = unique_temp("LuttInjector_");
        fs::create_dir_all(&work).map_err(io_err)?;
        let result = self.install_inner(m, branch, &work);
        let _ = fs::remove_dir_all(&work);
        result
    }

    fn install_inner(&mut self, m: &ModDef, branch: &str, work: &Path) -> Res<()> {
        // 1. Download repo source archive
        let url = format!("https://github.com/{}/archive/refs/heads/{}.zip", m.repo, branch);
        self.log(&format!("Downloading {url}"));
        let zip_path = work.join("repo.zip");
        self.download(&url, &zip_path)?;
        let mut repo_dir = work.join("repo");
        extract_zip(&zip_path, &repo_dir)?;
        // GitHub wraps everything in a single top-level folder.
        let top = sub_dirs(&repo_dir);
        if top.len() == 1 && files_in(&repo_dir).is_empty() {
            repo_dir = top[0].clone();
        }

        let mut copied: Vec<String> = Vec::new();
        self.log("Repo contents:");
        for e in entries(&repo_dir) {
            if e.is_dir() {
                let kids: Vec<String> = entries(&e)
                    .iter()
                    .map(|k| format!("{}{}", file_name(k), if k.is_dir() { "/" } else { "" }))
                    .take(10)
                    .collect();
                self.log(&format!("  {}/  [{}]", file_name(&e), kids.join(", ")));
            } else {
                let len = fs::metadata(&e).map(|m| m.len()).unwrap_or(0);
                self.log(&format!("  {} ({} B)", file_name(&e), thousands(len)));
            }
        }

        // 2. Loader (UE4SS proxy dll) – only if the game doesn't have it yet
        if let Some(dll) = find_file_top(&repo_dir, "dwmapi.dll") {
            let target = self.win64.join("dwmapi.dll");
            if !target.exists() {
                fs::copy(&dll, &target).map_err(io_err)?;
                self.log("Installed UE4SS loader (dwmapi.dll).");
                copied.push("dwmapi.dll".to_string());
            } else {
                self.log("dwmapi.dll already present, leaving it alone.");
            }
        }

        // 3. Payloads: scan the repo itself first (mods may sit in sub-folders such as MultiplayerMod/),
        //    and fall back to any .zip packages in the repo root if nothing was found.
        let repo_name = m.repo.split('/').nth(1).unwrap_or(&m.repo).to_string();
        let count_before = copied.len();
        self.install_payload(&repo_name, &repo_dir, &mut copied, m.folder.as_deref(), true)?;

        if copied.len() == count_before {
            for z in files_in(&repo_dir)
                .into_iter()
                .filter(|f| file_name(f).to_lowercase().ends_with(".zip"))
            {
                let stem = z.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let d = work.join(format!("pl_{stem}"));
                self.log(&format!("Found package {}", file_name(&z)));
                self.ensure_real_zip(&z, &m.repo, branch)?;
                extract_zip(&z, &d)?;
                self.install_payload(&stem, &d, &mut copied, m.folder.as_deref(), false)?;
            }
        }

        if copied.is_empty() {
            self.log("WARNING: nothing recognisable as a UE4SS mod was found in this repo.");
        }

        // Verify: which mod folders did this install and will they load?
        let prefix = format!("{}{}{}", Path::new("ue4ss").join("Mods").to_string_lossy(), "", MAIN_SEPARATOR);
        let mut seen: Vec<String> = Vec::new();
        for c in &copied {
            if c.to_lowercase().starts_with(&prefix.to_lowercase()) {
                let name = c[prefix.len()..].split(MAIN_SEPARATOR).next().unwrap_or("").to_string();
                if !seen.iter().any(|s| eq_ci(s, &name)) {
                    seen.push(name);
                }
            }
        }
        for name in seen {
            let en = self.mods_dir.join(&name).join("enabled.txt").is_file();
            self.log(&format!(
                "  mod folder '{}': enabled.txt {}",
                name,
                if en { "present" } else { "MISSING (mod will not load)" }
            ));
        }

        // 4. Prereqs
        if m.requires_python && !python_available() {
            self.log("NOTE: Python 3 was not found on PATH. Install it from python.org (tick 'Add to PATH').");
        }

        self.manifest.installed.insert(m.repo.clone(), copied.clone());
        self.save_manifest()?;
        self.log(&format!("Done: {} file(s) installed.", copied.len()));
        Ok(())
    }

    // GitHub's repo archive contains only a ~130-byte text "pointer" for Git LFS files instead of the real
    // file. Detect that, and fetch the real file through github.com/<repo>/raw/<branch>/<file> (resolves LFS).
    fn ensure_real_zip(&self, zip_path: &Path, repo: &str, branch: &str) -> Res<()> {
        let name = file_name(zip_path);
        let len = fs::metadata(zip_path).map(|m| m.len()).unwrap_or(0);
        if len < 4096 && !is_zip_file(zip_path) {
            let head = fs::read_to_string(zip_path).unwrap_or_default();
            if head.to_lowercase().starts_with("version https://git-lfs") {
                self.log(&format!("{name} is a Git LFS pointer - downloading the real file..."));
                let url = format!("https://github.com/{}/raw/{}/{}", repo, branch, escape_data_string(&name));
                self.download(&url, zip_path)?;
            }
        }
        if !is_zip_file(zip_path) {
            return Err(format!("{name} is not a valid zip file (download failed or file is corrupt)."));
        }
        Ok(())
    }

    // All mods share one structure (Mods\<Name>\ with enabled.txt / modmanager.json / scripts), wherever
    // they sit in the repo: inside a ue4ss\ folder, a Mods\ folder, or as plain sub-folders.
    pub(crate) fn install_payload(
        &mut self,
        name: &str,
        dir: &Path,
        copied: &mut Vec<String>,
        folder_override: Option<&str>,
        is_repo_root: bool,
    ) -> Res<()> {
        // Case A: contains a ue4ss folder → merge into Win64/ue4ss
        if let Some(ue) = find_dir(dir, "ue4ss", 5) {
            self.log(&format!("[{name}] ue4ss layout ({}) → merging", rel_str(dir, &ue)));
            let before = self.existing_mods();
            self.merge_tree(&ue, &self.ue4ss.clone(), copied, true, false)?;
            self.enable_new_mods(&ue.join("Mods"), &before);
            return Ok(());
        }

        // Case B: contains a Mods folder
        if let Some(mods) = find_dir(dir, "Mods", 5) {
            self.log(&format!("[{name}] Mods layout ({}) → merging", rel_str(dir, &mods)));
            let before = self.existing_mods();
            self.merge_tree(&mods, &self.mods_dir.clone(), copied, true, false)?;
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
            let mut subs = dirs_recursive(dir);
            subs.sort_by_key(|p| p.to_string_lossy().len()); // OrderBy(x => x.Length) – stable
            for sub in subs {
                let s = sub.to_string_lossy().into_owned();
                if !skipped(dir, &sub)
                    && looks_like_mod(&sub)
                    && !mod_folders
                        .iter()
                        .any(|m| s.starts_with(&format!("{}{}", m.to_string_lossy(), MAIN_SEPARATOR)))
                {
                    mod_folders.push(sub);
                }
            }
        }

        if mod_folders.is_empty() {
            self.log(&format!("[{name}] no mod folders found."));
            return Ok(());
        }
        let listing: Vec<String> = mod_folders
            .iter()
            .map(|f| if f == dir { "(repo root)".to_string() } else { rel_str(dir, f) })
            .collect();
        self.log(&format!("[{name}] found {} mod folder(s): {}", mod_folders.len(), listing.join(", ")));

        for mf in &mod_folders {
            // Explicit name from mods.json wins when the repo holds exactly one mod.
            let mod_name = match folder_override {
                Some(o) if mod_folders.len() == 1 => o.to_string(),
                _ => {
                    if mf == dir {
                        name.to_string()
                    } else {
                        file_name(mf)
                    }
                }
            };
            let dest = self.mods_dir.join(&mod_name);
            self.log(&format!("[{name}] → ue4ss\\Mods\\{mod_name}"));
            self.merge_tree(mf, &dest, copied, false, mf == dir && is_repo_root)?;
            self.enable_mod(&mod_name);
        }
        Ok(())
    }

    fn merge_tree(
        &self,
        src: &Path,
        dst: &Path,
        copied: &mut Vec<String>,
        protect_existing_ini: bool,
        skip_root_junk: bool,
    ) -> Res<()> {
        for file in files_recursive(src) {
            let rel = rel_path(src, &file);
            if rel.components().any(|c| in_ci(&SKIP_COPY, &c.as_os_str().to_string_lossy())) {
                continue;
            }
            if skip_root_junk && !has_sep(&rel) && in_ci(&REPO_ROOT_JUNK, &rel.to_string_lossy()) {
                continue;
            }
            let target = dst.join(&rel);
            // Keep the user's own UE4SS settings / mod load list.
            if protect_existing_ini && target.exists() {
                let tn = file_name(&target);
                if tn.to_lowercase().ends_with(".ini") || eq_ci(&tn, "mods.txt") || eq_ci(&tn, "mods.json") {
                    continue;
                }
            }
            if let Some(p) = target.parent() {
                fs::create_dir_all(p).map_err(io_err)?;
            }
            fs::copy(&file, &target).map_err(io_err)?;
            copied.push(rel_str(&self.win64, &target));
        }
        Ok(())
    }

    fn existing_mods(&self) -> HashSet<String> {
        if self.mods_dir.is_dir() {
            sub_dirs(&self.mods_dir).iter().map(|d| file_name(d).to_lowercase()).collect()
        } else {
            HashSet::new()
        }
    }

    // Enable only mods that are NEW and carry a modmanager.json (the BadSignal convention).
    // Mods that already existed keep whatever enabled/disabled state the user chose.
    fn enable_new_mods(&self, mods_src: &Path, before: &HashSet<String>) {
        if !mods_src.is_dir() {
            return;
        }
        for d in sub_dirs(mods_src) {
            let n = file_name(&d);
            if before.contains(&n.to_lowercase()) {
                continue;
            }
            if d.join("modmanager.json").is_file() {
                self.enable_mod(&n);
            }
        }
    }

    // Your mods load via enabled.txt (UE4SS honours it regardless of mods.txt / mods.json).
    fn enable_mod(&self, mod_name: &str) {
        let mod_path = self.mods_dir.join(mod_name);
        let f = mod_path.join("enabled.txt");
        if mod_path.is_dir() && !f.exists() {
            match fs::write(&f, "") {
                Ok(()) => self.log(&format!("Enabled {mod_name} (enabled.txt)")),
                Err(e) => self.log(&format!("Could not enable {mod_name}: {e}")),
            }
        }
    }

    // ── Uninstall ──
    pub fn uninstall(&mut self, m: &ModDef) -> Res<()> {
        self.log(&format!("=== Uninstalling {} ===", m.name));
        let files = match self.manifest.installed.get(&m.repo) {
            Some(f) => f.clone(),
            None => {
                self.log("Not installed by this tool.");
                return Ok(());
            }
        };
        // Don't remove files another installed mod also owns.
        let others: HashSet<String> = self
            .manifest
            .installed
            .iter()
            .filter(|(k, _)| **k != m.repo)
            .flat_map(|(_, v)| v.iter().map(|s| s.to_lowercase()))
            .collect();
        let mut n = 0;
        for rel in files.iter().filter(|f| !others.contains(&f.to_lowercase())) {
            let p = self.win64.join(rel);
            if p.is_file() {
                match fs::remove_file(&p) {
                    Ok(()) => n += 1,
                    Err(e) => self.log(&format!("Skip {rel}: {e}")),
                }
            }
        }
        if self.ue4ss.is_dir() {
            let mut dirs = dirs_recursive(&self.ue4ss);
            dirs.sort_by_key(|d| std::cmp::Reverse(d.to_string_lossy().len()));
            for d in dirs {
                if is_empty_dir(&d) {
                    let _ = fs::remove_dir(&d);
                }
            }
        }
        self.manifest.installed.shift_remove(&m.repo);
        self.save_manifest()?;
        self.log(&format!("Removed {n} file(s)."));
        Ok(())
    }
}

fn extract_zip(zip_path: &Path, dest: &Path) -> Res<()> {
    let f = fs::File::open(zip_path).map_err(io_err)?;
    let mut archive = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    fs::create_dir_all(dest).map_err(io_err)?;
    archive.extract(dest).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn mk(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn new_installer() -> (Installer, PathBuf, Arc<Mutex<Vec<String>>>) {
        let win64 = unique_temp("lutt_test_win64_");
        fs::create_dir_all(&win64).unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let l2 = lines.clone();
        let log: Logger = Arc::new(move |s: &str| l2.lock().unwrap().push(s.to_string()));
        (Installer::new(&win64, log), win64, lines)
    }

    fn moddef() -> ModDef {
        ModDef { name: "Test".into(), repo: "o/r".into(), note: None, requires_python: false, folder: None }
    }

    #[test]
    fn thousands_and_escape() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(escape_data_string("My Mod (v2).zip"), "My%20Mod%20%28v2%29.zip");
    }

    #[test]
    fn case_c_bare_mod_with_override_and_junk_skipped() {
        let (mut ins, win64, _) = new_installer();
        let repo = unique_temp("lutt_test_repo_");
        mk(&repo.join("Scripts/main.lua"), "print(1)");
        mk(&repo.join("README.md"), "junk");
        mk(&repo.join("dwmapi.dll"), "junk");
        mk(&repo.join("modmanager.json"), "{}");
        mk(&repo.join(".git/config"), "junk");
        let mut copied = Vec::new();
        ins.install_payload("Repo", &repo, &mut copied, Some("MyMod"), true).unwrap();
        let m = win64.join("ue4ss/Mods/MyMod");
        assert!(m.join("Scripts/main.lua").is_file());
        assert!(m.join("modmanager.json").is_file());
        assert!(m.join("enabled.txt").is_file());
        assert!(!m.join("README.md").exists());
        assert!(!m.join("dwmapi.dll").exists());
        assert!(!m.join(".git").exists());
        assert_eq!(copied.len(), 2);
    }

    #[test]
    fn case_a_ue4ss_layout_protects_ini_and_enables_new_mods() {
        let (mut ins, win64, _) = new_installer();
        mk(&win64.join("ue4ss/UE4SS-settings.ini"), "mine");
        mk(&win64.join("ue4ss/Mods/Old/enabled.txt"), "");
        let repo = unique_temp("lutt_test_repo_");
        mk(&repo.join("ue4ss/UE4SS-settings.ini"), "theirs");
        mk(&repo.join("ue4ss/Mods/New/modmanager.json"), "{}");
        mk(&repo.join("ue4ss/Mods/New/Scripts/main.lua"), "x");
        mk(&repo.join("ue4ss/Mods/Old/modmanager.json"), "{}");
        let mut copied = Vec::new();
        ins.install_payload("Repo", &repo, &mut copied, None, true).unwrap();
        assert_eq!(fs::read_to_string(win64.join("ue4ss/UE4SS-settings.ini")).unwrap(), "mine");
        assert!(win64.join("ue4ss/Mods/New/enabled.txt").is_file());
        assert!(win64.join("ue4ss/Mods/Old/modmanager.json").is_file());
    }

    #[test]
    fn case_b_mods_layout() {
        let (mut ins, win64, _) = new_installer();
        let repo = unique_temp("lutt_test_repo_");
        mk(&repo.join("stuff/Mods/Cool/Scripts/main.lua"), "x");
        mk(&repo.join("stuff/Mods/Cool/modmanager.json"), "{}");
        let mut copied = Vec::new();
        ins.install_payload("Repo", &repo, &mut copied, None, true).unwrap();
        assert!(win64.join("ue4ss/Mods/Cool/enabled.txt").is_file());
    }

    #[test]
    fn case_c_subfolders_outermost_only() {
        let (mut ins, win64, _) = new_installer();
        let repo = unique_temp("lutt_test_repo_");
        mk(&repo.join("A/Scripts/a.lua"), "x");
        mk(&repo.join("A/Inner/Scripts/b.lua"), "x");
        mk(&repo.join("B/enabled.txt"), "");
        mk(&repo.join("old/C/Scripts/c.lua"), "x");
        let mut copied = Vec::new();
        ins.install_payload("Repo", &repo, &mut copied, None, true).unwrap();
        assert!(win64.join("ue4ss/Mods/A/Scripts/a.lua").is_file());
        assert!(win64.join("ue4ss/Mods/B/enabled.txt").is_file());
        assert!(!win64.join("ue4ss/Mods/Inner").exists());
        assert!(!win64.join("ue4ss/Mods/C").exists());
    }

    #[test]
    fn uninstall_removes_only_owned_files_and_empty_dirs() {
        let (mut ins, win64, lines) = new_installer();
        let repo = unique_temp("lutt_test_repo_");
        mk(&repo.join("Scripts/main.lua"), "x");
        let mut copied = Vec::new();
        ins.install_payload("Repo", &repo, &mut copied, Some("M1"), true).unwrap();
        ins.manifest.installed.insert("o/r".into(), copied.clone());
        // a second repo sharing one file must keep it alive
        ins.manifest.installed.insert("o/other".into(), vec![copied[0].clone()]);
        ins.save_manifest().unwrap();
        ins.uninstall(&moddef()).unwrap();
        assert!(!ins.manifest.installed.contains_key("o/r"));
        assert!(ins.manifest.installed.contains_key("o/other"));
        assert!(win64.join(&copied[0]).is_file(), "shared file must survive");
        assert!(lines.lock().unwrap().iter().any(|l| l == "Removed 0 file(s)." || l.starts_with("Removed ")));

        // now removing the other repo deletes everything and prunes empty folders
        let other = ModDef { repo: "o/other".into(), ..moddef() };
        ins.uninstall(&other).unwrap();
        assert!(!win64.join(&copied[0]).exists());

        // on-disk manifest keeps the original format
        let text = fs::read_to_string(win64.join("luttinjector.json")).unwrap();
        assert!(text.contains("\"Installed\""));

        // not installed
        ins.uninstall(&moddef()).unwrap();
        assert_eq!(lines.lock().unwrap().last().unwrap(), "Not installed by this tool.");
    }

    #[test]
    fn invalid_zip_is_rejected() {
        let (ins, _win64, _) = new_installer();
        let p = unique_temp("lutt_fake_").with_extension("zip");
        fs::write(&p, "not a zip").unwrap();
        let err = ins.ensure_real_zip(&p, "o/r", "main").unwrap_err();
        assert!(err.contains("is not a valid zip file"));
    }

    #[test]
    fn zip_round_trip_extract() {
        let dir = unique_temp("lutt_zip_");
        fs::create_dir_all(&dir).unwrap();
        let zp = dir.join("t.zip");
        {
            let f = fs::File::create(&zp).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("top/a.txt", opts).unwrap();
            w.write_all(b"hi").unwrap();
            w.finish().unwrap();
        }
        extract_zip(&zp, &dir.join("out")).unwrap();
        assert_eq!(fs::read_to_string(dir.join("out/top/a.txt")).unwrap(), "hi");
    }
}
