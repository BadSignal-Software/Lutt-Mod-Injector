# Light Up The Town Mod Injector

Install, update and remove UE4SS mods for the Steam version of **Light Up The Town** on Windows.

[Download a release](https://github.com/BadSignal-Software/Lutt-Mod-Injector/releases/latest) · [Report a problem](https://github.com/BadSignal-Software/Lutt-Mod-Injector/issues) · [Build from source](#build-from-source)

![The original C# injector with the game folder, mod list and install controls](<img width="939" height="765" alt="image" src="https://github.com/user-attachments/assets/7c853024-3237-41f5-9c3b-7c1036dca8ef" />
)

## Install your first mod

1. Close the game. Extract the release into a writable folder and open `LuttInjectorRust.exe` or `LuttInjector.exe` (C#). Run one at a time.
2. Check **game folder**. If detection fails, open the game's local files in Steam and use **browse…** to select the folder ending in `Binaries\Win64` that contains `LightUpTheTown-Win64-Shipping.exe`.
3. Click a mod card to toggle it. **All mods start checked.** Clear any you don't want before continuing.
4. Click **install / update**. Wait for the summary and check the log for errors, including any UE4SS errors.
5. Click **launch game**. The first launch lets UE4SS create its runtime files.

| Included mod | What to know |
| --- | --- |
| Multiplayer Mod (LUTT-Net) | Requires Python 3 and already bundles Mod Manager. You can clear the separate Mod Manager checkbox. |
| Mod Manager | Adds an in-game mod list. |
| Save Manager | Adds save backup and management tools. |

## Update, repair or remove

Close the game before changing files. Back up your saves before trying new mods.

- **Update a mod** by checking it and running **install / update** again.
- **Repair the loader** with **install / repair ue4ss** if the mods are present but fail to load.
- **Remove a mod** by checking only the mods you want to remove and choosing **uninstall**. Keep `Win64\luttinjector.json` in place. Both builds use it to track installed files and preserve files shared with other mods.
- **Get help** by clicking **copy log** and including the relevant lines, build name and version in an issue. Remove personal paths first.

## Add another GitHub mod

Use **add repo…** with `owner/repository` or a GitHub repository URL. This adds a card for the current session. Only install mods from sources you trust. Mods can run code on your computer.

For a permanent entry, copy the [bundled catalogue](lutt-injector-rs/mods.json) beside the executable as `mods.json` and append an object to its `mods` array. The external catalogue replaces the bundled list. The top-level `branch` applies to every repository and defaults to `main` in the bundled file.

```json
{
  "name": "Example Mod",
  "repo": "owner/example-mod",
  "note": "Optional description",
  "folder": "ExampleMod"
}
```

Use `folder` for a bare mod that needs a specific directory name. Repositories can also contain a `ue4ss` or `Mods` tree.

## Christmas lights

Open **settings** beside the BadSignal logo and GitHub button at the bottom right of either app. Choose Classic, Round or Icicle bulbs. Choose **Steady** (default), **Twinkle**, **Flash** or **Rainbow**. Rainbow moves a full spectrum around the border and leaves your selected palette intact for the other effects. Flash alternates two groups of bulbs every 0.8 seconds. Turn off the lights to hide the border.

**Festive**, **Warm white** and **Frost** are fixed presets. Select **Custom** to edit the four swatches. Your custom colours stay saved when you try a preset.

Close Settings to save. On a writable NTFS drive each app stores lighting preferences in the `LuttLights` data stream attached to its executable. When the two executables share a folder, both read the most recent preferences on startup. Older `lights.json` files are read only as a fallback. Rust also reads a legacy `settings.json` if no valid game preferences are attached. Neither build creates a settings file beside the EXE. Replacing the executables or transferring them through a ZIP archive can reset the saved path and lights.

## Choose a build

| | [Rust](lutt-injector-rs/) | [C#](Lutt-Mod-Injector/) |
| --- | --- | --- |
| Executable | `LuttInjectorRust.exe` | `LuttInjector.exe` |
| Interface | egui, skippable video intro | WinForms, video intro |
| Preferences | Remembers the game path in the `LuttSettings` NTFS stream on the EXE | Detects the game on startup |

Keep both executables together. Open **Settings** and choose **switch to Rust** or **switch to C#** to launch the other app and close the current window. Choose **stay** to save your settings and continue in the current app. Switching is disabled during installs.

## Build from source

Run these commands from the repository root on Windows. Keep both source folders together because Rust embeds the original fonts at compile time.

### Rust

Install stable Rust with Cargo and a matching Windows linker.

```powershell
cargo test --locked --manifest-path lutt-injector-rs/Cargo.toml
cargo build --release --locked --manifest-path lutt-injector-rs/Cargo.toml
```

The executable is in `lutt-injector-rs\target\release\`. See the [Rust developer notes](lutt-injector-rs/README.md) for the source layout and testing checklist.

### C#

Install the .NET 8 SDK and run

```powershell
dotnet publish Lutt-Mod-Injector/LuttInjector.csproj -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true -o publish
```

The executable is in `publish\`.
