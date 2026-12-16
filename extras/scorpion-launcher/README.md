# Scorpion AIO Launcher

The one-click launcher released as `Scorpion AIO Launcher Setup.exe` on this
repository's releases page. It checks the PC (graphics card, video memory, CPU,
RAM, display), picks settings for it, finds the game on the PC's drives,
downloads what the emulator needs, and starts the emulator it carries. It also
turns the F4 menu on or off, and updates itself from this repository's latest
release after checking the setup's SHA-256.

It carries the emulator twice. **PLAY** starts the release build: errors alone are
logged, nothing of the debugging is on the picture, and no report is offered.
**Dev launch** starts the debug build (`--features diagnostics`) with its console
window, the whole log, the numbers on the picture and the card's time by
pipeline, and can fill out a report (user and PC names taken out). Both use the
same shader cache, mods and settings; the graphics driver still prepares the
shaders once more for the second program, so Dev launch's first start takes a few
minutes to load them.

It carries no files of the title and sends nothing by itself: a report opens a
GitHub issue page for the user to post.

## Build

The launcher is a workspace of its own, with its own lockfile, so it never
touches the emulator's build or shader cache. It embeds the emulator and the
menu DLL, so build those first, from the repository's root:

```
cargo build --locked --release -p victory
cargo build --locked --profile diag -p victory --features diagnostics
cd extras\scorpion-menu
cargo build --release
```

Then put them where the launcher picks them up, and build the launcher and
its setup (the setup embeds the launcher, so the launcher comes first):

```
cd extras\scorpion-launcher
mkdir emulator
copy ..\..\target\release\victory.exe emulator\
copy ..\..\target\diag\victory.exe emulator\victory-dev.exe
copy ..\scorpion-menu\target\release\scorpion_menu.dll emulator\scorpion-menu.dll
cargo build --locked --release -p scorpion-launcher
cargo build --locked --release -p scorpion-setup
```

`target\release\scorpion-setup.exe` is the setup; the releases carry it as
`Scorpion AIO Launcher Setup.exe`. `.cargo/config.toml` builds both for any
64-bit CPU with the C runtime linked in.

| File | What it does |
| --- | --- |
| `src/main.rs` | The window: PC check, recommended settings, game finder, requirements, PLAY, Preload and Dev launch, mod menu switch, What's new |
| `src/specs.rs` | Reads the graphics card, video memory, CPU, RAM, Windows version and display |
| `src/preload.rs` | The preload screen: how far the shader preload is |
| `src/mods.rs` | The Mods and Scripts sections: PortWatch's list, with each mod's authors, page and source |
| `src/install.rs` | Installs a mod or script from its own GitHub release, after checking the file's SHA-256 |
| `src/update.rs` | Looks up the latest release, downloads its setup and checks its SHA-256 |
| `src/report.rs` | Makes a crash report with user and PC names taken out and opens an issue page |
| `src/uninstall.rs` | Removes the launcher, its shortcuts and its Windows Apps entry |
| `setup/src/main.rs` | The setup: install folder, shortcuts, Windows Apps entry |

## License

GPL-3.0-or-later, as the rest of this repository.
