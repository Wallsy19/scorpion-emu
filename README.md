# Scorpion EMU

An Xbox Series emulator build for NVIDIA cards, tuned and fixed for an RTX 2060.
It is [VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA) with a
handful of fixes and settings on top, put together over a few days in late
November 2026 and kept level with that project. No files of the title are part
of it, and none are shared: you need your own dump of a copy you own.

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

Also: mod menu on or off (F4 in game), dark mode, uninstall from Windows
Settings > Apps.

It is a **work in progress**: the settings are a first guess from one PC, and
every report makes them better. Windows SmartScreen or an antivirus may warn
about it (new, not code-signed, and an emulator rewrites program memory): that
is a false positive, and the release page gives the SHA-256 to check. If you are
not sure, don't use it. The launcher is closed source; the emulator inside is
this repository.

## Latest (2026-12-02)

### What is known

Measured at the spawn on the RTX 2060 below (median of world frames, FSR 3
frame generation on, DLSS Performance at 1080p):

| Build / change | Real fps | Stalls over 0.3 s |
| --- | --- | --- |
| 2026-12-01 build | 6.3 | 7, up to 11 s |
| This build | 7.9 (7.5 with frame generation) | 0 |
| + `VICTORY_GUARD_HOT=50` | 8.4 | 0 |
| + `VICTORY_AHEAD_GAP_KB=65536` | 8.6 | 0 |
| Same, today | **11.2** (~22 shown) | 0 |

Best outdoors so far, on the build of 2026-11-30 (before the 522-commit
upstream merge of 2026-12-01), FSR 3 frame generation on:

| Where | Real fps | Shown fps |
| --- | --- | --- |
| Open country, looking at the sky or ground | up to ~15 | up to ~30 |
| Driving through the wilderness | 12-14 | 23-28 |
| Standing in a town, busy view | ~10 | 19-21 |
| Driving in town traffic | 9-10 | 18-20 |

### Known bugs

- **White textures since the 2026-12-01 upstream merge**: roads and ground
  draw white, foliage has white bits, skin looks pale with a net pattern, the
  bed indoors is speckled and rooms look washed out. They fill in slowly over
  time but do not all clear. The build before that merge draws them right
  (but its card time is ~25% higher). Ruled out so far: video memory and
  texture room settings, the wide shader pass, write-guard runs, the exact
  legacy multiply, upstream's two texture-queue commits, and the nine play
  defaults the merge added. Next: upstream's later texture rework.
- With `VICTORY_SHADER_OPT=447` (wide pass off) bodies flicker black and white.
- Skip Cutscene in the Scorpion menu: fixed in code, not yet tried in game.

- **The stalls (0.4-11 s) are gone.** They came from two ports taken in
  2026-11-30: the weak-reference buffer sweep and the tier-by-tier buffer
  lookup. Both are reverted.
- **FSR 3 frame generation stays on.** It used to switch off whenever a frame
  came late; now it allows two late frames first (`VICTORY_FG_PREPARE_GRACE`,
  from the idea of upstream PR #3863).
- **Where a frame goes** (~89 ms): about 52 ms copying title memory between
  RAM and the card (4,500 copies a frame), about 41 ms waiting for results to
  come back, and the card itself 87-97 ms running the translated shaders. All
  12 CPU threads are close to busy.
- **Video memory is over budget**: 5.6-5.85 GB in use against 5.14 GB. Roads
  in the distance that load and then turn white are most likely this.
- **Skipped draws**: about 780 ray-tracing passes a frame are left out on
  purpose (no structure builder yet). They cost no card time.
- Kept as defaults in the launcher: `VICTORY_GUARD_HOT=50`,
  `VICTORY_AHEAD_GAP_KB=65536`. Tried and dropped: `VICTORY_LIST_PRIORITY=-1`
  (7.4), title memory in place (`VICTORY_INPLACE=3`, 8.1: the card could map
  only 108 of 1,760 windows).
- Also in this build: neighbouring write-guarded blocks are opened in one
  call (`VICTORY_UNGUARD_RUNS`); cheaper forms of the console's legacy
  multiply and four-dword loads in the translator (from VIctory-Turing, about
  78 -> 71 ms of card time a frame there); the Skip Cutscene site in the
  Scorpion menu fixed (not yet tried in game); shader unit tests pass 546 of
  546 on the card with `VICTORY_TEST_AGILITY=1`.

### What we are working towards

1. **Less video memory without a worse picture.** The memory report now splits
   the card's memory by kind (texture blocks, title buffers, windows). Next run
   reads it to see what is held and wasted.
2. **Fewer buffers made and freed.** About 35 card buffers a second are
   created and dropped; NVIDIA's driver is slow at that (RPCS3 fixed the same
   problem by reusing them).
3. **Less CPU work per frame**: fewer copies of title memory, and a probe of
   whether the NVIDIA driver can map title memory onto the card without a copy.
4. **The white textures** (see Known bugs): merging upstream's texture rework
   (texture park, texture quality setting, shared targets off).

## 2026-12-01

- **Upstream merged again**: VIctory-NVIDIA up to 2026-11-30. The hair bug
  that came with it (long spiky strands on every character, from upstream PR
  #2357's shader integer folds) is taken out with upstream's own revert
  (PR #4567). Checked in game on the RTX 2060: hair draws normally.
- **More of the Scorpion menu (F4)**, ported from
  [Z-ROX](https://git.gtahub.st/recklessfish/Z-ROX--mod-menu) (see the table
  below). Working in game: add cash, give all weapons, unlimited carry, the
  damage proofs, infinite stamina, no ragdoll. Cash stops at $20,000 in the
  wallet: the game refuses more. New and not yet tried in game: a Current
  Vehicle page, fast run, slow motion, clear area, skip cutscene, and
  **Density** (people and traffic at 100/50/25/0 %, to see whether fewer of
  them helps the frame rate).
- **"Device hung" (0x887A0006) 40-190 s into the world**: upstream PR #3686
  matches it. NVIDIA caps a descriptor heap at 1,000,000 views, and since the
  emulator took more of them for itself, the title's highest slots can point
  at other draws' tables. A 10-minute session on this build did not hang. If
  it hangs for you, try `VICTORY_DYNAMIC_SLOTS=262144` and report: it gives
  the title its slots back, at the risk of dropped draws where a new area
  streams in fast.
- **Pipelines compiled again every session**: the pipeline library now saves
  early in a session (after 200 new pipelines or 30 s in the world, upstream
  PR #3702). It used to save every 2-4 minutes, and a crash before that lost
  everything the session had compiled. The library keeps the pipelines of
  every translator version and only grows (3.7 GB here, which makes each
  save slower): deleting `cache\pipelines\adapters\<your card>\host-pipelines.bin`
  and running one full preload shrinks it.
- **Memory climbing in long sessions**: a pipeline the driver refuses for
  lack of memory is now tried six times, 1-16 s apart, and then left for the
  rest of the session (upstream PR #4694), instead of being retried forever.
- `VICTORY_PRELOAD_QUICK=1`: the preload warms only the pipelines earlier
  sessions used.
- **The frame rate is still the main problem.** The merged build is not
  measured yet. A first look: 5.9 real fps (11.8 shown) on a balcony just
  after start, with video memory over budget (5.5 of 4.9 GB) and shaders
  still compiling.

## State, and testers wanted (2026-11-29)

**We need testers. Any and all help is welcome**: other cards (above all
other NVIDIA cards with 6-12 GB), other CPUs, longer sessions, and reports of
what draws wrong where. Open an issue with your card, CPU, RAM, the scene, the
fps line from the top-left corner and the F1 "WHAT LIMITS FPS" box, and the
log from `logs\` if something broke.

**Where it stands:** boots, menus, open world and missions are playable
(on foot, driving, gunfights). On the RTX 2060 6 GB below, after the latest
upstream merge: **8.5-10 real fps, 17-20 shown** with FSR 3 frame generation in
town (8,000-9,000 draws a frame), up to ~15 / ~30 looking at open country.

- **The limit is the card running the title's translated shaders.** The
  layer's own card meter: 85-100 ms of card time a frame, ~70-90 ms of it the
  title's own lists, against ~5 ms for the layer's copies and compares; the
  emulator's submitting thread waits 7-28 ms a frame for the card. The time
  is spread over ~1,200 kinds of commands (the largest 3.6 ms), so no one
  shader is to blame, and it is not barriers (dropping the title's waits
  for earlier shader writes changed nothing: 18.5-19.5 ms per 1,000 draws
  in every mode), video memory (cutting texture room by 10 points or card
  buffer copies by half did not help) or the output size (1080p with DLSS
  Ultra Performance: same fps; the title renders at 960x540 either way).
  More fps needs faster shader translation, which upstream works on.
- The card was overclocked (+100 core, +215 memory) after a repaste: 63-69 C
  instead of 86-87 C. No fps change at this level.
- `VICTORY_NEW_BATCH=1`, `VICTORY_MEMORY_NO_WAIT=1` and
  `VICTORY_FLUSH_SIFT=1` are on by default now (slightly faster in two runs).

**Optional: the Scorpion menu (F4)**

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
| Player: Wanted Level 5 stars | working in game |
| Weapons: Infinite Ammo | working in game (no reload, ammo never runs out) |
| Time of day | working in game |
| Freeze time | working in game |
| Weather | working in game |
| Heal | working in game |
| Vehicle spawn | experimental: set `VICTORY_SCRIPT_VEHICLE=1`; supply `vehicles.tsv`; the vehicle stays inert until touched |
| Player: Add $10,000 to $10,000,000 | working in game, up to $20,000 in the wallet (the game refuses more) |
| Player: Bulletproof, Fireproof, Explosion-proof, No Fall Damage | working in game |
| Player: Infinite Stamina, No Ragdoll | working in game |
| Weapons: Give All Weapons | working in game (65 weapons given in the test, with ammo) |
| Weapons: Unlimited Carry | working in game |
| World: No Traffic | may not work as named; Density is the frame-by-frame way |
| World: Density 100/50/25/0 % | new, not yet tried in game |
| Player: Fast Run; World: Slow Motion, Clear Area, Skip Cutscene | new, not yet tried in game |
| Current Vehicle: Repair & Clean, Flip Upright, Boost, Invincible, More Power | new, not yet tried in game |
| Weapons: Weapon Spawner, Explosive Ammo; Noclip | coming |

The menu reads `vehicles.json` and `cheat-unlocks.txt` from
the home folder if they are there. None of them is shipped: bring your own.
For how the script calls work and their current limits, see
[docs/script-calls.md](docs/script-calls.md). The experimental vehicle route
follows the description in the [scripthook-vi project](https://github.com/modpapi/scripthook-vi);
none of its code is used. Native facts use its NativeDB data, licensed
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The cash, weapon,
vehicle and world rows (`crates/victory-hle/src/trainer.rs`) are ported from
[Z-ROX](https://git.gtahub.st/recklessfish/Z-ROX--mod-menu) by Zettrox
(GPL-3.0-or-later, like this repository). Each address is checked before
use against a hash of the bytes Z-ROX expects there, and on another build
of the title every one of those rows turns off.

**Fixes and additions in this fork since the first release**

- **Cheat codes typed for you were removed**: the F4 list and the menu rows
  that entered codes on the phone are gone; the menu sets things directly.
- **Pad macros**: button sequences pressed on the stand-in pad, stepped by
  title frames (`VICTORY_PAD_MACRO_FRAMES`, default 6) and the clock (taps of
  `VICTORY_PAD_MACRO_PRESS_MS`, 200, gaps of `VICTORY_PAD_MACRO_MS`, 1000), from a
  `pad-macro.txt` in the home folder (`hold <buttons>` / `release` lines).
- **No shader preload after every rebuild**: the first-start preload is keyed
  by the shader translator's fingerprint and the exe's folder, not the exe's
  bytes, so a rebuild that leaves the translator alone starts in seconds.
- **Texture defaults restored after the upstream merge** (catch-up 0, 16 ms
  staging, slot eviction off): 140 ms preparing a frame instead of 185-190,
  with the merge's NaN scrub kept (it fixes black roads).
- **Sound no longer breaks up with frame generation**: the XMA decoder thread
  runs in Windows' "Pro Audio" class at the highest priority.
- **About 25 ms a frame faster in busy views** with
  `VICTORY_CARD_BUFFERS_MIN_KB=64`.
- **Correction:** `VICTORY_SEND_CHANGED=1` did stop the neon green vehicles,
  but it cost ~110 ms a frame (4 against 8 fps), so it is off. The green
  vehicles can come back until a cheaper fix exists.

**Fixed by the second upstream merge:** interiors at night (lamps now light the room).

**Known issues:** some vehicles/boats now and then neon green (above);
character arms that flicker between black and normal; an odd house drawn
black; one
freeze (presenting stopped, no error) in ~1 hour of tests tonight.

## Latest release plays at

Measured 2026-11-29 on the PC listed under [The PC it is measured on](#the-pc-it-is-measured-on),
on the build just before the latest upstream changes were merged in (the
merged build is not measured yet). Series S profile, DLSS Performance, AMD
FSR 3 frame generation 2x, output 2560x1440 borderless.

**Real** is the frames the title renders; **shown** is with frame generation.
Each row is frame-time samples over 1-3 minutes.

| Where | Real fps | Shown fps | Frame time |
| --- | --- | --- | --- |
| Looking at the sky or the ground | up to ~15 | up to ~30 | ~65 ms |
| Driving through the wilderness | 12-14 | **23-28** | 72-86 ms |
| Standing in a town, busy view | ~10 | **19-21** | 95-105 ms |
| A very busy view | 9.5 | 19 | ~105 ms |
| Driving in town traffic | 9-10 | 18-20 | ~100-110 ms |
| Night outdoors in town | 8 | 16 | ~118 ms |
| Indoors at night | ~10 | ~21 | ~96 ms |

- **What is on screen sets the frame time**: about 66-75 ms, plus ~7 ms for
  every 1,000 draw commands. At night each pixel is lit by many small lights
  instead of the sun, so night costs more although less is visible.
- **The card is the limit** (~95% busy). Most of each frame is the title's
  own GPU work, not the emulator's.
- **The first hours of a new build stutter** while driving into new places:
  the driver builds each pipeline the first time it sees it. The shader
  preload (below) builds them ahead of time.

## Since merging upstream (2026-11-29)

All of VIctory-NVIDIA's changes up to 2026-11-29 are merged in (459 commits),
among them shader translator fixes for wave64 programs no other form lowered
on 32-lane cards, the tree instance culling, byte and halfword constant buffer
loads, a shared lock in the copy path, a cap on how long a frame waits for its
compute pipelines, and the "WHAT LIMITS FPS" box at the top of F1 (F2).

**Found so far**

- **The first start of the merged build is slow: 5 real fps (10 shown), 202 ms
  a frame**, against ~100 ms on the build before in the same kind of view.
  The translator changed, so every shader is translated again as the title
  meets it (4,330 in the first minutes), and the driver builds each pipeline
  again. The emulator's submitting thread then works ~185-190 ms a frame
  (~110-120 before) and the card stands idle ~55-65 ms a frame behind it.
- So the shader preload matters after every update: it translates every
  shader up front in a few minutes, then builds the pipelines. **It must run
  with the same settings as the game** (`PLAY_SCORPION.cmd preload`, or F1):
  a bare `victory.exe preload` built a cache under another key, and the title
  translated 4,330 shaders again in its first minutes, with the CPU 94% busy.
- **`VICTORY_SEND_CHANGED=1` was the largest cost**, not the merge: with it
  241 ms a frame (4 fps), 255,000 upload ranges a frame and 92 ms waiting for
  the card; without it 124-132 ms (8 fps, 15 shown), 33,600 ranges and 27 ms.
  It is no longer on by default.
- F1's "WHAT LIMITS FPS" box said: limit the CPU (the card waits 63 of every
  230 ms), and video memory full (5.2 of 4.9 GB) on the 6 GB card.
- **Close the game with its window's X or Alt+F4, never by ending the process.**
  The compiled pipeline library (`host-pipelines.bin`) is only written when
  the title is closed that way (it is suspended, the library is saved, then
  the process ends; 5 s here). Here the game had been ended from outside for a
  whole night: the library stayed as it was, and every launch built the same
  ~1,700 pipelines again, with the stutter that comes with them. Shaders were
  not affected: they come from the shader cache (4,229 hits, 0 misses).
- **The 6 GB settings from VIctory-Lite** (`VICTORY_CARD_ROOM_FOR_TARGETS_MB=1024`,
  `TEXTURE_POOL=0`, `WINDOW_KB=64`, `WINDOW_TAILS=1`, `TEXTURE_ROOM_PERCENT=90`,
  `PIPELINE_LOWEST=0`, `SLOT_EVICT=1`), all together: 10.7 real fps, 21.4 shown,
  outdoors (about 6 and 12 before), but grass, bushes and some trees drew
  white (their textures never arrived). The four that do not touch textures
  on their own (`CARD_ROOM_FOR_TARGETS_MB`, `WINDOW_KB`, `WINDOW_TAILS`,
  `PIPELINE_LOWEST`) doubled the submitting thread's work (312 against 158 ms
  a frame, 3 fps): not used.
- **Why the merged build was slower than the one before it:** upstream's
  merge raised three texture defaults: `VICTORY_TEXTURE_CATCHUP` 0 -> 1,
  `VICTORY_TEXTURE_STAGE_MS` 16 -> 24 and `VICTORY_SLOT_EVICT` on. Set back
  (now the defaults here), the submitting thread works 140 ms a frame instead
  of 185-190, 10 real fps (20 shown) at ~7,000 draws, and the picture keeps
  the merge's fixes: `VICTORY_NAN_SCRUB` keeps the roads from drawing black,
  and without slot eviction no grass or bushes draw white.
- **Busy areas (9,400-10,900 draws) still drop to 5-6 real fps (9-12 shown).**
  The card is 91% busy, the game uses ~23 GB of a 32 GB PC (1 GB left, the
  page file in use) and the 2060 sits at its 87 C limit. Next: where the
  emulator's memory goes, and the ~7,000 indirect draws a frame that are not
  joined.

**Next**

1. Run the preload, then measure the merged build in the same scenes as the
   table above, against the same frame-time-to-draws fit.
2. Check whether the three compute shaders that did not translate before now
   do, and whether that brings the light back to interiors at night.
3. Read F1's "WHAT LIMITS FPS" and the emulator's own frame-rate log in busy
   views, then work on the largest cost found. Candidates from the last
   profiles: the refreshes of the title's memory before each submission
   (35-50 ms a frame on the submitting thread), asking Windows which pages
   were written, and the card waiting for the submitting thread.
4. Keep measuring each change in a fixed scene, and keep only what is faster
   with the picture unchanged.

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

- Windows 10 or 11, an NVIDIA RTX card (6 GB or more), 32 GB of RAM
  recommended.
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

F1, PRELOAD SHADERS, or with the title closed:

```
PLAY_SCORPION.cmd preload
```

It translates every shader and builds every known pipeline (about 90,000):
a few hours on this PC, then starts the title. It can be stopped at any time
and goes on where it was. A new build or a new NVIDIA driver starts it over.

Run it this way, not as a bare `victory.exe preload`: the shader cache is
keyed by the settings a start uses, and a bare preload builds a cache the
title, started with this fork's settings, does not read. It then translates
everything again while you move around.

## On a faster PC: what to try, and how to report

The settings above are tuned for a 6 GB RTX 2060. With more card memory or a
faster GPU, these are worth testing. Change one at a time and compare in the
same place.

| Try | What it gives | What it costs |
| --- | --- | --- |
| `VICTORY_THIN=0` (add `--set VICTORY_THIN=0` in `PLAY_SCORPION.cmd`) | **Strand hair renders, and no character heads go missing** (F1 warns of this as THIN LISTS (HEADS MAY BE MISSING)) | ~18% fewer fps in a public test on an RTX 4080 SUPER (28 -> 23 rendered). Left off here: the 2060 has no frames to spare |
| DLSS Quality instead of Performance (F1) | A sharper picture | More GPU time |
| DLSS frame generation (RTX 40 and 50; F1, FRAME GEN TYPE) | Smoother than FSR 3, more than 2x on RTX 50 | Not available on RTX 20 and 30 |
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

Each fix was measured on the PC below.

| Fix | What was wrong | What it does now |
| --- | --- | --- |
| **~25 ms a frame faster in busy views** | Title buffers under 1 MB were copied and compared on the CPU, about 25 MB a frame | `VICTORY_CARD_BUFFERS_MIN_KB=64`: compared on the card instead. 120 -> 95 ms a frame at the same draw count, 36 of 36 samples faster, the picture unchanged |
| **Sound breaking up with frame generation on** | With frame generation on, the emulator's threads kept every processor busy and the audio decoder fell behind | The decoder runs in Windows' "Pro Audio" class at the highest priority (`VICTORY_AUDIO_PRIORITY=0` turns this off): clean sound at full frame rate |
| **Sharper picture, no cost** | Output at 1920x1080, stretched to the display | Output at the display's size. The title renders 960x540 either way, so only DLSS and frame generation do more: no measurable cost |

**Tried and left out** (measured here, no gain or a worse picture):

- Leaving out the slowest compute shader: no gain (it runs beside other work).
- `VICTORY_SYNC_FINE`, `VICTORY_SYNC_IN_PLACE`, `VICTORY_SPANS_QUICK`
  (A/B tested in one session): within noise.
- `VICTORY_CARD_ALL`: no gain.
- `VICTORY_INPLACE=1`: objects drew black.
- `VICTORY_PORT_CONSTANTS=1`: also fixes the green vehicles, but 13.6 ms a
  frame slower.
- Settling instead of merging under shader writes (`VICTORY_EXACT_MERGE=pc`):
  right colours, 53 ms a frame slower. Kept as a diagnostic switch.
- `VICTORY_SEND_CHANGED=1`: **fixes the neon green vehicles** (only the words
  the title changed go up, so what shaders wrote through views nobody declared
  stays; the up-copy check showed 74% fewer older values sent up), but it
  turned ~33,600 upload ranges a frame into ~255,000 and cost **~110 ms a
  frame** (8 -> 4 fps). Not on by default; try it on a fast CPU.

**The neon green vehicles, boats and clothes, explained**: some draw in one
flat neon green (with red rims) or see-through green beside identical ones
drawn right. Shaders write per-object tints into buffers through views the
emulator does not see declared, and refreshes send the CPU's whole, older
page up over them. `VICTORY_SEND_CHANGED=1` and `VICTORY_PORT_CONSTANTS=1`
both fix it, each at a cost; a cheaper fix is still to be found.

## The PC it is measured on

| Part | What |
| --- | --- |
| CPU | AMD Ryzen 5 5600X (6 cores, 12 threads), Windows power plan High performance |
| GPU | NVIDIA GeForce RTX 2060, 6 GB; repasted, overclocked +100 core, +215 memory |
| RAM | 32 GB DDR4-2666 (2x16 GB) |
| OS | Windows 10 (19045), D3D12 Agility SDK 1.614.1 |
| Display | 2560x1440 |

## Known issues

- Interiors at night are very dark: lamps glow but light little around them.
- Now and then a single house draws black.
- Some vehicles, boats and clothes draw flat neon green (see above).
- Ending the game from outside (Task Manager, a script that kills it) loses the
  pipelines it compiled that session: close it with the X or Alt+F4 instead.

## How it was put together

Over a few days, by measuring rather than guessing:

1. **Started from VIctory-NVIDIA**, the fastest and best-looking build on this
   card, and later merged its newest changes in.
2. **Found where the time goes**: GPU timing per command, a frame timeline,
   CPU profiles of the emulator's threads, and PresentMon for presents. The
   title's own GPU work is most of each frame; of the emulator's CPU work,
   most is copying the title's memory to the card.
3. **Tested each idea in a fixed scene**, against a fit of frame time to draw
   count, or with the emulator's A/B tester that switches settings on and off
   within one session. Only what measured better was kept.
4. **Tracked down the green vehicles** with the emulator's up-copy check: it
   showed older values going up over what shaders had written through
   undeclared views. `VICTORY_SEND_CHANGED` prevents it, but costs too much on
   this PC, so the cause is known and a cheaper fix is still open.

## Credits

This fork is a thin layer over a tree of other people's work. Almost all of
the code is theirs.

**The project this fork is built on**

- **[trustno1-coder/VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA)**:
  the whole emulator on NVIDIA (the shader translator, the Direct3D 12 layer,
  DLSS and FSR 3 frame generation, the F1 menu, the shader preload, the relay
  and late wait that keep the card busy). Also the switch that fixes the green
  vehicles (`VICTORY_SEND_CHANGED`, at a cost here), the up-copy check that found them,
  and the A/B tester, timeline and GPU timing behind every measurement in this
  README. Its full history and authorship are in that repository.

**What VIctory-NVIDIA is built on, as its own credits name them**

- **[foxhound](https://github.com/readmet3xt-lab/foxhound)** by readmet3xt-lab:
  VIctory-NVIDIA's base since 2026-11-26 (see also
  [docs/README-foxhound.md](docs/README-foxhound.md)).
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and its
  contributors: the loader, the runtime services, the Direct3D 12 back end and
  the shader recompiler.
- **[fxceless/victory-fork](https://github.com/fxceless/victory-fork)**,
  **[avatarmanz/VIctory-7900XTX](https://github.com/avatarmanz/VIctory-7900XTX)**
  (among others, the submission line),
  **[codec-d/cool_fox](https://github.com/codec-d/cool_fox)**,
  **[DexNom/VIctory](https://github.com/DexNom/VIctory)**,
  **[Belobug/VIctory-Belobug-AMD](https://github.com/Belobug/VIctory-Belobug-AMD)**
  (the descriptor sync and lock changes, A/B tested here), and the others
  foxhound's README names.
- Everyone who sent pull requests to VIctory-NVIDIA, and the testers it
  thanks, including [DueTonight](https://github.com/DueTonight) and
  [mikan123pro](https://github.com/mikan123pro) for save sharing.

**Other companies' parts and the tools used**

- **NVIDIA**: DLSS, Streamline and Reflex, loaded at run time from NVIDIA's
  own files (not part of this repository).
- **AMD**: FidelityFX FSR 3 frame generation, loaded at run time from AMD's
  own files (not part of this repository).
- **Microsoft**: the Direct3D 12 Agility SDK (fetched at run time, not part of
  this repository), PIX and the Windows Performance Toolkit.
- Measured with **[samply](https://github.com/mstange/samply)**,
  **[PresentMon](https://github.com/GameTechDev/PresentMon)** and **LLVM**'s
  symbolizer. The mod menu's engine actions are ported from
  **[Z-ROX](https://git.gtahub.st/recklessfish/Z-ROX--mod-menu)** by Zettrox
  (GPL-3.0-or-later). Much of this fork's code and testing was done with
  [Claude Code](https://claude.com/claude-code).

## Changes from VIctory-NVIDIA

This is a modified version of VIctory-NVIDIA (GPL-3.0-or-later, section 5).
Modified in November 2026:

| File | Change |
| --- | --- |
| `crates/victory-hle/src/modules/audio.rs` | The XMA decoder thread in Windows' "Pro Audio" class at the highest priority (`VICTORY_AUDIO_PRIORITY`) |
| `crates/victory-gpu/src/shadow.rs` | `VICTORY_EXACT_MERGE`, a diagnostic switch for merges under shader writes |
| `crates/victory-gpu/src/host.rs` | Optional PIX frame capture (`VICTORY_PIX`, F11), named queues, a settle count in the frame-rate log |
| `crates/victory-hle/src/modules/gameinput.rs` | Input handling: an extra stand-in pad and key (upstream's own takes over when it is on) |
| `crates/victory-hle/src/modules/lifecycle.rs` | The title's window tracked and kept in front while it starts |
| `PLAY_SCORPION.cmd` | New: starts the title with this fork's settings |
| `crates/victory-hle/src/trainer.rs` | New (December 2026): the mod menu's engine actions (cash, weapons, carry limits, proofs, vehicle, world), ported from Z-ROX |
| `extras/scorpion-menu/src/menu.rs` | The menu rows that ask for those actions, and Density |
| `README.md` | Rewritten for this fork |

The settings this fork recommends (`VICTORY_CARD_BUFFERS_MIN_KB=64` and the
others in the table above) are switches
VIctory-NVIDIA already has.

## License

GPL-3.0-or-later, as VIctory-NVIDIA and the projects it is built on. See
[LICENSE](LICENSE); the one file it does not cover is named in
[docs/asset-policy.md](docs/asset-policy.md). The copyright notices of the
original authors are kept in the source. The complete source of this version
is this repository.
