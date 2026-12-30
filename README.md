# Scorpion EMU

### ☕ [Support on Ko-fi](https://ko-fi.com/wallsy24)
### 💬 Fluxer: `Wallsy24#7987`

An Xbox Series emulator build for NVIDIA cards with little memory, tuned on an
RTX 2060 with 6 GB. It comes as one launcher that finds your game, picks
settings for your PC and starts it. No files of the title are part of it, and
none are shared: you need your own dump of a copy you own.

Since 0.3.0 the engine is our modified build of
[VODKA](https://github.com/skuza-oss/vodka) 0.9.0 by skuza. It is not an
official VODKA release: please report problems here, not there.

## Easiest way to play: Scorpion AIO Launcher

**[Download Scorpion AIO Launcher Setup](https://github.com/Wallsy19/scorpion-emu/releases/latest)**
(Windows 10/11, 64-bit). No PowerShell, no commands, no settings to look up:

1. **Install it** where you like. The emulator is built in.
2. **It finds your game** on your drives, even if the folder or exe was renamed.
3. **Press "Preload, then PLAY" the first time.** It prepares the game's shaders
   once, for smooth play after. From then on, just **PLAY**. Anything missing is
   downloaded from its maker first (Visual C++ runtime, Direct3D 12, NVIDIA
   DLSS, AMD FSR), each engine file checked by its SHA-256.
4. **Something wrong? Dev launch.** It starts the same emulator with a console
   window, numbers on the picture and a fuller log. **Report a problem** then
   fills out a report (your PC, settings and the log, with your user and PC
   names taken out) for you to post. Nothing is sent by itself.
5. **It updates itself.** At each start it looks for a newer release; one click
   downloads it, checks its SHA-256 and installs it.

In the game, **F10** opens the settings and **F9** the performance numbers.

It is a **work in progress**: the settings are a first guess from one PC, and
every report makes them better. Windows SmartScreen or an antivirus may warn
about it (new, not code-signed, and an emulator rewrites program memory): that
is a false positive, and the release page gives the SHA-256 to check. If you are
not sure, don't use it, or build it from the source.

### Coming from 0.2.2 or older

- **Preload once more**: this engine has its own shaders.
- **Your saves are copied** into the new storage folder at the first start; the
  old ones stay where they are.
- **Install your mods again** from the list: they go to another place now.
- The F1 menu and the Scorpion menu (F4) belong to the old engine. F10 takes
  their place for settings; there is no mod menu of ours since 0.3.0.
- 0.2.2 is still on the
  [releases page](https://github.com/Wallsy19/scorpion-emu/releases).

### Storage folder

One folder holds the emulator, prepared shaders, saves, settings, logs and mods.
The launcher makes it in your user folder, or on the drive with the most room if
that one has less than 40 GB free; pick another under **Game and emulator**. One
you already have is found and used as it is.

**Leave it room.** The shaders and textures it keeps can pass 12 GB, and with
less than 16 GB free on that drive (12 GB on a small one) the engine clears its
saved textures at the next start and stops adding to them. They come back as you
play once there is room.

## What you need

- Windows 10 or 11, 64-bit, and a CPU with AVX2 (the title needs it).
- 32 GB of RAM recommended.
- **Your own dump** of the title's Xbox Series build v1.0.2.1 (the folder with
  `game_scarlett_master.exe`).
- A card that draws with mesh shaders:

| Card | What the launcher picks |
| --- | --- |
| RTX 20 and RTX 30 (tested: RTX 2060) | DLSS, with AMD FSR frame generation 2x |
| RTX 40 and RTX 50 (not tested here) | DLSS, with DLSS frame generation 2x |
| GTX 16 (not tested here with this engine) | AMD FSR upscaling, no frame generation, no ray tracing |
| AMD Radeon RX 6000 and later (not tested here) | AMD FSR upscaling; VODKA calls its Radeon support experimental |
| GTX 10 and older | cannot run the game: no mesh shaders |

VODKA itself asks for 8 GB of video memory. Our changes are there to make 6 GB
do. On NVIDIA cards with 8 GB or less the launcher turns them on by itself:

- Shaders that were not used for minutes make room for new ones, once the card
  is short of memory.
- On Windows 10, some 325 MB less is in use if the PC has Resizable BAR and
  Windows' developer mode is on. This is optional: the launcher does not change
  either, and without them nothing is different.

## What to expect

Real frames a second on an RTX 2060 6 GB, Ryzen 5 5600X and 32 GB of RAM.
Frame generation doubles what you see, and the title's own limit is 30:

| View (draws a frame) | Real fps |
| --- | --- |
| Light: country, interiors (1,000-4,000) | ~28 |
| Town (4,000-6,000) | ~22 |
| City (6,000-8,000) | ~20 |
| Busy city (over 8,000) | ~16 |

Averages of two drives of about an hour each on 2026-12-29 and 12-30, with the
memory changes above on (Resizable BAR and developer mode too). Series S
profile, DLSS Balanced to 1920x1080, texture detail two levels down, draw
distance 70%, people and traffic 75% (all in F10). One PC's results from the
emulator's own log, not checked by anyone else.

## Known bugs

As of 2026-12-30, on the RTX 2060:

- **Busy places are slower once the card's memory is full**, which a 6 GB card
  reaches within minutes.
- **It can get slower the longer you play, but not always.** Of the two drives
  above, one lost about a quarter of its speed in busy places within the hour
  and the other lost none. With 0.3.0 a drive of 3 hours 14 minutes lost about a
  quarter after 90 minutes. The cause is not known yet; restarting the game may
  bring the speed back. **Dev launch** now notes once a minute what builds up, so
  a report of a long, slowing drive helps us find it.
- **Long sessions**: the changes of 0.3.1 have run for about an hour at a
  stretch, twice, without a crash; 0.3.0 ran for 3 hours 14 minutes. VODKA 0.9.0
  without our changes lost the card here once after 74 minutes; that has not come
  back, but its cause was never found.
- **Close the game from its own window** (the X, or Alt+F4), not with Task
  Manager: it then finishes writing its saves and shaders.
- **Mods**: few have been tried with this engine. Packages in `.7z` or `.vmod`,
  and mods with no Windows release, cannot be installed from the launcher.

## Testers wanted

**Any and all help is welcome**: other cards (above all NVIDIA cards with
6-12 GB), other CPUs, longer sessions, and reports of what draws wrong where.
Start the game with **Dev launch**, then press **Report a problem**: it fills in
what we need. No screenshots of the title in issues, please: describe what you
see. Questions and ideas are welcome in
[Discussions](https://github.com/Wallsy19/scorpion-emu/discussions).

What we are working towards:

1. **Less card memory for the same picture**, so that busy places run on a 6 GB
   card as fast as they do before its memory is full.
2. **Long sessions** that keep their speed and end only when you end them.

## Mods and scripts

The launcher's **Mods** and **Scripts** sections list the community's work from
[PortWatch](https://portwatch-vi.xyz/mods/), with each one's authors, its page
and its source. **Install** fetches a mod from its own GitHub release, checks
its SHA-256 where GitHub gives one, and puts each file where this engine loads
it; what a mod needs (such as VISE) is offered with it. **Remove** takes it out
again and puts back what it replaced; your settings of a mod stay. Close the
game first. Only install mods you trust.

## Resizable BAR without flashing the BIOS: Scorpion's Rebar

Without Resizable BAR the processor sees only 256 MB of an RTX 2060's memory.
Our small program on a USB stick opens the full window on RTX 20 and GTX 16
cards and flashes nothing; a restart without it puts everything back. It works
for every game, so it has a repository of its own:
**[Scorpion's Rebar](https://github.com/Wallsy19/scorpions-rebar)** (its own,
stricter licence). You do not need it to play here.

> **Optional, and at your own risk.** Changing firmware settings or using an
> unsigned boot loader can leave a PC that does not start.

## The source

| What | Where |
| --- | --- |
| The launcher and its setup, with how to build them | [extras/scorpion-launcher](extras/scorpion-launcher) |
| The engine since 0.3.0, and what we changed in it | branch [`scorpion-next`](https://github.com/Wallsy19/scorpion-emu/tree/scorpion-next) |
| The engine up to 0.2.2, a fork of VIctory-NVIDIA | this branch; [docs/engine-0.2.md](docs/engine-0.2.md) describes it |

## Credits

The engine since 0.3.0 is a modified [VODKA](https://github.com/skuza-oss/vodka)
0.9.0 by skuza (GPL-3.0-or-later), itself a fork of `larp`. All credit for it
goes to VODKA, `larp` and the people named in the changelog of the branch
`scorpion-next`; what we changed is listed at the top of that branch's README.

The engine up to 0.2.2 is built on
[VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA), itself built
on [foxhound](https://github.com/readmet3xt-lab/foxhound) and
[VIctory](https://github.com/Marvisak/VIctory); their READMEs credit their
own contributors. Pieces ported from the larp project, VODKA, VIctory-Turing,
the ReVictory-RDNA3 and SandBar forks, and, for the mod menu, the
scripthook-vi project (its NativeDB data is licensed
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), the
[Z-ROX mod menu](https://git.gtahub.st/recklessfish/Z-ROX--mod-menu) and the
jaxe project; their notices are kept in the source. Mods load by the rules of
LarpCity's and vodka's mod loader, the VIctory host ABI of larp and ReVIctory,
and VIctory-MA's mod exports (written anew here). The launcher's mod list is
[PortWatch](https://portwatch-vi.xyz/mods/)'s, with each mod's authors and
links. DLSS, FSR 3 and XeSS are
loaded at run time from NVIDIA's, AMD's and Intel's own files and are not part
of this repository.

## License

GPL-3.0-or-later, as VODKA, VIctory-NVIDIA and the projects they are built on.
The engine since 0.3.0 is a modified version of VODKA (branch `scorpion-next`),
changed since 2026-12-22. The engine in this branch is a modified version of
VIctory-NVIDIA, changed in November and December 2026 as "What this fork
changes" in [docs/engine-0.2.md](docs/engine-0.2.md) describes.
See [LICENSE](LICENSE); the one file it does not cover is named in
[docs/asset-policy.md](docs/asset-policy.md). The copyright notices of the
original authors are kept in the source. The complete source of each release is
this repository: this branch and `scorpion-next`.
