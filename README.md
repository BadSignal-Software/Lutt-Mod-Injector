# Light Up The Town – Mod Injector

One-click installer for the BadSignal-Software UE4SS mods (Multiplayer, Mod Manager, Save Manager, or any repo with the same layout).

-This install is portable, once the exe is built or you install it from Releases (https://github.com/BadSignal-Software/Lutt-Mod-Injector/releases/tag/V4.0) you can move it where-ever or just delete the exe to uninstall it. Also whenever an update is posted on the mod Repos all you have to do is open the Lutt-Injector and click install/update, which gets the latest updates for mods selected.

![preview](Preview1.png)

## What it does
1. Finds the game (Steam registry + `libraryfolders.vdf`), or you browse to `...\Binaries\Win64`.
2. Downloads each repo from GitHub (`archive/refs/heads/main.zip`).
3. Installs `dwmapi.dll` (the UE4SS loader) if it isn't already there.
4. Unpacks any `.zip` in the repo (e.g. `MultiplayerMod9.zip`, `ModManager.zip`) and auto-detects the layout:
   `ue4ss/` folder, `Mods/` folder, or a bare mod folder (has `Scripts/`, `enabled.txt` or `modmanager.json`).
5. Enables new mods that ship a `modmanager.json` by writing `enabled.txt` (existing mods keep their on/off state).
6. Records every file it wrote in `Win64\luttinjector.json`, so **Uninstall** removes exactly those files.
   Existing `.ini`, `mods.txt` and `mods.json` are never overwritten.

## Look & feel
The window is styled after the game's main menu: lantern-lit background with drifting dust and a flickering candle, chunky pastel buttons with a cream outline, and mod "cards" instead of a plain list.
- Files: `src/theme.rs` (palette, shapes, glows), `src/app.rs` (layout, painted widgets, dialogs, button wiring), `src/locator.rs` + `src/installer.rs` (game finder and installer backend, same behaviour as before), `src/intro.rs` (intro clip).
- Lettering uses the bundled Baloo 2 / Fredoka fonts. To use any other font (e.g. the game's own), drop it next to the exe as `ui-font.ttf` (or `ui-font.otf`); `button-font.ttf` likewise replaces the button face.
- Colours live at the top of `src/theme.rs`.

## Build the exe (from source)
The injector is written in Rust (egui/eframe for the painted UI, `ureq` + `zip` for the GitHub downloads).
- **Local:** install [Rust](https://rustup.rs) (stable, MSVC toolchain), then run `build.bat` → `dist\LuttInjector.exe`
  (single self-contained file: fonts, logo, intro clip and `mods.json` are all embedded; no runtime needs installing).
  Or by hand: `cargo build --release` in the `Lutt-Mod-Injector` folder → `target\release\LuttInjector.exe`.
- **GitHub:** the *Build exe* workflow (`.github/workflows/build.yml`) runs the tests and produces `LuttInjector.exe` as a downloadable artifact on every push.

## Adding mods
Edit `mods.json` (embedded into the exe at build time), or drop a `mods.json` next to the exe to override it. The **Add repo…** button also adds one for the session.

## Notes
- The Multiplayer mod needs Python 3 on PATH (the tool warns if missing).
- Run the game once after installing the loader so UE4SS creates its folders.
- Close the game before installing/uninstalling.
