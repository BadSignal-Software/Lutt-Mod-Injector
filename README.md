# Light Up The Town – Mod Injector (Rust)

A from-scratch Rust rewrite of `LuttInjector.exe`. Does the same job, reads/writes the
*same* `mods.json`, `settings.json`, and `Win64\luttinjector.json` files, and is meant to
ship **side by side** with the original C# build, not replace it outright — the two are
fully interchangeable on the same game install (see "Two engines, one install" below).

## Versions

Lutt-Mod-Injector = C# Version

lutt-injector-rs = Rust Version

## What it does

Identical behaviour to the C# build (`Program.cs`), ported module-for-module:

1. Finds the game (Steam registry + every `libraryfolders.vdf`), or you browse to
   `...\Binaries\Win64`.
2. Downloads each repo from GitHub (`archive/refs/heads/main.zip`).
3. Installs `dwmapi.dll` (the UE4SS loader) if it isn't already there, and can
   install/repair the UE4SS runtime itself from the `UE4SS-RE/RE-UE4SS` releases.
4. Unpacks any `.zip` in the repo and auto-detects the layout: a `ue4ss/` folder, a
   `Mods/` folder, or a bare mod folder (has `Scripts/`, `dlls/`, `enabled.txt` or
   `modmanager.json`).
5. Enables new mods that ship a `modmanager.json` by writing `enabled.txt` (existing
   mods keep their on/off state); never overwrites an existing `.ini`, `mods.txt` or
   `mods.json`.
6. Records every file it wrote in `Win64\luttinjector.json`, so **Uninstall** removes
   exactly those files — and never a file another installed mod still owns.

## Project layout

```
src/
  main.rs            entry point, window setup
  app.rs              the eframe::App: layout, buttons, dialogs
  theme.rs            Cozy colour palette + button/card painting helpers
  intro.rs            logo splash shown before the menu (see note below)
  config.rs           mods.json + settings.json (engine choice)
  locator.rs          Steam registry / libraryfolders.vdf discovery
  manifest.rs         luttinjector.json (shared with the C# build)
  installer.rs         UE4SS install/repair, repo download+merge, uninstall
  updater.rs          self-update against GitHub Releases
  process_check.rs    "is the game running" guard
  csharp_bridge.rs    launches the bundled C# exe when that engine is selected
  events.rs           the AppEvent enum worker threads use to talk to the GUI
assets/
  badsignal-logo.png  splash image + window icon
mods.json             bundled mod catalogue (same shape as the C# version's)
```

Every module with non-trivial logic (`config`, `locator`, `manifest`, `installer`) has
unit tests, including integration tests in `installer.rs` that exercise the real
merge/uninstall logic against fake repo layouts on disk (`cargo test`).

## Building

```
cargo build --release
```

Produces `target/release/LuttInjectorRust.exe`. Requires a reasonably current stable
Rust (edition 2021; some transitive dependencies need Rust ≥ 1.80 or so — anything from
the last year or two is fine). On Linux/macOS it'll build and run too, minus the Steam
registry lookup (you'd browse to the folder manually) — the game itself is Windows-only.

## Two engines, one install

Ship both executables in the same release zip:

- `LuttInjectorRust.exe` — this build
- `LuttInjector.exe` — the original C# build, unchanged apart from two small patches
  (see below)

**Settings → Installer engine** lets the user pick either one at any time. Picking "C#"
shows a "launch C# version" button that just starts `LuttInjector.exe` next to this exe;
nothing is deleted or disabled. Both builds read and write the same
`Win64\luttinjector.json` manifest and the same `mods.json`, so switching back and forth
never loses track of what's installed or duplicates an install.

Each engine's self-updater (`updater.rs` here, `Updater.cs` in the C# build) only ever
offers to replace *itself*: it specifically looks for an asset name containing "rust" (or
specifically avoiding it, on the C# side) among the release's `.exe` assets, so publishing
both builds in one GitHub release never causes one engine to overwrite itself with the
other.

### C# build changes

Two small patches, both in the copy of the source included alongside this README
(`Lutt-Mod-Injector_MainForm.cs`, `Lutt-Mod-Injector_Updater.cs` — diff them against the
upstream repo and apply):

1. **`MainForm.cs`** — after the intro clip ends (every launch, not just once ever), and
   only if `LuttInjectorRust.exe` is actually sitting next to the C# exe, it shows a
   dismissible prompt: *"There's a new Rust version... You don't have to switch. Want to
   give the Rust version a try?"* Choosing "not now, stay on C#" does nothing persistent —
   it's asked again next launch, on purpose, since the whole point is that nobody is
   forced to move.
2. **`Updater.cs`** — now that a release carries two `.exe` assets, the "pick the first
   `.exe` asset" logic was updated to specifically skip any asset with "rust" in the name,
   so the C# self-updater can never accidentally download the Rust build over itself.

## Known simplifications vs. the C# build

- **Intro**: the C# build plays the embedded `intro.mp4` inline via WPF's `MediaElement`.
  Real inline video playback in an `egui`/`eframe` window needs a proper video pipeline
  (e.g. the `egui_video` crate, which wraps GStreamer) and a GStreamer runtime on the
  user's machine — a much heavier dependency than anything else here. This build shows a
  themed logo splash with the same "click or press any key to skip" behaviour instead.
  `intro.rs` has notes on exactly where to plug real video playback back in if you want it.
- **Button "tilt"**: the C# build hand-paints each button slightly rotated. `egui` doesn't
  make rotated widget text cheap, so buttons here are flat rounded rectangles in the same
  colours instead. The animated candle-flame dot on the title is likewise not reproduced.
- Everything that actually matters for modding — detection, download, merge, enable,
  uninstall, manifest tracking, UE4SS install/repair — is a full behavioural port, not a
  simplification.

## Adding mods

Edit `mods.json` (bundled into the binary at build time via `include_str!`), or drop a
`mods.json` next to the exe to override it — same convention as the C# build. The
**add repo…** button also adds one for the session.

## Notes

- The Multiplayer mod needs Python 3 on `PATH` (the tool warns if missing).
- Run the game once after installing the loader so UE4SS creates its folders.
- Close the game before installing/uninstalling — both builds check for the running game
  process and refuse if it's open.
