//! Mirrors the C# build's `Process.GetProcessesByName("LightUpTheTown-Win64-Shipping")`
//! guard: installing or uninstalling mods while the game is running can corrupt files
//! that are memory-mapped or locked open.

const GAME_PROCESS_NAME: &str = "LightUpTheTown-Win64-Shipping";

#[cfg(windows)]
pub fn is_game_running() -> bool {
    // `tasklist /FI "IMAGENAME eq <name>.exe"` prints a "no tasks" message when nothing
    // matches and a table row (containing the exe name) when something does; checking
    // for the name in stdout avoids needing a CSV parser for one yes/no check.
    let Ok(output) = std::process::Command::new("tasklist")
        .args(["/FI", &format!("IMAGENAME eq {GAME_PROCESS_NAME}.exe"), "/NH"])
        .output()
    else {
        return false; // can't tell -> don't block the user over it
    };
    let text = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
    text.contains(&GAME_PROCESS_NAME.to_ascii_lowercase())
}

#[cfg(not(windows))]
pub fn is_game_running() -> bool {
    false
}
