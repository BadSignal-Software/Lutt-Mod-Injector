# Rust injector

[Player guide and build commands](../README.md) · [Original UI](../Lutt-Mod-Injector/MainForm.cs) · [Original installer](../Lutt-Mod-Injector/Program.cs)

The Windows binary is `LuttInjectorRust.exe`. It runs its own installer. Opening the C# build from Settings starts the sibling executable.

## Where to make changes

| Area | Rust source | Reference |
| --- | --- | --- |
| Menu, selections and worker events | [app.rs](src/app.rs), [events.rs](src/events.rs) | `MainForm.cs` |
| Fonts, candle and buttons | [theme.rs](src/theme.rs) | `CozyUI.cs` |
| Startup | [main.rs](src/main.rs), [intro.rs](src/intro.rs) | `MainForm.StartIntro` |
| Game detection | [locator.rs](src/locator.rs), [process_check.rs](src/process_check.rs) | `Program.cs` |
| Downloads, merging and removal | [installer.rs](src/installer.rs), [manifest.rs](src/manifest.rs) | `Program.cs` |
| Catalogue and settings | [config.rs](src/config.rs), [mods.json](mods.json) | `MainForm.LoadConfig` |
| App updates | [updater.rs](src/updater.rs) | `Updater.cs` |

The fonts come from `../Lutt-Mod-Injector/Assets`. Build from the complete checkout. The resulting executable embeds the fonts and default catalogue.

## Check a change

From this directory, run `cargo test --locked` and `cargo run --locked`. The app checks for updates on startup. The installer unit tests use temporary folders.

- Compare the menu at 940 × 740 and 860 × 660. Check long paths, selected repository names and scrolling with extra cards.
- Click the card background and its checkbox separately. Each click should toggle once. Verify that **copy log** copies all lines.
- Check an invalid folder and an empty selection before testing a real install. Both should stop before downloading.
- For installer changes, use a disposable game copy. Check existing configuration files, shared mod files and the `Installed` entries in `luttinjector.json` before and after uninstalling.

Rust stores the game path in the `LuttSettings` NTFS stream attached to the executable. A legacy `settings.json` is read only when the stream is missing or invalid. The log stays in memory. Use **copy log** before closing the app to keep a copy.
