# Scorpion AIO Launcher

The one-click launcher released as `Scorpion AIO Launcher Setup.exe` on this
repository's releases page. It checks the PC (graphics card, video memory, CPU,
RAM, display), picks settings for it, finds the game on the PC's drives,
downloads what the emulator needs, installs mods, and starts the emulator it
carries. It updates itself from this repository's latest release after checking
the setup's SHA-256.

It carries the engine of branch `scorpion-next`: this project's modified build of
VODKA (GPL-3.0-or-later), not an official VODKA release. **PLAY** starts it with
no window of its own but the game's. **Dev launch** starts the same program with
its console window, the numbers on the picture and a fuller log (once a minute also
what builds up while the game runs), and can fill out a report (user and PC names
taken out). Both use the same shaders, saves, mods
and settings, so neither needs a preload of its own.

## Storage folder

Everything the emulator keeps lies in one folder:

| Folder | What |
| --- | --- |
| `play` | the program, DLSS, FSR and Direct3D 12 beside it, and the mods |
| `cache` | prepared shaders and textures (12 GB or more in time) |
| `data` | saves and the settings of the game's F10 menu |
| `logs` | each start's log (the last dozen) |
| `scorpion-start.txt` | optional: the engine's switches, one `LARP_NAME=value` a line, for every start |

One made earlier at the top of a drive is found and used as it is; any other can
be picked under Game and emulator. A first start makes it in `%LOCALAPPDATA%`, or
on the drive with the most room if that one has less than 40 GB free. Saves of
the older Scorpion (up to 0.2) are copied into a folder that has none.

Keep a tenth of its drive free (12 GB at least, 16 GB is always enough). With
less, the engine clears the textures it saved in `cache\dstorage` at the next
start and stops adding to them; prepared shaders stay. A line
`LARP_KEEP_MIN_FREE_MB=8192` in `scorpion-start.txt` makes that limit 8 GB.

The settings file belongs to the game's own menu (F10): the launcher shows six of
its settings and writes only the ones changed in the launcher.
It carries no files of the title and sends nothing by itself: a report opens a
GitHub issue page for the user to post.

## Build

The launcher is a workspace of its own, with its own lockfile. It embeds the
engine, so build that first, in a checkout of branch `scorpion-next` (the releases
are built this way; it needs the Windows SDK's `dxc.exe`):

```
$env:RUSTFLAGS = '-C target-cpu=x86-64-v3'
cargo build --locked --release -p larp
```

Then pack it for the launcher, and build the launcher and its setup (the setup
embeds the launcher, so the launcher comes first):

```
cd extras\scorpion-launcher
powershell -File pack-engine.ps1 -Engine <the engine's checkout>
cargo build --locked --release -p scorpion-launcher
cargo build --locked --release -p scorpion-setup
```

`pack-engine.ps1` takes the program, SDL3, the shader replacements and the
licences. Direct3D 12, DLSS, Streamline and FSR are not carried: the launcher
fetches them from Microsoft, NVIDIA and AMD, each checked by its SHA-256.
`target\release\scorpion-setup.exe` is the setup; the releases carry it as
`Scorpion AIO Launcher Setup.exe`. `.cargo/config.toml` builds both for any
64-bit CPU with the C runtime linked in.

| File | What it does |
| --- | --- |
| `src/main.rs` | The window: PC check, recommended settings, game finder, requirements, PLAY, Preload and Dev launch, What's new |
| `src/engine.rs` | The carried engine, the storage folder, each start's switches, the settings file and the checked downloads |
| `src/logo.rs`, `scorpion.ico` | The Scorpion logo, on the windows and the programs |
| `src/specs.rs` | Reads the graphics card, video memory, CPU, RAM, Windows version and display |
| `src/preload.rs` | The preload screen: how far the shader preload is |
| `src/mods.rs` | The Mods and Scripts sections: PortWatch's list, with each mod's authors, page and source |
| `src/install.rs` | Installs a mod or script from its own GitHub release, after checking the file's SHA-256 |
| `src/update.rs` | Looks up the latest release, downloads its setup and checks its SHA-256 |
| `src/report.rs` | Makes a crash report with user and PC names taken out and opens an issue page |
| `src/uninstall.rs` | Removes the launcher, its shortcuts and its Windows Apps entry |
| `setup/src/main.rs` | The setup: install folder, shortcuts, Windows Apps entry |
| `build.rs`, `setup/build.rs`, `resources.rs` | Give both programs their icon and version details |

## License

GPL-3.0-or-later, as the rest of this repository.
