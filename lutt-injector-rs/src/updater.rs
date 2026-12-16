//! Checks GitHub Releases for a newer build of this (Rust) app and, if the user agrees,
//! downloads and installs it. Mirrors `Updater.cs`: a running .exe can't overwrite its own
//! file on Windows, so install drops the new build next to the current one and hands off
//! to a tiny batch script that waits for this process to exit, swaps the files, and
//! relaunches.
//!
//! The Rust and C# builds are published as separate assets in the same GitHub release
//! (see README for the asset-naming convention), so each engine's updater only ever
//! offers to replace itself.

use anyhow::{anyhow, Context, Result};
use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const REPO: &str = "BadSignal-Software/Lutt-Mod-Injector";

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: (u64, u64, u64),
    pub version_text: String,
    pub tag_name: String,
    pub download_url: String,
    pub notes: Option<String>,
}

fn client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent("LuttInjectorRust-Updater/1.0")
        .timeout(Duration::from_secs(15))
        .build()
        .context("building updater HTTP client")
}

/// Pulls `major.minor.patch` out of a free-form tag like `v4.1.0` or `rust-v4.1.0`.
fn parse_version(tag: &str) -> Option<(u64, u64, u64)> {
    let re = Regex::new(r"(\d+)\.(\d+)\.(\d+)").ok()?;
    let caps = re.captures(tag)?;
    Some((
        caps[1].parse().ok()?,
        caps[2].parse().ok()?,
        caps[3].parse().ok()?,
    ))
}

pub fn check(current_version: (u64, u64, u64)) -> Result<Option<UpdateInfo>> {
    let http = client()?;
    let resp = http
        .get(format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .send()?;
    if !resp.status().is_success() {
        return Ok(None); // no releases published yet, rate-limited, offline, etc.
    }
    let json: serde_json::Value = resp.json()?;
    let tag = json["tag_name"].as_str().unwrap_or_default().to_string();
    let Some(remote_version) = parse_version(&tag) else {
        return Ok(None);
    };
    if remote_version <= current_version {
        return Ok(None); // up to date
    }

    let download_url = json["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            let name = a["name"].as_str()?;
            let url = a["browser_download_url"].as_str()?;
            Some((name.to_string(), url.to_string()))
        })
        // Prefer an asset that's clearly the Rust build; fall back to any .exe.
        .find(|(name, _)| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".exe") && (lower.contains("rust") || lower.contains("luttinjectorrust"))
        })
        .or_else(|| {
            json["assets"].as_array().into_iter().flatten().find_map(|a| {
                let name = a["name"].as_str()?;
                if name.to_ascii_lowercase().ends_with(".exe") {
                    Some((name.to_string(), a["browser_download_url"].as_str()?.to_string()))
                } else {
                    None
                }
            })
        })
        .map(|(_, url)| url);

    let Some(download_url) = download_url else {
        return Ok(None); // release exists but has no matching .exe asset yet
    };

    let notes = json["body"].as_str().map(|s| s.to_string());
    Ok(Some(UpdateInfo {
        version: remote_version,
        version_text: format!("{}.{}.{}", remote_version.0, remote_version.1, remote_version.2),
        tag_name: tag,
        download_url,
        notes,
    }))
}

/// Downloads the new build, verifies it looks like a real `.exe` (MZ header), and hands
/// off to a generated batch script that waits for this process to exit, replaces the
/// file, and relaunches it. Call `std::process::exit` (or just let `main` return) right
/// after this succeeds.
pub fn download_and_install(info: &UpdateInfo, log: impl Fn(&str)) -> Result<()> {
    let exe_path = std::env::current_exe().context("determining the running exe's path")?;
    let dir = exe_path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let new_exe = dir.join("LuttInjectorRust.update.exe");

    log(&format!("Downloading {}", info.download_url));
    let http = client()?;
    let bytes = http
        .get(&info.download_url)
        .send()?
        .error_for_status()?
        .bytes()?;
    fs::write(&new_exe, &bytes).context("writing downloaded update")?;

    {
        let mut f = fs::File::open(&new_exe)?;
        use std::io::Read;
        let mut header = [0u8; 2];
        let n = f.read(&mut header).unwrap_or(0);
        if n != 2 || &header != b"MZ" {
            let _ = fs::remove_file(&new_exe);
            return Err(anyhow!("Downloaded file doesn't look like a valid .exe."));
        }
    }
    log("Download verified. Handing off to the updater...");

    write_and_launch_update_script(&exe_path, &new_exe)
}

#[cfg(windows)]
fn write_and_launch_update_script(exe_path: &Path, new_exe: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let script = std::env::temp_dir().join(format!(
        "LuttInjectorRust_update_{}.bat",
        uuid::Uuid::new_v4().simple()
    ));
    let pid = std::process::id();
    let exe_str = exe_path.display();
    let new_str = new_exe.display();
    let contents = format!(
        "@echo off\r\n\
         set tries=0\r\n\
         :wait\r\n\
         tasklist /fi \"PID eq {pid}\" | find \"{pid}\" >nul\r\n\
         if not errorlevel 1 (\r\n\
         \x20 set /a tries+=1\r\n\
         \x20 if %tries% GEQ 30 goto giveup\r\n\
         \x20 timeout /t 1 /nobreak >nul\r\n\
         \x20 goto wait\r\n\
         )\r\n\
         set tries=0\r\n\
         :replace\r\n\
         move /y \"{new_str}\" \"{exe_str}\" >nul 2>&1\r\n\
         if errorlevel 1 (\r\n\
         \x20 set /a tries+=1\r\n\
         \x20 if %tries% GEQ 30 goto giveup\r\n\
         \x20 timeout /t 1 /nobreak >nul\r\n\
         \x20 goto replace\r\n\
         )\r\n\
         start \"\" \"{exe_str}\"\r\n\
         goto cleanup\r\n\
         :giveup\r\n\
         start \"\" \"{exe_str}\"\r\n\
         :cleanup\r\n\
         del \"%~f0\"\r\n"
    );
    fs::write(&script, contents).context("writing update script")?;

    std::process::Command::new("cmd.exe")
        .arg("/c")
        .arg(&script)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .context("launching update script")?;
    Ok(())
}

#[cfg(not(windows))]
fn write_and_launch_update_script(_exe_path: &Path, _new_exe: &Path) -> Result<()> {
    Err(anyhow!("Self-update is only implemented for Windows."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_semver_tag() {
        assert_eq!(parse_version("v4.1.0"), Some((4, 1, 0)));
    }

    #[test]
    fn parses_prefixed_tag() {
        assert_eq!(parse_version("rust-v4.2.10"), Some((4, 2, 10)));
    }

    #[test]
    fn rejects_tag_with_no_version() {
        assert_eq!(parse_version("latest"), None);
    }
}
