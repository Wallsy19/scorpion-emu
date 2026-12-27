# Scorpion EMU

### ☕ [Support on Ko-fi](https://ko-fi.com/wallsy24)
### 💬 Fluxer: `Wallsy24#7987`

An Xbox Series emulator build for NVIDIA cards, tuned and fixed for an RTX 2060.
It is [VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA) with
fixes and settings on top, started in late November 2026 and last merged with
that project on 2026-12-01. No files of the title are part of it, and none are
shared: you need your own dump of a copy you own.

| Version | Engine | How to get it |
| --- | --- | --- |
| **0.2.2**, the release | this branch: VIctory-NVIDIA with our changes | the download below |
| **0.3.0**, the next one | branch [`scorpion-next`](https://github.com/Wallsy19/scorpion-emu/tree/scorpion-next): VODKA 0.9.0 with our changes | source only, no download yet ([more](#next-launcher-030-on-a-new-engine)) |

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
4. **Something wrong? Dev launch.** PLAY is for playing: no debugging, no
   reports. Dev launch starts a debug build of the same emulator, with the whole
   log and its numbers on the picture (slower). If the game crashes there, the
   report fills itself out (your PC, settings and the log, with your user and PC
   names taken out): press Send and post it.
5. **Updates itself.** At each start it checks for a newer release; one click
   downloads it, checks its SHA-256 and installs it over the old one.
   (0.1.0 has no updater: install 0.1.1 by hand once.)

Also: mod menu on or off (F4 in game), dark mode, uninstall from Windows
Settings > Apps.

The latest release, **0.2.2 (2026-12-17)**, makes Dev launch as fast as PLAY
(it no longer times the card at every change of pipeline) and keeps 0.2.1's
night city fix. It carries this repository's emulator as it was that day, as a
build for playing and a debug build. Its shaders are the same as 0.2.0's;
coming from 0.1.9 or older, press **Preload, then PLAY** once.

It is a **work in progress**: the settings are a first guess from one PC, and
every report makes them better. Windows SmartScreen or an antivirus may warn
about it (new, not code-signed, and an emulator rewrites program memory): that
is a false positive, and the release page gives the SHA-256 to check. If you are
not sure, don't use it. The launcher is open source too: 0.2.2 and the emulator
in it are this repository at the tag
[v0.2.2](https://github.com/Wallsy19/scorpion-emu/tree/v0.2.2).

## Next: launcher 0.3.0, on a new engine

The launcher's source in [extras/scorpion-launcher](extras/scorpion-launcher) is
already the next version. It runs our modified build of
[VODKA](https://github.com/skuza-oss/vodka) 0.9.0 by skuza, from the branch
[`scorpion-next`](https://github.com/Wallsy19/scorpion-emu/tree/scorpion-next).
That is not an official VODKA release: please report problems here, not there.
**There is no download yet**, and it has run on one PC so far (RTX 2060 6 GB,
Windows 10).

- **PLAY and Dev launch start the same program.** Dev launch adds a console
  window, numbers on the picture and a fuller log. One preload serves both.
- **One storage folder** holds the emulator, prepared shaders, saves, settings,
  logs and mods. One you already have is found and used as it is, so nothing is
  prepared twice.
- **Mods go where this engine loads them**, and Remove puts back the files a mod
  replaced. Mods of 0.2.2 are not carried over: install those you want again.
- **Saves of 0.2.2 are copied** into a storage folder that has none; the old
  ones stay where they are.
- **F10 is the settings menu in game**, F9 the performance numbers. The F1 menu
  and the Scorpion menu (F4) belong to 0.2.2.
- **Keep 16 GB free** on the storage folder's drive. With less, the engine
  clears its saved textures at the next start and stops adding to them; they
  come back as you play once there is room.

How to build it, and what lies where:
[extras/scorpion-launcher/README.md](extras/scorpion-launcher/README.md).

**The rest of this page describes the release, 0.2.2, and the engine in this
branch.**

## Where it stands: 0.2.2 (2026-12-17)

Boots, menus, the open world and missions are playable (on foot, driving,
gunfights). Sessions of two hours and more in the city close normally: the
longest ran 2 h 30 min, and two others 2 h 20 min and 2 h 11 min. The NVIDIA
driver logs an error now and then in long sessions (one to five in two hours)
and recovers from it with no gap in the frame times.

Real frames a second by how busy the view is. RTX 2060 below, Series S
profile, 1920x1080 output, DLSS Performance (the title renders 960x540), FSR 3
frame generation 2x (shown fps about double), with the memory settings below
listed further down. Average of four sessions up to 2026-12-14, and the range
between them:

| View (draws a frame) | Real fps | Range | Frame time |
| --- | --- | --- | --- |
| Light: country, interiors (under 4,000) | ~17.7 | 15.6-19.8 | ~56 ms |
| Town (4,000-6,000) | ~11.5 | 10.9-12.3 | ~87 ms |
| City (6,000-8,000) | ~10.1 | 9.3-10.8 | ~99 ms |
| Busy city (8,000-10,000) | ~8.9 | 8.5-9.4 | ~112 ms |
| Dense city (10,000-13,000) | ~8.3 | 8.1-8.5 | ~120 ms |

At night, facing the big city, 0.2.0 dropped to about 6.5; 0.2.1 runs it at
about 11 (2026-12-17).

The light views ran with a 20 fps cap (F1, FRAME RATE CAP), so they can go
higher; the cap is off in the play settings since 2026-12-14. The same settings differ by 10-15% from one session to the next with
the route, so a change has to gain more than that, or show it in matched
draw counts, before it counts. The figures come from the emulator's own fps
lines in the play log, grouped by the draw count each line reports. They are
one PC's results, not checked by anyone else.

| Part | Status |
| --- | --- |
| Boot, logos, main menu, loading a save | ✅ |
| Open world and missions: on foot, driving, gunfights | ✅ |
| Saving | ✅ |
| Sound and music | ✅ |
| DLSS upscaling (NVIDIA RTX) | ✅ |
| FSR 3 frame generation 2x (any card) | ✅ |
| Shader preload (one pass, then smooth starts) | ✅ |
| Sessions of 2 h and more | 🟡 most close normally; a few end with the card lost after 2 h or more |
| Card memory in long sessions | 🟡 grows past the budget of a 6 GB card (see Known bugs) |
| Ray tracing (F1, HARDWARE RAY TRACING) | 🟡 runs on the RTX 2060, slow and unfinished |
| Mods and scripts (`.dll`/`.asi`, ViceHook and its Lua scripts, VISE and its Luau scripts, Script Hook VI, proxy DLLs), loaded as on LarpCity and vodka, and mods installed for larp, VODKA or another VIctory build | 🟡 new: not yet tried with every mod ([docs/mods.md](docs/mods.md)) |
| Multiplayer mods that use the game's own network | 🟡 opt-in: Game network in the launcher (`VICTORY_NET=1`) |
| Xbox network sign-in, paid add-ons | ❌ not supported |

### Known bugs

Brought up to date on 2026-12-17, from test runs on the RTX 2060 (6 GB).

**Picture**

- **Light beams through smoke or fog are blocky.** In the nightclub the beams
  break into hard-edged blobs and stay that way. The cause is not found yet.
- **Textures can come in late**: a surface shows its blurry small levels until
  there is room for the full ones, mostly while the card's memory is full. The
  main character's face has done it too.
- **A head can be missing, and strand hair is not drawn.** That is the price of
  a speed setting: `VICTORY_THIN=0` brings both back for about 18% fewer fps.
- **Water is darker and bluer than it should be, and there is no heat haze.**
  Both passes draw wrongly on NVIDIA cards (dark blocks, smearing), so they are
  left out.

**Speed and memory**

- **Busy places are slow**: about 11 real fps in the busy city (Dev launch,
  2026-12-17), held by the emulator's submitting thread rather than the card.
- **Card memory goes over its budget** on a 6 GB card: 0.3-0.7 GB over for most
  of a half-hour city drive, up to 1.5 GB after two hours, and the card has been
  lost late in such sessions. Being over does not slow the frame by itself (see
  "Where a frame goes").
- **RAM**: about 21 GB for the game, about 25 GB with ray tracing. With less
  than 1 GB of RAM free it can freeze for 1-9 seconds.
- **Ray tracing is slow and unfinished**: about 120 ms a frame on an ordinary
  street, and it can still stop for a second or more.
- **Very long sessions can still end.** The card was lost once after 2 h 24 min
  and hung once after 67 minutes, both with test settings that are off now. The
  title itself crashed twice after one to two hours; that cause is open.

**Fixed in 0.2.2**

- Dev launch ran slower than PLAY: since launcher 0.1.8 it timed the card at
  every change of pipeline, about 1,400 times a frame in the city, which cost
  the card about a quarter of its time (a recorded frame: 85 ms against 62).
  It now times one frame in sixteen. PLAY never did this, so it is not
  slower or faster for it; Dev launch's fps lines from 2026-12-15 to 12-17
  were lower than PLAY's.

**Fixed in 0.2.1**

- The night city's slowdown: facing the big city at night about 11 fps (90 ms
  a frame) against 6.5 (147-172 ms), both measured with Dev launch. The lights
  there read their data from memory the card cannot cache; it is copied now.

**Fixed in 0.2.0**

- Squares on windscreens and other glass, and bright daylight blotches on cars
  at night.
- "DRAWS SKIPPED" showing 95 to 2,700 when nothing was missing.

**Older reports we have not seen lately**, and have not gone looking for either.
Tell us if you still get one:

- Textures flashing green, white or black after 30-40 minutes (our latest runs
  were shorter than that).
- Black flicker on the character's arms, or a whole house drawn black.
- A speckled, shiny bed indoors, and white squares on the terrarium's glass.
  Both may have been the reflection fault fixed above.

**If something goes wrong**

- "Device hung" (0x887A0006) a minute or so into the world: try
  `VICTORY_DYNAMIC_SLOTS=262144` and report it. Some things may then not draw
  where a new area streams in fast.
- **Close the game from its own window** (the X, or Alt+F4 with that window in
  front). Closing the console window or using Task Manager loses the shaders it
  compiled in that session.

### Where a frame goes

- **The card is busy for the whole frame** with ray tracing off, and the
  emulator's submitting thread waits for it 20-73 ms of each. So what counts is
  how much work we give the card for the same picture.
- **The night city's lights** (far lamps and the lit windows of far buildings)
  took 38-67 ms of a frame in 0.2.0, about 1 ms now. They read their lamps'
  data many times over, and that data lay in title memory the card read in
  place (`VICTORY_INPLACE`), which it does not cache: every read crossed the
  bus. That memory is copied now.
- **Elsewhere the time is spread thin.** Timed pipeline by pipeline, the 30
  slowest take 20 of 74 ms a frame. Branches in the translated shaders cost at
  most ~5% over their math.
- **Card memory over its budget** costs the frame little by itself: a recorded
  city frame took the same card time within its budget and with 1.2, 2.1 or
  2.8 GB of unused card memory over it (64-69 ms, replay with
  `VICTORY_REPLAY_BALLAST_MB`, 2026-12-17). What it costs is the long sessions
  above.
- **Passes left out on purpose**: with ray tracing off, its structure builder
  and its passes are skipped. They draw nothing on screen and cost no card time.

### What we are working towards

New work goes into the next engine (above); the aims are the same.

1. **No lost card in sessions over two hours**: card memory kept near its
   budget late in a session, by emptying texture blocks that hold only a few
   textures.
2. **20 to 30 real fps in busy places**, by giving the card less work for the
   same picture.
3. **Ray tracing on a 6 GB card**: it runs, but it is slow (see Known bugs).
4. **Resizable BAR on RTX 20 and GTX 16 cards without flashing the BIOS**: works (below).

### Resizable BAR without flashing the BIOS: Scorpion's Rebar

Without Resizable BAR the processor sees only 256 MB of an RTX 2060's memory. The original
way to change that on RTX 20 and GTX 16 cards,
[NvStrapsReBar](https://github.com/terminatorul/NvStrapsReBar), flashes a modified motherboard
BIOS. Ours flashes nothing: a small program on a USB stick opens the full window, then starts
Windows, and a restart without it puts everything back. It works for every game, not only for
this emulator, so it has a repository of its own:

**[Scorpion's Rebar](https://github.com/Wallsy19/scorpions-rebar)** (its own, stricter licence)

What it gives this emulator (RTX 2060 6 GB, Windows 11, two runs on 2026-12-16): bringing the
card's copies up to date took 0.4 ms a frame instead of 2.1 to 2.5, but **the frame rate did not
rise**. Keeping more of the title's memory on the card as well made it slower, because 6 GB are
full already. So you do not need it to play here.

> **Optional, and at your own risk.** Changing firmware settings, using an unsigned boot
> loader or flashing a modified BIOS can leave a PC that does not start.

How the emulator uses the window, and what we measured:
[docs/resizable-bar.md](docs/resizable-bar.md).

### The memory settings

On in every start (`--set NAME=0` turns one off), except the last row, which is
off by default:

| Setting | What it does |
| --- | --- |
| `VICTORY_HEAP_HOOKS=1` | The title's own writes to its descriptor heaps note which slots they changed, so the emulator reads only those. Built for this one version of the title; on any other it turns itself off. With it the card waited 7.5 ms a frame for the emulator, against 12.4 |
| `VICTORY_CARD_WINDOWS_MB=0` | The default on cards under 8 GB: no copies of title memory kept on the card for descriptor windows: the card stays within 0.5 GB of its budget and takes 9.1-9.5 ms per 1,000 draws, against 10.6-11.4 |
| `VICTORY_SWEEP_HOST_WRITTEN=1` | Copies the card wrote that the title streamed out are let go after 120 s unused. Without it one test's card memory grew to 8.4 GB and a command list failed after 2 hours |
| `VICTORY_SWEEP_BOUNDED=1` | Slot eviction and the texture sweep look at most 8,192 textures a pass, so each pass stays short |
| `VICTORY_SLOT_EVICT=1`, `VICTORY_SAMPLED_EVICT=1` | Textures no slot shows any more are let go. On older builds they turned grass white and made foliage flicker; tell us if you see that |
| `VICTORY_RESIDENCY_PRIORITY=1` | Title render targets idle for 60 s get a low residency priority, so the driver moves them out first |
| `VICTORY_POOL_BEST_FIT=1` | A texture goes in the smallest free range of its block that holds it |
| `VICTORY_COMPACT_SPARSE=1` | While the card is over budget, idle textures of blocks under half full are let go, so whole blocks empty |
| `VICTORY_OVERDRAWN_TARGETS=1`, `VICTORY_IDLE_TARGETS_MS=60000` | Render-target copies another target has since drawn over, and (while the card is over its budget) ones unused for 60 s that no slot shows, are let go. They free little: the title cycles through its targets within minutes |
| `VICTORY_FAULT_AHEAD=16` | A write into protected title memory that fills it in order opens up to 16 blocks ahead in one call |
| `VICTORY_UI_HALF=1` | The title's 4K menu and HUD targets are made 1920x1080, for an output of 1080 lines or fewer: less card memory, no change seen on screen |
| `VICTORY_LEGACY_MUL=ieee` | The console's legacy multiply as a plain multiply, the cheapest form. Changing it needs a new shader preload |
| `VICTORY_UNIFORM_LOADS=1` | A buffer load all lanes make from one address needs no exchange between the two halves of a 64-lane wave. Changing it needs a new shader preload |

## Testers wanted

**We need testers. Any and all help is welcome**: other cards (above all
other NVIDIA cards with 6-12 GB), other CPUs, longer sessions, and reports of
what draws wrong where. Open an issue with your card, CPU, RAM, the scene, the
fps line from the top-left corner and the F1 "WHAT LIMITS FPS" box, and the
log from `logs\` if something broke. Questions and ideas are welcome in
[Discussions](https://github.com/Wallsy19/scorpion-emu/discussions).

With the Scorpion AIO Launcher, start the game with **Dev launch**, then press
**Report a problem**: it fills all of this in for you. (PLAY keeps no debug log.)

## Scorpion menu (F4)

A mod menu for single player, built into the Scorpion AIO Launcher with an
on/off switch. F4 opens it; the arrow keys move, Enter picks, Backspace goes
back. It calls the title's own functions on its script thread.

Each heading below is a page of the menu, laid out as it is in game; click
one to open it. A row marked ⚠️ has a known bug. Found another? Please
[open an issue](https://github.com/Wallsy19/scorpion-emu/issues) with what
you did and what happened.

<details>
<summary><b>Main menu</b></summary>

| Option | What it does |
| --- | --- |
| Daylight for Tests | Noon, sunny, the clock stopped |
| Teleport to Waypoint | Takes you, and the vehicle you're in, to the waypoint; loads the area and waits up to 25 s for the ground, else brings you back |
| Player, Vehicles, Current Vehicle, Weapons, World, Teleport | The pages below |
| Natives (test) | Functions being tried out, read from `native-ask.txt` in the home folder |
| Settings | Menu side (left or right) and menu size |

</details>

<details>
<summary><b>Player</b></summary>

| Option | What it does |
| --- | --- |
| Unlock All Cheats | Every cheat code works without its unlock; nothing is written to your save |
| Clothing | A page of its own: see **Player → Clothing** below |
| God Mode | Nothing hurts you, while on |
| Heal / Full Heal | Health to 200 / to your maximum |
| Keep Health Full | Tops your health up every second, while on |
| Never Wanted | Police ignore you and no stars, while on |
| Clear Wanted Level | Clears it once |
| Wanted Level: 1-5 Stars | Left/Right pick the stars, Enter raises your wanted level to them |
| Add $10,000 / $100,000 / $1,000,000 / $10,000,000 | ⚠️ The game keeps at most $20,000 in the wallet |
| Infinite Stamina | Sprint and swim without tiring, while on |
| No Ragdoll | You stay on your feet when hit, while on |
| Fast Run / Move Faster | Sprint half again as fast / walk, run and climb half again as fast, while on |
| Bulletproof, Fireproof, Explosion-proof, No Fall Damage | Each its own protection, while on |
| All Damage Proofs | Every protection at once, while on |
| Cannot Be Damaged | Nothing can damage you, while on |
| Only You Can Hurt You | Only your own actions damage you, while on |
| No Critical Hits | Headshots do only normal damage to you, while on |
| Clean Up | Washes off blood and dries you |
| Invisible / See-through | Hides your character / shows it at 40%, while on |
| Everyone Ignores You | People and police take no notice of you, while on |
| Freeze Position | Holds you where you stand, while on |
| No Gravity / No Gravity (Body) | You float instead of falling, while on |
| No Collision | You pass through walls and objects, while on; you may fall through the ground |
| Unlimited Breath / Unlimited Swim Time | Stay under or in the water as long as you like, while on |
| Put Out Fire / No Sweat | Puts out fire on you / dries the sweat off |
| Perfect Accuracy | Your accuracy to 100 |
| Jump / Launch Upwards | Makes you jump / throws you into the air |
| Suicide | Health to 0 |

<details>
<summary>Player → Clothing</summary>

| Option | What it does |
| --- | --- |
| Load Clothing List | Reads every outfit and item the game has for the character you play into `clothing.tsv`; again after switching character |
| Take Off | Takes off what you last put on here |
| One page per category | Outfits and items by category; Enter puts one on, typing letters searches |

</details>
</details>

<details>
<summary><b>Vehicles</b></summary>

| Option | What it does |
| --- | --- |
| A page per class (Super, Sports, Muscle, SUVs, Boats ...) | From an optional `class` column in `vehicles.tsv`; without it every vehicle is under Other |
| Any vehicle | Enter spawns it; typing letters searches every class |

⚠️ Spawning needs your own `vehicles.tsv` (`VICTORY_SCRIPT_VEHICLE=0` turns it off), and a
spawned vehicle stays still until you touch it.

</details>

<details>
<summary><b>Current Vehicle</b></summary>

| Option | What it does |
| --- | --- |
| Warp Into Last Vehicle | Puts you in the driver's seat of the last vehicle you were in, wherever it is |
| Repair & Clean / Auto Repair | Fixes and cleans it / every second, while on |
| Fix Body and Dents, Wash, Always Clean | Mends the body / takes off the dirt / keeps it clean |
| Flip Upright | Back on its wheels |
| Boost | Shoots it forward at about 180 km/h |
| More Power / Top Speed +50% | Half again the top speed (and pull), while on |
| Invincible Vehicle / Strong Body | No damage, tyres and wheels hold / less damage, while on |
| Bulletproof Tyres / No Visible Damage | Tyres can't burst / no dents or scrapes, while on |
| Stay On Bike | Crashes don't throw you off, while on |
| Put Out Fire, Stop Dead | Puts out fire on it / stops it at once |
| Engine: On / Off | Starts or stops the engine at once |
| Lights: Normal / Off / On, Full Beam, Interior Light, Bright Headlights | The lights as named; Bright Headlights are five times brighter |
| Hazards: On / Off | Both turn signals |
| Lock / Unlock Doors, Open / Close All Doors, Break Off Doors | The doors, bonnet and boot |
| Fix Tyres | Mends every tyre |
| Handbrake, Burnout, Alarm | Each while on |
| Invisible Vehicle | Hides it, while on; turn it off before getting out |
| Low Gravity Vehicle | Floats off jumps, while on |
| Mark as Owned | Counts as yours, not stolen |
| Next Radio Station | Skips to the next station |
| Explode / Launch Upwards | Blows it up, you with it / throws it into the air |

</details>

<details>
<summary><b>Weapons</b></summary>

| Option | What it does |
| --- | --- |
| Infinite Ammo | No reloading, and ammo never runs out, while on |
| Give All Weapons | Every weapon, 9,999 rounds each; lifts the carry limits first |
| Unlimited Carry | Carry any number of weapons of each kind, while on |
| Weak Enemy Melee | Everyone else's punches and melee weapons do a tenth of their damage, while on |
| Weapon Spawner, Explosive Ammo | Coming |

</details>

<details>
<summary><b>World</b></summary>

| Option | What it does |
| --- | --- |
| Daylight for Tests | Noon, sunny, the clock stopped |
| Hour | Left/Right move the clock an hour and set it |
| Time: Morning, Noon, Evening, Night | 08:00, 12:00, 19:00, 00:00 |
| Clock +15 Minutes / +1 Hour / -1 Hour | Moves the clock |
| Clock: Match This PC | The game's clock to your PC's time |
| Freeze Time | Pauses or resumes the clock |
| Weather: Sunny, Fog, Overcast, Thunderstorm, Hurricane | Sets that weather |
| Weather: Random / Clear Override / Clear All | Lets the game pick / clears the overrides so the game's own weather comes back |
| Heavy Rain, Wind: Calm, Wind: Strong | Each while on |
| Lightning Flash | A flash of lightning |
| More Weather (unnamed) | A page of nine more weather types the game's scripts use; their names are not known yet |
| Gravity: Low / Very Low / Off / Normal | For everything |
| Density | People and cars: 100% (the game's own), 50%, 25% or none |
| People, Scenario People, Traffic, Random Cars, Parked Cars | Each on its own: 100%, 50%, 25% or none |
| No Random Cops, No Trains, No Boats | None made at random, while on |
| No Traffic | ⚠️ May leave traffic as it is: Density is the dependable way |
| Slow Motion | The game at 0.3 speed, while on |
| Game Speed: 25% / 50% / 75% / Normal | Sets the game's speed once; the game may set its own again |
| Clear Area | Removes traffic and people within 60 m, a few at a time |
| Skip Cutscene | Skips the cutscene, once the game allows it |
| Everyone Flees | People run from you, while on |
| Stop Camera Shake, Clear Screen Effects | Ends shaking / screen effects and the colour filter |
| Colour Filter: Off / Full | The current colour filter at strength 0 or 1 |
| Put Out Fires Nearby | Every fire within 50 m |
| Explosion Ahead | An explosion 10 m in front of you |

</details>

<details>
<summary><b>Teleport</b></summary>

| Option | What it does |
| --- | --- |
| Remove Waypoint | Takes the waypoint off the map |
| Step Forward / Up / Down | 5 m, with the vehicle you're in |
| Forward 50 m / Up 20 m | Further steps |
| Undo Last Teleport | Back to where the last teleport, step or trip started; again to go forward |
| Save Position 1-3 / Go To Position 1-3 | Remember where you are until the game closes, and go back there |
| To Safehouse | Coming |

</details>

<details>
<summary><b>Achievements (F6)</b></summary>

Built into the emulator, not the menu. Your achievement progress is kept on
your own PC, in an `achievements` folder beside your save data. F6
shows the list, page by page, and a pop-up slides in at the bottom right when
one unlocks. Names and descriptions come from an optional `names.tsv` (id,
name, description) in that folder; none are shipped, so everyone starts with an
empty list. Nothing is sent online.

</details>

<details>
<summary><b>Files it reads, and building it</b></summary>

The menu reads `vehicles.tsv`, `vehicles.json` and `cheat-unlocks.txt` from
the home folder if they are there. None of them is shipped: bring your own.
How the script calls work and their limits:
[docs/script-calls.md](docs/script-calls.md). Options that use fixed places
in the title's code check the bytes there first, and turn off on any other
version of the title.

It is a DLL of its own in `extras/scorpion-menu`. victory runs exactly as
before without it; with `scorpion-menu.dll` beside `victory.exe` it loads at
start (`VICTORY_MENU_PLUGIN=0` turns it off). It has its own lockfile, so
building it never touches the shader cache:

    cd extras\scorpion-menu
    cargo build --release
    copy target\release\scorpion_menu.dll ..\..\target\release\scorpion-menu.dll

</details>

## Mods and scripts

Mods made for LarpCity, vodka and VIctory load here the same way: put a
mod's `.dll` or `.asi` files in a `mods` folder (the launcher's **Open
mods folder** opens `%LOCALAPPDATA%\victory\mods`, where ViceHook's and
Kerosene's installers put them). Scripts run on their script hooks:
ViceHook's `.asi` and Lua scripts, VISE's Luau scripts, Script Hook VI.
Mods you already installed for larp, VODKA or another VIctory build load
here too, where they are: the launcher finds those emulators on your PC.
Files in `mods\game` replace the game's own. The launcher's **Mods** and
**Scripts** sections list the community's work from
[PortWatch](https://portwatch-vi.xyz/mods/), with each one's authors, its
PortWatch page and its source. Where everything goes, and the exports a mod
can use: [docs/mods.md](docs/mods.md). Only install mods you trust.

## What your card runs

| Card | Upscaling | Frame generation |
| --- | --- | --- |
| RTX 20 and RTX 30 (tested: RTX 2060) | DLSS | AMD FSR 3, 2x at most |
| RTX 40 and RTX 50 | DLSS | DLSS frame generation (more than 2x on RTX 50) |
| GTX 16 (GTX 1650, 1660; not tested here) | the title's own | AMD FSR 3, 2x, Series S profile only |
| GTX 10 and older | cannot run the game: no mesh shaders | |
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
only when the shader translator or a shader setting changes: a build that
leaves them alone (fixes to input, audio or the menus) starts straight away.
The translator and three shader settings changed on 2026-12-16, so a build
from before 0.2.0 needs one preload after updating.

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
| DLSS Ultra Performance (F1) | About 5% more real fps on the RTX 2060 (three sessions each) | A softer picture: the title renders 640x360 for a 1080p output |
| DLSS frame generation (RTX 40 and 50; F1, FRAME GEN TYPE) | Smoother than FSR 3, more than 2x on RTX 50 | Not available on RTX 20 and 30 |
| Intel's XeSS frame generation in place of FSR 3 (`VICTORY_XESS_FG=2` with `VICTORY_FSR_FRAMEGEN=1`; `VICTORY_XESS_DIR` names the folder with Intel's `libxess_fg.dll` and `libxell.dll`) | Another 2x frame generator (3x and 4x on Intel Arc only); FSR 3 runs if Intel's files do not load | Works here at 2x, with ~0.1 ms of latency wait, but looked no better than FSR 3 on the RTX 2060 |
| Series X profile (F1, CONSOLE) | Higher internal resolution | Needs more card memory; slower than Series S on 6 GB |
| Ray tracing (F1, HARDWARE RAY TRACING, then restart) | Ray-traced light and reflections on the card's own ray tracing cores | Slow and unfinished; its shaders are translated first, and it takes about 4 GB more RAM |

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

On top of VIctory-NVIDIA (merged up to 2026-12-01), measured on the PC below.

| Change | What it does |
| --- | --- |
| **No white textures on 6 GB cards** | Upstream keeps 512 MB of the card's budget free of texture copies (`VICTORY_TEXTURE_KEEP_FREE_MB`). On a 6 GB card the rest of the card's memory already fills the budget less that reserve, so every new texture was refused: ground, foliage and skin drew white. This fork sets it to 0 |
| **No green lights at night** | Headlights, tail lights, light bars and their glare drew neon green on the build of 2026-12-12. The cause was a new rounding of reciprocals in the shader translator (`VICTORY_RCP_NEAREST`), now used in the reflection programs only |
| **Clean reflections on cars and glass** | The pass that gives a reflection the sky's light where nothing on screen answers it runs again with ray tracing off. Left out since late November, it let old reflections stay: squares on windscreens, and daylight blotches on cars at night (`VICTORY_RAYMISS_KEEP=0` leaves it out again) |
| **Texel lookups as before** | The title's texel lookup (XG `GetTexelCoordinate`) is refused again for XOR-swizzled textures, as before upstream PR #2468, from which skin turned patchy in a bisect (`VICTORY_XG_XOR_COORDINATES=1` answers them) |
| **No game-ending texture copies** | Copies Direct3D 12 would refuse are made a way it allows, or left out: into or out of a texture held without its largest levels, between two families of compressed formats, and resolves the card cannot do. Each had ended sessions after an hour or two ("a host command list did not close"). If a list still fails, the crash record names its last copies |
| **Crashes end at once** | When nothing handles a crash, the game ends as soon as the title's own crash handler has written its dump (which now keeps the title's data). Before, Windows began a full dump of the 26 GB process and nearly froze the PC (`VICTORY_SYSTEM_CRASH_REPORT=1` gives Windows its handling back) |
| **A race in the title closed** | One of the title's own slot allocations now runs under its allocator's lock, which closes a race that can hang or crash it (`VICTORY_SLOT_LOCK=0` turns it off) |
| **NVIDIA root constants** | Translated shaders read root constants past the NVIDIA driver's stale copy (`VICTORY_USER_ZERO`), and mesh programs declare their own output counts instead of the largest (`VICTORY_MESH_EXACT`). Both on |
| **No stalls** | Two ports from other forks (a weak-reference buffer sweep and a tier-by-tier buffer lookup) caused 0.4-11 s stalls. Both reverted: 7 stalls at the spawn -> 0 |
| **No lost card in long sessions** | Objects the emulator lets go are dropped 64 submissions after their last use on every PC (`VICTORY_BURY_LAG`); it was 16 on PCs with 32 GB of RAM or less. Command lists that have run keep the shorter delay (`VICTORY_LIST_LAG`), so memory stays near where it was. On the PC below: the card lost for good after 37 minutes at 16, a 91-minute drive with one error the driver recovered from at 64 |
| **Faster in the city** | Barriers narrowed to the resource and subresource they guard (`VICTORY_NARROW_BARRIERS`, VIctory-NVIDIA's switch, on in play here): 10.7 real fps against 8.4 on a city drive |
| **Card memory closer to its budget** | Small textures in 4 KiB pieces again (`VICTORY_POOL_SMALL`: 4.98 GB in use of a 5.03 GB budget instead of ~5.9), and windows the card refuses for its budget placed in its texture blocks' free ranges (`VICTORY_HOLE_BUFFERS`, this fork's: the card 60-100 ms a frame near the city instead of 269) |
| **No stalls in the memory sweep** | The once-a-second memory sweep no longer waits for locks other threads hold; it passes them over until the next sweep (`VICTORY_SWEEP_WAIT=1` waits). One sweep had held the game 2.6 s and the title's own watchdog ended it; since then the longest took 0.45 s. Sweeps of 250 ms and more name their slow steps in the log |
| **Fewer long stalls** | The address-space walk every 5 s is off (`VICTORY_PROCESS_MEMORY=0`: 23 minutes with no stall over 1 s and 11.9 real fps, against stalls of 1-3.4 s and 9.8 fps), and no new texture staging buffer is made under 1.5 GB of free RAM (`VICTORY_STAGING_RAM_RESERVE_MB`) |
| **Less lock waiting** | Binds that ask about the same heap table again skip the command list's lock (`VICTORY_HEAP_TABLES_KEPT=0` turns it off), and threads that only look at what the queues hold no longer wait behind each other (`VICTORY_RELEASE_SOON=0`) |
| **Audio off the title's threads** | DSP convolution and Opus decoding run on threads of their own (`VICTORY_DSP_ASYNC`, `VICTORY_APU_ASYNC`, on) |
| **Built for AVX2** | Windows builds target x86-64-v3 (AVX2, FMA, BMI1/2); the title needs AVX2 anyway |
| **Memory work** | The heap hooks, sweeps, eviction limits, residency priority, best fit, compaction and target let-go under "The memory settings", on by default |
| **Frame generation stays on** | FSR 3 frame generation used to switch off whenever a frame came late; it now allows two late frames first (`VICTORY_FG_PREPARE_GRACE`, from the idea of upstream PR #3863) |
| **A second frame generator** | Intel's XeSS frame generation can run in place of FSR 3 (`VICTORY_XESS_FG`, off; see "On a faster PC") |
| **Faster at the spawn** | `VICTORY_GUARD_HOT=50` and `VICTORY_AHEAD_GAP_KB=65536`: 7.9 -> 8.6 real fps. The launcher sets them; `PLAY_SCORPION.cmd` does not yet |
| **~25 ms a frame faster in busy views** | `VICTORY_CARD_BUFFERS_MIN_KB=64`: title buffers under 1 MB are compared on the card instead of copied and compared on the CPU (120 -> 95 ms a frame at the same draw count) |
| **Fewer memory-protection calls** | Neighbouring write-guarded blocks of title memory are opened in one call (`VICTORY_UNGUARD_RUNS`, on unless `0`) |
| **Cheaper translated shaders** | Cheaper forms of the console's legacy multiply and four-dword loads, and a wave64 ballot loop that now translates on 32-lane cards. Since 2026-12-16 also the card's own minimum, maximum and clamp (`VICTORY_RDNA_FLOAT=15`) and mesh programs that write only what their pixel program reads (`VICTORY_MESH_LINK=all`): about 8% less card time on one captured frame with the same picture, but only 8.4 real fps against 8.2 in busy places |
| **Clean sound with frame generation** | The audio decoder runs in Windows' "Pro Audio" class at the highest priority (`VICTORY_AUDIO_PRIORITY=0` turns this off) |
| **Sharper picture, no cost** | Output at the display's size instead of 1920x1080 stretched (the title renders 960x540 either way) |
| **No shader preload after every rebuild** | The first-start preload is keyed by the translator's fingerprint, so a rebuild that leaves the translator alone starts in seconds. `VICTORY_PRELOAD_QUICK=1` warms only the pipelines earlier sessions used |
| **Memory report by kind** | Every 5 s the log splits the card's memory into texture blocks, title buffers and windows, and says what holds the title targets' copies |
| **Scorpion menu (F4)** | The optional mod menu above, and the title's script calls behind it |
| **Pad macros** | Button sequences on the stand-in pad from a `pad-macro.txt` in the home folder (`hold <buttons>` / `release` lines) |

**Tried and left out** (no gain, or a worse picture). Each is still a
switch, off:

- `VICTORY_RCP_NEAREST=1` (reciprocals rounded to the nearest float where a
  rounding reads them) in every program: lights green at night (above). It is
  on for the reflection programs alone.
- `VICTORY_SHADER_OPT=447` (wide pass off): bodies flicker black and white.
- `VICTORY_ALIAS_TARGETS=1` (render targets share card memory as the
  console's do): about 0.3 GB less card memory, but the fps gain did not hold
  up in a second session, and that session lost the card after 2 h 24 min.
- `VICTORY_COMPACT_MOVE=1` (live textures moved out of nearly empty texture
  blocks): no gain shown, and its session hung the card after 67 minutes.
- `VICTORY_WIDE_NESTED=1` (big copies split across threads inside a split
  refresh): refreshes 3-10 ms longer.
- `VICTORY_GUARD_HOT_FRAMES`: at low frame rates it spirals, up to 250 ms
  frames.
- `VICTORY_SUBMIT_SPLIT=1` (sending on a thread of its own): no gain.
- `VICTORY_FSR_ASYNC=1` (FSR 3 on the async compute queue): now stable (the
  title's scene is handed over as a copy), but no gain.
- A leaner translation of the console's lane masks: branches cost at most ~5%,
  measured on the card.
- Writing title memory straight into card memory, with an 8 GB Resizable BAR window on
  an RTX 2060: no gain with `VICTORY_SEND_BAR=1`, 21-27% slower in busy places with
  `VICTORY_WINDOWS_BAR_MB=1024` on top
  ([docs/resizable-bar.md](docs/resizable-bar.md)).
- `VICTORY_SEND_CHANGED=1` (~110 ms a frame slower, 8 -> 4 fps) and
  `VICTORY_PORT_CONSTANTS=1` (13.6 ms slower): both stopped the neon green
  vehicles of older builds, which no longer show in play on the current build.
- `VICTORY_INPLACE=1` / `VICTORY_INPLACE_VIEW=1` (title memory read by the card
  where it lies instead of copied), on by default until 2026-12-17: the card
  does not cache memory read that way, and the city's lights by night read
  their lamps' data ~50 times each. Off, the big city by night takes 90 ms a
  frame against 147-172, with no extra work for the CPU. `VICTORY_INPLACE=3`
  (buffers too): 8.1 fps against 8.6.
- `VICTORY_LIST_PRIORITY=-1`: 7.4 fps against 7.9.
- `VICTORY_EXACT_MERGE=pc`: right colours, 53 ms a frame slower (kept as a
  diagnostic switch).
- Leaving out the slowest compute shader: within noise.

## The PC it is measured on

| Part | What |
| --- | --- |
| CPU | AMD Ryzen 5 5600X (6 cores, 12 threads), Windows power plan High performance |
| GPU | NVIDIA GeForce RTX 2060, 6 GB; repasted, overclocked +100 core, +215 memory |
| RAM | 32 GB DDR4-2666 (2x16 GB) |
| OS | Windows 10 (19045), D3D12 Agility SDK 1.614.1, NVIDIA driver 610.47 |
| Display | 2560x1440 |

## How it works

The design is VIctory's, kept by VIctory-NVIDIA and this fork. Xbox Series
titles are x86-64 code for a Zen 2 CPU, so nothing is recompiled for the CPU:
the title runs natively, and what the emulator supplies is the console's
platform around it.

| Part | Crate | What it does |
| --- | --- | --- |
| PE loader | `victory-loader`, `victory-pe` | Loads the title's PE32+ image as a module: Windows maps it, applies its relocations, sets up its static TLS and unwind tables; the loader then resolves its imports itself and starts it |
| System APIs (HLE) | `victory-hle` | High-level emulation of the console-only DLLs the title imports (`xgameruntime.dll` for the GDK, `xmem.dll`, `d3d12_xs.dll`), with Windows API sets passed through where console and PC agree |
| Graphics | `victory-gpu` | D3D12.X on PC D3D12: command lists, descriptor heaps, root signatures, resources and fences, residency within the card's budget, DLSS and FSR 3 |
| Shader translator | `victory-shader` | Reads the console's DXBC containers, translates their RDNA 2 (GFX10.3) code to DXIL for the PC's driver, and keeps a pipeline cache and preload |
| Formats | `victory-formats` | The console GPU's texture tiling and swizzle modes (detiled on the PC), and a BCPack decoder for the packed texture streams the console's DirectStorage hardware unpacks |

`cargo test` runs about 2,800 unit tests across these crates (translator,
GPU layer, system APIs, loader, formats); many of the GPU and shader tests run
on the card itself.

## How it was put together

By measuring rather than guessing:

1. **Started from VIctory-NVIDIA**, the fastest and best-looking build on this
   card, and later merged its newest changes in.
2. **Found where the time goes**: GPU timing per command and per pipeline, a
   frame timeline, CPU profiles of the emulator's threads, and PresentMon for
   presents.
3. **Tested each idea in play**, by fps at matched draw counts and card time
   per 1,000 draws, or with the emulator's A/B tester that switches settings
   on and off within one session. Only what measured better was kept.
4. **Long drives for stability**: the play log, the card's memory lines and
   Windows' event log for the driver's errors, over one to two and a half
   hours in the city.
5. **Picture bugs one setting at a time**: the green lights were found by
   turning off one of the new shader changes per session.
6. **Read other forks' changes** and ported what fits a 6 GB card, rewritten
   for this tree.

## Credits

Built on [VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA),
itself built on [foxhound](https://github.com/readmet3xt-lab/foxhound) and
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

The next version's engine is a modified [VODKA](https://github.com/skuza-oss/vodka)
0.9.0 by skuza (GPL-3.0-or-later), itself a fork of `larp`; its credits are kept
in the branch `scorpion-next`.

## License

GPL-3.0-or-later, as VIctory-NVIDIA and the projects it is built on. This is
a modified version of VIctory-NVIDIA, changed in November and December 2026
as "What this fork changes" describes; the commit history has every change.
See [LICENSE](LICENSE); the one file it does not cover is named in
[docs/asset-policy.md](docs/asset-policy.md). The copyright notices of the
original authors are kept in the source. The complete source of this version
is this repository.
