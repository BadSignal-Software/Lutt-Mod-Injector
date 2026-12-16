# Lutt-Mod-Injector — Rust rewrite + C# "try Rust?" patch

Two things in this folder:

```
lutt-injector-rs/      Full Rust rewrite of LuttInjector.exe (new Cargo project)
csharp-patches/         Two patched files from the existing C# repo
README.md               This file
```

## 1. `lutt-injector-rs/` — the Rust rewrite

A complete, from-scratch Rust rewrite of the injector: same game-finding, download,
merge, enable, and uninstall logic as `Program.cs`, plus a `Settings` panel to pick
**Rust or C#** as the active engine. See `lutt-injector-rs/README.md` for build
instructions, the full file-by-file breakdown, and the two spots where it's
deliberately simplified vs. the C# build (inline intro video, tilted buttons — both
noted with exactly where to extend them if you want pixel parity later).

It's been tested as far as this sandbox allows: `config.rs`, `locator.rs`,
`manifest.rs`, and all of `installer.rs`'s non-network logic (the tricky part — repo
layout detection, tree-merging, enabling, uninstalling) have unit + integration tests,
and all **21 pass**. The GUI (`eframe`/`egui`) and networking (`reqwest`) code couldn't
be compiled in this sandbox (it only has an old Rust 1.75 toolchain; those crates need
a current one) — run `cargo build --release` on your own machine to compile for real.
If anything doesn't compile cleanly, it'll be something small (an egui API name that
drifted a point release); ping me with the error and I'll fix it fast.

To build: install a current Rust toolchain, then from inside `lutt-injector-rs/`:

```
cargo test            # run the 21 unit/integration tests
cargo build --release # -> target/release/LuttInjectorRust.exe
```

## 2. `csharp-patches/` — the "try the new Rust version?" prompt

Two full files, ready to drop over their namesakes in `Lutt-Mod-Injector/`:

- **`MainForm.cs`** — added `OfferSwitchToRust()`, called every launch right after the
  intro clip finishes. If `LuttInjectorRust.exe` is sitting next to the C# exe, it shows
  a dismissible prompt ("switch to rust" / "not now, stay on C#"). Saying no does
  nothing permanent — it asks again next launch, by design, since nobody's forced to
  switch. If the Rust exe isn't there, it says nothing.
- **`Updater.cs`** — small but important fix: now that a release ships *two* `.exe`
  assets, the old "grab the first `.exe` in the release" logic could have picked the
  Rust build and had the C# app try to overwrite itself with it. It now explicitly
  skips any asset with "rust" in the name.

Nothing else in the C# app changed — `Program.cs`, `CozyUI.cs`, `mods.json`, etc. are
untouched, so the C# build keeps working exactly as before.

## Release layout going forward

Ship both executables in one GitHub release:

- `LuttInjector.exe` — the existing C# build (unchanged name, patched as above)
- `LuttInjectorRust.exe` — this new Rust build

Both read/write the same `mods.json` and `Win64\luttinjector.json`, so a user can
switch engines via Settings at any time without losing track of what's installed.
