# Scorpion EMU

An Xbox Series emulator build for NVIDIA cards, tuned and fixed for an RTX 2060.
It is [VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA) with
fixes and settings on top, started in late November 2026 and last merged with
that project on 2026-12-01. No files of the title are part of it, and none are
shared: you need your own dump of a copy you own.

## Easiest way to play: Scorpion AIO Launcher

**[Download Scorpion AIO Launcher Setup](https://github.com/Wallsy19/scorpion-emu/releases/latest)**
(Windows 10/11, 64-bit). No PowerShell, no commands, no settings to look up:

1. **Install it** where you like. The emulator is built in.
2. **It finds your game** on your drives, even if the folder or exe was renamed.
3. **Press PLAY.** It checks your PC (graphics card, video memory, CPU, RAM,
   display), picks the best settings known for it, and downloads anything
   missing first (Visual C++ runtime, Direct3D 12 on Windows 10, NVIDIA DLSS,
   AMD FSR 3). New to this build? Press **Preload, then PLAY** once for smooth
   play after.
4. **Something wrong? One click.** If the game crashes, the report fills itself
   out (your PC, settings and the error log, with your user and PC names taken
   out): press Send and post it.

5. **Updates itself.** At each start it checks for a newer release; one click
   downloads it, checks its SHA-256 and installs it over the old one.
   (0.1.0 has no updater: install 0.1.1 by hand once.)

Also: mod menu on or off (F4 in game), dark mode, uninstall from Windows
Settings > Apps.

It is a **work in progress**: the settings are a first guess from one PC, and
every report makes them better. Windows SmartScreen or an antivirus may warn
about it (new, not code-signed, and an emulator rewrites program memory): that
is a false positive, and the release page gives the SHA-256 to check. If you are
not sure, don't use it. The launcher is open source too: its code is in
[extras/scorpion-launcher](extras/scorpion-launcher), with how to build it, and
the emulator inside is this repository.

## Where it stands (2026-12-07)

Boots, menus, the open world and missions are playable (on foot, driving,
gunfights). The latest long test drove 114 minutes in the world, most of it
in the city, and ended with the window closed normally. The NVIDIA driver
logged one error in it, which it recovered from with no gap in the frame
times.

Real frames a second in that test, by how busy the view was. RTX 2060 below,
Series S profile, 1920x1080 output, DLSS Performance, FSR 3 frame generation
2x (shown fps about double), with the settings under test listed further
down:

| View (draws a frame) | Real fps | Frame time |
| --- | --- | --- |
| Light: country, interiors (under 3,000) | ~16 | ~65 ms |
| Mixed (3,000-4,500) | ~12.6 | ~79 ms |
| Town (4,500-6,000) | ~11 | ~90 ms |
| City (6,000-8,000) | ~9.6 | ~106 ms |
| Dense city (over 8,000) | ~8.4 | ~120 ms |

Over the whole drive: 11.0 real fps on average. The figures come from the
emulator's own fps lines in the play log, grouped by the draw count each
line reports. They are one PC's results, not checked by anyone else.

### Known bugs

- Long sessions: the card's memory use grows past its budget (about 6.4 GB
  in use against 5.1 GB after half an hour, 6.9-7.0 GB after an hour), and
  the card takes 10-20% longer per frame while it is over.
- RAM: about 24 GB committed after half an hour and 27-28 GB after 90
  minutes on a 32 GB PC. The growth slows down, but the emulator's own small
  allocations still add about half a gigabyte an hour.
- A texture copy the card would refuse is left out instead of ending the
  game; the play log says "a texture copy D3D12 would refuse is left out".
  None were left out in the 114-minute test. If a texture looks wrong after
  a long session, look for that line.
- The NVIDIA driver can log errors it recovers from (event 153 of
  `nvlddmkm`) in long sessions. With objects freed after 16 submissions, the
  default on PCs with 32 GB of RAM until 2026-12-06, one test lost the card
  for good after 37 minutes and froze the PC. Freed objects now wait 64
  submissions on every PC; the 91-minute test above ran this way.
- The bed indoors is speckled and shiny in daylight (it shows once its full
  textures load).
- Body parts (legs, chest, arms, head, each on its own) can flash white for a
  moment now and then, and a few small objects (the terrarium glass) can show
  white squares, while the card is over its memory budget.
- Character arms can flicker black; a single house can draw black.
- With `VICTORY_SHADER_OPT=447` (wide pass off) bodies flicker black and white.
- Skip Cutscene in the Scorpion menu: fixed in code, not yet tried in game.
- "Device hung" (0x887A0006) a minute or so into the world: try
  `VICTORY_DYNAMIC_SLOTS=262144` and report (it gives the title its
  descriptor slots back, at the risk of dropped draws where a new area
  streams in fast).
- Ending the game from outside (Task Manager, a script that kills it) loses
  the pipelines it compiled that session: close it with the X or Alt+F4.

### Where a frame goes

- **The card is the limit.** Driving in the city (105-120 ms a frame) the
  card is about 95% busy, and 90-100 ms of that is the title's own GPU work;
  the emulator's own lists on the card take about 5 ms. The emulator's CPU
  work (copying title memory to the card, copying results back, translating
  command lists) runs alongside it, so cutting it barely moves the frame
  rate.
- **The card's memory is over budget** (above): frames within the budget
  took 10-20% less card time at the same draw count.
- **Skipped draws**: ray tracing is left out on purpose (no structure builder
  yet). Outdoors that is up to ~3,400 structure-builder stages and ~1,200
  ray-tracing passes a frame, fewer indoors; they draw nothing on screen and
  cost no card time. Everything else skipped is ~5 a frame (the water's tiled
  light, and what `VICTORY_LEAVE_OUT` names).

### What we are working towards

1. **No lost card in long sessions**: more long drives with freed objects
   waiting 64 submissions, counting the driver's errors in each.
2. **Card memory under budget without a worse picture**: textures and copies
   unused for a while let go, render targets kept (the settings under test
   below).
3. **Less card time per frame**: finding which of the title's GPU work is
   slow on this card, pipeline by pipeline.

### Settings under test

The test above ran the play defaults with these added (in
`PLAY_SCORPION.cmd`, each as `--set NAME=VALUE`). The memory and shader
settings among them are off by default:

```
VICTORY_DISPLAY_MODE=1920x1080 VICTORY_DLSS_MODE=performance
VICTORY_FRAMEGEN=0 VICTORY_FSR_FRAMEGEN=1 VICTORY_FRAMEGEN_X=2
VICTORY_CARD_WINDOWS_MB=1024 VICTORY_SPARE_FLOOR=0
VICTORY_INPLACE=1 VICTORY_INPLACE_VIEW=1
VICTORY_RESIDENCY_PRIORITY=1 VICTORY_SPARE_SCALE=1 VICTORY_RAM_TRIM_SHADOWS=1
VICTORY_SWEEP_BOUNDED=1 VICTORY_SLOT_EVICT=1 VICTORY_SAMPLED_EVICT=1
VICTORY_POOL_BEST_FIT=1 VICTORY_HEAP_EVENTS=1 VICTORY_SWEEP_HOST_WRITTEN=1
VICTORY_COMPACT_SPARSE=1 VICTORY_UNIFORM_LOADS=1 VICTORY_LEGACY_MUL=data
```

| Setting | What it does |
| --- | --- |
| `VICTORY_SWEEP_HOST_WRITTEN=1` | Copies the card wrote that the title streamed out are let go after 120 s unused. Without it one test's card memory grew to 8.4 GB and a command list failed after 2 hours |
| `VICTORY_SWEEP_BOUNDED=1` | Slot eviction and the texture sweep look at most 8,192 textures a pass, so each pass stays short |
| `VICTORY_SLOT_EVICT=1`, `VICTORY_SAMPLED_EVICT=1` | Textures no slot shows any more are let go. Off by default: on older builds they turned grass white and made foliage flicker |
| `VICTORY_RESIDENCY_PRIORITY=1` | Title render targets idle for 60 s get a low residency priority, so the driver moves them out first |
| `VICTORY_POOL_BEST_FIT=1` | A texture goes in the smallest free range of its block that holds it |
| `VICTORY_COMPACT_SPARSE=1` | While the card is over budget, idle textures of blocks under half full are let go, so whole blocks empty |
| `VICTORY_INPLACE=1` | Windows of title memory outside buffers are read by the card where they lie instead of copied (11.6 fps against 11.0 at the spawn) |
| `VICTORY_UNIFORM_LOADS=1`, `VICTORY_LEGACY_MUL=data` | Two shader translation changes: a buffer load all lanes make from one address needs no exchange between the two halves of a 64-lane wave, and a cheaper form of the console's legacy multiply (only where the title's data cannot hold an infinity against a zero). Changing either needs a new shader preload |

## Testers wanted

**We need testers. Any and all help is welcome**: other cards (above all
other NVIDIA cards with 6-12 GB), other CPUs, longer sessions, and reports of
what draws wrong where. Open an issue with your card, CPU, RAM, the scene, the
fps line from the top-left corner and the F1 "WHAT LIMITS FPS" box, and the
log from `logs\` if something broke.

With the Scorpion AIO Launcher, the Report button fills all of this in for you.

## Scorpion menu (F4)

The Scorpion AIO Launcher has it built in, with an on/off switch.

An optional mod menu in `extras/scorpion-menu`, a DLL of its own. victory
runs exactly as before without it; with `scorpion-menu.dll` beside
`victory.exe` it loads at start and takes F4 (`VICTORY_MENU_PLUGIN=0`
turns it off). Build it on its own (it has its own lockfile, so it never
touches the shader cache):

    cd extras\scorpion-menu
    cargo build --release
    copy target\release\scorpion_menu.dll ..\..\target\release\scorpion-menu.dll

It calls the title's own functions on its script thread (single player
only). State of each row:

| Row | State |
|---|---|
| Player: God Mode | working in game |
| Player: Never Wanted | working in game (police ignore you, no stars) |
| Player: Wanted Level (Left/Right pick 1 to 5 stars) | 5 stars working in game; fewer not yet tried |
| Weapons: Infinite Ammo | working in game (no reload, ammo never runs out) |
| Time of day | working in game |
| Freeze time | working in game |
| Weather | working in game |
| Heal | working in game |
| Vehicle spawn | experimental: set `VICTORY_SCRIPT_VEHICLE=1`; supply `vehicles.tsv`; the vehicle stays inert until touched |
| Vehicles page by class (Super, Sports, Muscle, SUVs, Boats ...) | new: from an optional `class` column in `vehicles.tsv` (VC_SUPER, Sports ...); a file without it lists every vehicle under Other |
| Player: Add $10,000 to $10,000,000 | working in game, up to $20,000 in the wallet (the game refuses more) |
| Player: Bulletproof, Fireproof, Explosion-proof, No Fall Damage | working in game |
| Player: Infinite Stamina, No Ragdoll | working in game |
| Weapons: Give All Weapons | working in game (65 weapons given in the test, with ammo) |
| Weapons: Unlimited Carry | working in game |
| World: No Traffic | may not work as named; Density is the frame-by-frame way |
| World: Density 100/50/25/0 % | new, not yet tried in game |
| Player: Fast Run; World: Slow Motion, Clear Area, Skip Cutscene | new, not yet tried in game |
| Current Vehicle: Repair & Clean, Flip Upright, Boost, Invincible, More Power | found no vehicle in run 71; they now use the game's own current-vehicle pointer, not yet tried in game |
| Current Vehicle: Warp Into Last Vehicle | new, not yet tried in game |
| Player: Clothing (Load Clothing List, then outfits and items by category; Take Off) | new, not yet tried in game: the list is written to `clothing.tsv` in the home folder |
| Daylight for Tests (first row of the main page and of World: noon, sunny, clock stopped); World: Hour stepper | new, from the clock and weather natives above |
| Player: Clean Up, Invisible, Everyone Ignores You; Current Vehicle: Stay On Bike; World: Wind: Calm, More Weather (9 weather types the scripts use, names unknown) | new, not yet tried in game |
| Teleport to Waypoint (main page; takes the vehicle you're in, waits up to 8 s for the ground to load, else brings you back) | not yet confirmed in game |
| World: People, Scenario People, Traffic, Random Cars, Parked Cars (each its own slider; Density still sets all five); Clock +15 Minutes / +1 Hour; Wind: Strong; No Random Cops, No Trains, No Boats | new, not yet tried in game |
| Player: Cannot Be Damaged, All Damage Proofs, Only You Can Hurt You, Freeze Position, No Gravity, No Collision, Unlimited Breath and Swim Time, Put Out Fire, No Sweat, Perfect Accuracy, Jump, Suicide; Full Heal, Keep Health Full, Launch Upwards | new, not yet tried in game |
| Current Vehicle: Wash, Put Out Fire, Stop Dead, Engine On/Off, Lights, Full Beam, Interior Light, Hazards, Lock/Unlock and Open/Close/Break Off Doors, Fix Tyres, Handbrake, Burnout, Alarm, Invisible, Mark as Owned, Next Radio Station, Explode, Launch Upwards | new, not yet tried in game |
| World: Weather Random / Clear All, Heavy Rain, Everyone Flees, Game Speed 25/50/75 %/Normal, Stop Camera Shake, Clear Screen Effects, Colour Filter, Put Out Fires Nearby, Explosion Ahead | new, not yet tried in game |
| Teleport: Step Forward/Up/Down (5 m), Save Position 1-3 / Go To Position 1-3 (for the session), Remove Waypoint | new, not yet tried in game |
| Weapons: Weapon Spawner, Explosive Ammo; Noclip | coming |

The menu reads `vehicles.tsv`, `vehicles.json` and `cheat-unlocks.txt` from
the home folder if they are there. None of them is shipped: bring your own.
For how the script calls work and their current limits, see
[docs/script-calls.md](docs/script-calls.md). The experimental vehicle route
follows the description in the [scripthook-vi project](https://github.com/modpapi/scripthook-vi).
The new Player, Current Vehicle, World and Teleport rows above are ported
from that project's trainer (GPL-3.0), with the arguments the trainer
passes. Native facts use its NativeDB data, licensed
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The cash, weapon,
vehicle and world rows (`crates/victory-hle/src/trainer.rs`) are ported from
the [Z-ROX mod menu](https://git.gtahub.st/recklessfish/Z-ROX--mod-menu)
(GPL-3.0-or-later, like this repository). Each address is checked before
use against a hash of the bytes Z-ROX expects there, and on another build
of the title every one of those rows turns off. The clothing changer
(`crates/victory-hle/src/clothing.rs`) and the current-vehicle pointer the
vehicle rows use are ported from the jaxe project's trainer (GPL-3.0),
checked the same way against the bytes it expects.

## What your card runs

| Card | Upscaling | Frame generation |
| --- | --- | --- |
| RTX 20 and RTX 30 (tested: RTX 2060) | DLSS | AMD FSR 3, 2x at most |
| RTX 40 and RTX 50 | DLSS | DLSS frame generation (more than 2x on RTX 50) |
| Other cards | the title's own | AMD FSR 3, 2x, Series S profile only (not tested here) |

Frame generation feels best when the title renders at least ~8 frames a
second. A frame-generation app that captures the desktop was tried and is not
recommended on a 6 GB card: it takes GPU time from the title.

## How to run it

**What you need**

- Windows 10 or 11, an NVIDIA RTX card (6 GB or more), a CPU with AVX2 (the
  title needs it), 32 GB of RAM recommended.
- **Your own dump** of the title's Xbox Series build v1.0.2.1 (the folder
  with `game_scarlett_master.exe`).
- About 10 GB free for the shader cache and the emulator's files.

**1. Get `victory.exe`**

Build it from this repository (Rust 1.98.1, which `rust-toolchain.toml` picks
for you):

```
cargo build --locked --release -p victory
```

It ends up in `target\release\victory.exe`.

**2. On Windows 10: the newer Direct3D 12 runtime**

```
victory.exe get-d3d12
```

This puts Microsoft's D3D12 Agility SDK (`D3D12Core.dll`) into a `D3D12`
folder beside `victory.exe`. Without it the title's shaders cannot run on
Windows 10. Windows 11 does not need it.

**3. Put the files beside the title**

Copy `victory.exe`, its `D3D12` folder (Windows 10) and
[`PLAY_SCORPION.cmd`](PLAY_SCORPION.cmd) into the title's folder, next to
`game_scarlett_master.exe`.

**4. Start it**

Double-click `PLAY_SCORPION.cmd`. It starts the title with this fork's
settings:

| Setting | Value | Why |
| --- | --- | --- |
| Console profile | Series S | Fits a 6 GB card and runs faster than Series X |
| `VICTORY_CARD_BUFFERS_MIN_KB` | `64` | Small buffers compared on the card: ~25 ms a frame faster |
| `VICTORY_DISPLAY_MODE` | `2560x1440` | Your display's size: change it in the file to match yours (e.g. `1920x1080`) |
| `VICTORY_CARD_AWAKE` | `0` | Same speed, less heat |
| `VICTORY_ALLOCATOR_TRIM`, `VICTORY_BUDGET_PACK` | `1` | Keeps free RAM from shrinking over long sessions |

- **The first start** asks once whether to download NVIDIA's DLSS files and
  AMD's FSR 3 files from their own GitHub pages, and restarts itself once,
  ten seconds after the world first appears (a new build's warm-up). Let it.
- **In the F1 menu** set: DLSS Performance, FRAME GENERATION 2X, FRAME GEN
  TYPE FSR 3 (or AUTO), FULLSCREEN (NO BORDER) on, RAY TRACING off. F1 saves
  at once and keeps them for every start.
- **Settings, saves, caches and logs** are under `%LOCALAPPDATA%\victory`. To
  keep them elsewhere, set `VICTORY_HOME` once: `setx VICTORY_HOME D:\victory`.

**5. Build the shaders ahead of time (recommended)**

In the launcher, press **Preload, then PLAY** once for each new build.
Without the launcher: F1, PRELOAD SHADERS (it restarts the game), or with
the title closed:

```
PLAY_SCORPION.cmd preload
```

It translates every shader in the title's folder (about 25,800, about
30 minutes on an RTX 2060), makes the pipelines earlier runs used (every
known pipeline on the first run), then starts the title. It is needed again
only when the shader translator changes: a build that leaves the translator
alone (fixes to input, audio or the menus) starts straight away.

Use the launcher or `PLAY_SCORPION.cmd`, not a bare `victory.exe preload`:
the shader cache is keyed by the settings a start uses, so a bare preload
builds a cache the title, started with this fork's settings, does not read.

`VICTORY_PRELOAD_QUICK=1` skips the full translation and makes only the
shaders of the pipelines earlier runs used.

## On a faster PC: what to try, and how to report

The settings above are tuned for a 6 GB RTX 2060. With more card memory or a
faster GPU, these are worth testing. Change one at a time and compare in the
same place.

| Try | What it gives | What it costs |
| --- | --- | --- |
| `VICTORY_THIN=0` (add `--set VICTORY_THIN=0` in `PLAY_SCORPION.cmd`) | **Strand hair renders, and no character heads go missing** (F1 warns of this as THIN LISTS (HEADS MAY BE MISSING)) | ~18% fewer fps in a public test on an RTX 4080 SUPER (28 -> 23 rendered). Left off here: the 2060 has no frames to spare |
| DLSS Quality instead of Performance (F1) | A sharper picture | More GPU time |
| DLSS frame generation (RTX 40 and 50; F1, FRAME GEN TYPE) | Smoother than FSR 3, more than 2x on RTX 50 | Not available on RTX 20 and 30 |
| Intel's XeSS frame generation in place of FSR 3 (`VICTORY_XESS_FG=2` with `VICTORY_FSR_FRAMEGEN=1`; `VICTORY_XESS_DIR` names the folder with Intel's `libxess_fg.dll` and `libxell.dll`) | Another 2x frame generator to compare with FSR 3 (3x and 4x on Intel Arc only); FSR 3 runs if Intel's files do not load | Untested here yet. Intel's latency reduction must be on with it, and its wait before each present may cost some fps |
| Series X profile (F1, CONSOLE) | Higher internal resolution | Needs more card memory; slower than Series S on 6 GB |
| Ray tracing (F1, RAY TRACING) | Ray-traced light | Marked slow and unfinished in the menu |

**Reporting results**: open an issue in this repository with:

- GPU (and its memory), CPU, RAM, Windows 10 or 11, and the build (the commit).
- The settings you changed.
- Frame rate in the same places as the table above (the fps line at the top
  of the picture, or F3's panel), and how long a session ran without a crash.
- What looked wrong, if anything, and the play log from the run:
  `%LOCALAPPDATA%\victory\logs\victory-nvidia-play-<date>-<time>-<number>.log`
  (or under `VICTORY_HOME` if you set it). F1's "WHAT LIMITS FPS" box (F2)
  says what held the frame rate back; include it if you can.

No screenshots of the title in issues, please: describe what you see, or link
a recording.

## What this fork changes

On top of VIctory-NVIDIA (merged up to 2026-11-30), measured on the PC below.

| Change | What it does |
| --- | --- |
| **No white textures on 6 GB cards** | Upstream keeps 512 MB of the card's budget free of texture copies (`VICTORY_TEXTURE_KEEP_FREE_MB`). On a 6 GB card the rest of the card's memory already fills the budget less that reserve, so every new texture was refused: ground, foliage and skin drew white. This fork sets it to 0 |
| **Texel lookups as before** | The title's texel lookup (XG `GetTexelCoordinate`) is refused again for XOR-swizzled textures, as before upstream PR #2468, from which skin turned patchy in a bisect (`VICTORY_XG_XOR_COORDINATES=1` answers them) |
| **No stalls** | Two ports from other forks (a weak-reference buffer sweep and a tier-by-tier buffer lookup) caused 0.4-11 s stalls. Both reverted: 7 stalls at the spawn -> 0 |
| **No lost card in long sessions** | Objects the emulator lets go are dropped 64 submissions after their last use on every PC (`VICTORY_BURY_LAG`); it was 16 on PCs with 32 GB of RAM or less. Command lists that have run keep the shorter delay (`VICTORY_LIST_LAG`), so memory stays near where it was. On the PC below: the card lost for good after 37 minutes at 16, a 91-minute drive with one error the driver recovered from at 64 |
| **Faster in the city** | Barriers narrowed to the resource and subresource they guard (`VICTORY_NARROW_BARRIERS`, VIctory-NVIDIA's switch, on in play here): 10.7 real fps against 8.4 on a city drive |
| **Card memory closer to its budget** | Small textures in 4 KiB pieces again (`VICTORY_POOL_SMALL`: 4.98 GB in use of a 5.03 GB budget instead of ~5.9), and windows the card refuses for its budget placed in its texture blocks' free ranges (`VICTORY_HOLE_BUFFERS`, this fork's: the card 60-100 ms a frame near the city instead of 269) |
| **No game-ending texture copies** | The emulator can hold a texture without its largest levels. Copies into or out of such a texture now use the level it holds, and a copy that would not fit is left out. Before, one such copy ended the game after about an hour ("a host command list did not close") |
| **No stalls in the memory sweep** | The once-a-second memory sweep no longer waits for locks other threads hold; it passes them over until the next sweep (`VICTORY_SWEEP_WAIT=1` waits). One sweep had held the game 2.6 s and the title's own watchdog ended it; in two drives since (71 and 114 minutes) the longest took 0.45 s. Sweeps of 250 ms and more name their slow steps in the log |
| **Fewer long stalls** | The address-space walk every 5 s is off (`VICTORY_PROCESS_MEMORY=0`: 23 minutes with no stall over 1 s and 11.9 real fps, against stalls of 1-3.4 s and 9.8 fps), and no new texture staging buffer is made under 1.5 GB of free RAM (`VICTORY_STAGING_RAM_RESERVE_MB`) |
| **Less lock waiting** | Binds that ask about the same heap table again skip the command list's lock (`VICTORY_HEAP_TABLES_KEPT=0` turns it off), and threads that only look at what the queues hold no longer wait behind each other (`VICTORY_RELEASE_SOON=0`). Both from the larp project |
| **Audio off the title's threads** | DSP convolution and Opus decoding run on threads of their own (`VICTORY_DSP_ASYNC`, `VICTORY_APU_ASYNC`, on), after the ReVictory-RDNA3 fork |
| **Built for AVX2** | Windows builds target x86-64-v3 (AVX2, FMA, BMI1/2); the title needs AVX2 anyway. The build setting is from the SandBar fork |
| **Memory work under test** | The sweeps, eviction limits, residency priority, best fit and compaction under "Settings under test", off by default. Compaction follows VIctory-NVIDIA's (its commit 87ab23ea8) |
| **Frame generation stays on** | FSR 3 frame generation used to switch off whenever a frame came late; it now allows two late frames first (`VICTORY_FG_PREPARE_GRACE`, from the idea of upstream PR #3863) |
| **Faster at the spawn** | `VICTORY_GUARD_HOT=50` and `VICTORY_AHEAD_GAP_KB=65536`: 7.9 -> 8.6 real fps. The launcher sets them; `PLAY_SCORPION.cmd` does not yet |
| **~25 ms a frame faster in busy views** | `VICTORY_CARD_BUFFERS_MIN_KB=64`: title buffers under 1 MB are compared on the card instead of copied and compared on the CPU (120 -> 95 ms a frame at the same draw count) |
| **Fewer memory-protection calls** | Neighbouring write-guarded blocks of title memory are opened in one call (`VICTORY_UNGUARD_RUNS`, on unless `0`) |
| **Cheaper translated shaders** | Cheaper forms of the console's legacy multiply and four-dword loads (from VIctory-Turing), and a wave64 ballot loop that now translates on 32-lane cards |
| **Clean sound with frame generation** | The audio decoder runs in Windows' "Pro Audio" class at the highest priority (`VICTORY_AUDIO_PRIORITY=0` turns this off) |
| **Sharper picture, no cost** | Output at the display's size instead of 1920x1080 stretched (the title renders 960x540 either way) |
| **No shader preload after every rebuild** | The first-start preload is keyed by the translator's fingerprint, so a rebuild that leaves the translator alone starts in seconds. `VICTORY_PRELOAD_QUICK=1` warms only the pipelines earlier sessions used |
| **Memory report by kind** | Every 5 s the log splits the card's memory into texture blocks, title buffers and windows |
| **Scorpion menu (F4)** | The optional mod menu above, and the title's script calls behind it |
| **Pad macros** | Button sequences on the stand-in pad from a `pad-macro.txt` in the home folder (`hold <buttons>` / `release` lines) |

**Tried and left out** (no gain, or a worse picture):

- `VICTORY_SEND_CHANGED=1` (~110 ms a frame slower, 8 -> 4 fps) and
  `VICTORY_PORT_CONSTANTS=1` (13.6 ms slower): both stopped the neon green
  vehicles of older builds, which no longer show in play on the current build.
- `VICTORY_INPLACE=3` (title memory in place, buffers too): 8.1 fps against
  8.6, the card could map only 108 of 1,760 windows. `VICTORY_INPLACE=1` drew
  objects black on the build of 2026-11-30; on the current one it is under
  test (above).
- `VICTORY_LIST_PRIORITY=-1`: 7.4 fps against 7.9.
- `VICTORY_EXACT_MERGE=pc`: right colours, 53 ms a frame slower (kept as a
  diagnostic switch).
- `VICTORY_SYNC_FINE`, `VICTORY_SYNC_IN_PLACE`, `VICTORY_SPANS_QUICK`,
  `VICTORY_CARD_ALL`, and leaving out the slowest compute shader: within noise.

## The PC it is measured on

| Part | What |
| --- | --- |
| CPU | AMD Ryzen 5 5600X (6 cores, 12 threads), Windows power plan High performance |
| GPU | NVIDIA GeForce RTX 2060, 6 GB; repasted, overclocked +100 core, +215 memory |
| RAM | 32 GB DDR4-2666 (2x16 GB) |
| OS | Windows 10 (19045), D3D12 Agility SDK 1.614.1, NVIDIA driver 610.47 |
| Display | 2560x1440 |

## How it was put together

By measuring rather than guessing:

1. **Started from VIctory-NVIDIA**, the fastest and best-looking build on this
   card, and later merged its newest changes in.
2. **Found where the time goes**: GPU timing per command, a frame timeline,
   CPU profiles of the emulator's threads, and PresentMon for presents. The
   title's own GPU work is most of each frame, and the card is busy nearly
   all of it; of the emulator's CPU work, most is copying the title's memory
   to the card.
5. **Long drives for stability**: the play log, the card's memory lines and
   Windows' event log for the driver's errors, over an hour or more in the
   city.
3. **Tested each idea in a fixed scene**, against a fit of frame time to draw
   count, or with the emulator's A/B tester that switches settings on and off
   within one session. Only what measured better was kept.
4. **Tracked down the green vehicles** with the emulator's up-copy check: it
   showed older values going up over what shaders had written through
   undeclared views. `VICTORY_SEND_CHANGED` prevents it, but costs too much on
   this PC; on the current build the green no longer shows in play.

## Credits

This fork is a thin layer over a tree of other people's work. Almost all of
the code is theirs.

**The project this fork is built on**

- **[VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA)**:
  the whole emulator on NVIDIA (the shader translator, the Direct3D 12 layer,
  DLSS and FSR 3 frame generation, the F1 menu, the shader preload, the relay
  and late wait that keep the card busy). Also the switch that fixes the green
  vehicles (`VICTORY_SEND_CHANGED`, at a cost here), the up-copy check that found them,
  and the A/B tester, timeline and GPU timing behind every measurement in this
  README. Its full history and authorship are in that repository.

**What VIctory-NVIDIA is built on, as its own credits name them**

- **[foxhound](https://github.com/readmet3xt-lab/foxhound)**:
  VIctory-NVIDIA's base since 2026-11-26 (see also
  [docs/README-foxhound.md](docs/README-foxhound.md)).
- **[VIctory](https://github.com/Marvisak/VIctory)** and its contributors:
  the loader, the runtime services, the Direct3D 12 back end and
  the shader recompiler.
- **[victory-fork](https://github.com/fxceless/victory-fork)**,
  **[VIctory-7900XTX](https://github.com/avatarmanz/VIctory-7900XTX)**
  (among others, the submission line),
  **[cool_fox](https://github.com/codec-d/cool_fox)**, the
  **[AMD VIctory fork](https://github.com/DexNom/VIctory)**,
  **[VIctory-Belobug-AMD](https://github.com/Belobug/VIctory-Belobug-AMD)**
  (the descriptor sync and lock changes, A/B tested here), and the others
  foxhound's README names.
- Everyone who sent pull requests to VIctory-NVIDIA, and the testers it
  thanks, among them those who shared saves.

**Other projects this fork took from**

- **VIctory-Turing**: the cheaper legacy multiply and four-dword loads.
- **The larp project**: the heap-table lock skip, the queue looks and the
  heap-event hooks.
- **The ReVictory-RDNA3 fork**: audio work on threads of its own (written
  anew here). **The SandBar fork**: the x86-64-v3 build setting.
- **The scripthook-vi project**, **the Z-ROX mod menu** and **the jaxe
  project**: the mod menu's rows, as the Scorpion menu section says.
- **The VODKA project** (its XeSS code itself from **the jaxe project**):
  XeSS frame generation (written anew here).

**Other companies' parts and the tools used**

- **NVIDIA**: DLSS, Streamline and Reflex, loaded at run time from NVIDIA's
  own files (not part of this repository).
- **AMD**: FidelityFX FSR 3 frame generation, loaded at run time from AMD's
  own files (not part of this repository).
- **Intel**: XeSS frame generation and XeLL, loaded at run time from Intel's
  own files (not part of this repository).
- **Microsoft**: the Direct3D 12 Agility SDK (fetched at run time, not part of
  this repository), PIX and the Windows Performance Toolkit.
- Measured with **[samply](https://github.com/mstange/samply)**,
  **[PresentMon](https://github.com/GameTechDev/PresentMon)** and **LLVM**'s
  symbolizer. Much of this fork's code and testing was done with
  [Claude Code](https://claude.com/claude-code).

## Changes from VIctory-NVIDIA

This is a modified version of VIctory-NVIDIA (GPL-3.0-or-later, section 5).
Modified in November and December 2026:

| Where | Change |
| --- | --- |
| `crates/victory-gpu` | The two reverted buffer ports, FSR 3 frame-generation grace (`streamline/fsr.rs`), XeSS frame generation (`streamline/xefg.rs`), the memory report by kind, optional PIX capture (`VICTORY_PIX`, F11), `VICTORY_EXACT_MERGE` (`shadow.rs`), the menu plugin loader (`host/plugin.rs`), the free delay and command-list delay (`host.rs`), windows in texture blocks' free ranges, the texture sweeps, eviction limits, residency priority, best fit and compaction (`resource.rs`, `resource/rendered.rs`, `pool.rs`, `sweeping.rs`), the heap-table lock skip (`draw.rs`), the queue looks (`queue.rs`), heap events (`heapfeed.rs`), the late-frame timeline (`timeline/`), texture copies by the level a texture holds (`list.rs`, `resource.rs`), the memory sweep's step timing and lock skips (`host.rs`, `shadow.rs`, `texture.rs`) |
| `crates/victory-shader` | Cheaper legacy multiply and four-dword loads, the wave64 ballot loop, one descriptor handle per index, the shader census and tests |
| `crates/victory-hle` | The audio decoder's priority (`modules/audio.rs`), audio on its own threads (`modules/dsp.rs`, `modules/apu.rs`), the mix's stream lock given back without an output (`audiomix.rs`), input (`modules/gameinput.rs`), the title's window kept in front (`modules/lifecycle.rs`), write-guard runs (`writewatch.rs`), script calls and natives (`scriptvm.rs`, `natives.rs`), the mod menu's actions (`trainer.rs`, `clothing.rs`), heap events (`heap_events.rs`), texel lookups of XOR textures refused (`modules/xg.rs`) |
| `crates/victory-loader` | Groundwork for the script calls, the heap-event hooks (`detour.rs`), profiler phases (`profile.rs`) |
| `apps/victory` | Play defaults (among them no texture keep-free reserve, narrowed barriers, small textures, no address-space walk), the preload keyed by the translator, `VICTORY_PRELOAD_QUICK` |
| `.cargo/config.toml` | New: x86-64-v3 for Windows builds |
| `extras/scorpion-menu` | New: the F4 mod menu DLL |
| `extras/scorpion-launcher` | New: the Scorpion AIO Launcher and its setup |
| `PLAY_SCORPION.cmd` | New: starts the title with this fork's settings |
| `README.md` | Rewritten for this fork |

Most settings this fork turns on (`VICTORY_CARD_BUFFERS_MIN_KB=64`,
`VICTORY_NARROW_BARRIERS` and others above) are switches VIctory-NVIDIA
already has; the tables above say which ones this fork added.

## License

GPL-3.0-or-later, as VIctory-NVIDIA and the projects it is built on. See
[LICENSE](LICENSE); the one file it does not cover is named in
[docs/asset-policy.md](docs/asset-policy.md). The copyright notices of the
original authors are kept in the source. The complete source of this version
is this repository.
