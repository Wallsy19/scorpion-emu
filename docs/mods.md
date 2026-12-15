# Mods and scripts

Scorpion EMU loads mods and script hooks the way the other ports do, so a
mod made for LarpCity, vodka or VIctory runs here without changes, and mods
you already installed for larp, VODKA or another VIctory build load here
too. Whether a given mod works still depends on the mod: report one that
doesn't by [opening an issue](https://github.com/Wallsy19/scorpion-emu/issues).

The Scorpion AIO Launcher has a **Mods** section and a **Scripts and script
hooks** section listing the community's work, with each one's authors, its
[PortWatch](https://portwatch-vi.xyz/mods/) page and its source. The lists
are PortWatch's. Mods that unlock paid editions or add-on packs are not
listed.

A mod is its authors' code running in the game's process with your rights.
Only install mods you trust, from their own pages.

## Where mods go

| Kind | Where |
| --- | --- |
| `.dll` and `.asi` mods (trainers, menus, multiplayer clients) | a `mods` folder (below) |
| ViceHook plugins (`.asi`) | the `mods` folder holding `ViceHook.dll`: ViceHook loads them itself |
| Script Hook VI | `shvi_core.dll` in a `mods` folder, or named in `VICTORY_LOAD_DLLS` |
| VISE | its `xinput1_4.dll` and `vise_core.dll` beside `victory.exe`, or beside another emulator (below) |
| Proxy DLLs (`winmm.dll`, `xinput1_4.dll`, `dxgi.dll`, ASI loaders) | beside `victory.exe` |
| Files that replace the game's own | `mods\game\`, at the same path as in the game's folder |

Our `mods` folders, searched in this order (a file name found in an earlier
one is not loaded again):

1. the folders `VICTORY_MODS_DIR` names (`;`-separated; `LARP_MODS_DIR` is
   read too)
2. `mods` beside `victory.exe`
3. `VICTORY_HOME\mods`, when `VICTORY_HOME` is set
4. `%LOCALAPPDATA%\victory\mods`: where ViceHook's and Kerosene's
   installers put VIctory's mods, and what the launcher's **Open mods
   folder** opens

`VICTORY_NO_MODS=1` (or `LARP_NO_MODS=1`) starts the game without any of
them.

## Scripts

Scripts run on a script hook, which finds the game by itself:

- **ViceHook**: `ViceHook.dll` and its `.asi` scripts in a `mods` folder;
  its Lua scripts in `mods\scripts\<name>`. Its `install.bat` finds
  `%LOCALAPPDATA%\victory\mods` by itself. ViceMenu opens with F4, as our
  mod menu does: if both open, turn ours off (the launcher's **Mod menu**
  setting).
- **VISE**: its files beside `victory.exe` (Luau scripts in its `scripts`
  folder, plugins in `plugins`), or left beside larp or VODKA (below).
- **Audacity's mod loader** (`a6modloader.dll`, which runs on ViceHook), the
  **modding SDK**'s runtime, and other `.dll`/`.asi` script mods: a `mods`
  folder.
- **Script Hook VI**: `shvi_core.dll` named in `VICTORY_LOAD_DLLS`.

## Mods installed for other emulators

`VICTORY_MODS_FROM` names other emulators, by their exe or folder,
`;`-separated. The launcher fills it in: it finds larp, VODKA and other
VIctory builds on the PC, and uses each one with mods in it unless you
untick it under **Mods you installed for other emulators**. Their mods load
in ours where they are, with nothing copied, by each emulator's own rules:

| Emulator | Its mods folders |
| --- | --- |
| larp and its builds (`larp*.exe`) | `mods` beside `larp.exe`, `mods` beside its `bin` folder, `%LOCALAPPDATA%\larp\mods` |
| VODKA | `mods` beside `vodka.exe`, `%LOCALAPPDATA%\VODKA\mods` |
| another VIctory build | `mods` beside its `victory.exe` |

They come after our own folders, so a mod of the same name in ours wins.
VISE installed beside one of them loads from there, unless VISE is beside
our `victory.exe` already; it keeps its plugins, scripts and log in its own
folder. A mod made to run on one emulator only may not run here.

## Multiplayer mods

The game itself stays offline unless you turn its network on: **Game
network** in the launcher's settings, or `VICTORY_NET=1`. Only multiplayer
mods that use the game's own connection need it (Kerosene's, for one); mods
that open their own connection work without it. The Xbox network, sign-in
and paid add-ons are not supported.

## For mod makers

Mods are loaded with `LoadLibraryExW` before the title is mapped, from their
own folder (their own DLLs are found beside them). The mapped title keeps
its own headers (size, time stamp, debug record, exports), so a hook that
finds the game by them, as ViceHook, VISE and the modding SDK do, finds it
here. Once the title is mapped and bound, and before any of its code runs,
each loaded mod, and each DLL `VICTORY_LOAD_DLLS` names (`;`-separated,
`LARP_LOAD_DLLS` read too), is called through these optional exports:

```c
// The VIctory host ABI, version 1 (as ScriptHook VI's host_info.h has it).
typedef struct VictoryTitleInfo {
    uint32_t struct_size;   // 32
    uint32_t version;       // 1
    void*    image_base;    // where the title is mapped
    uint64_t image_size;
    const wchar_t* exe_path; // the title's executable; valid for the whole run
} VictoryTitleInfo;
int victory_on_title_mapped(const VictoryTitleInfo* info); // 0: accepted

// As VIctory-MA has them.
void VictoryModOnGameReady(size_t image_base, size_t image_size, const char* blake3_hex);
uint32_t VictoryModInputCapture(void); // non-zero: your menu has the keyboard and mouse
```

`VictoryModInputCapture` is asked whenever the title reads its input; while
it returns non-zero the title gets no keyboard or mouse buttons, as when one
of our own menus is open.

The supported build is the one the README names (BLAKE3 `b99f876b…`);
offsets taken from LarpCity or vodka for that build apply here too.

## Credits

The loading rules follow LarpCity's and vodka's `mods` loader (the folder
rule, ViceHook), ReVIctory's and larp's VIctory host ABI, and VIctory-MA's
exports; the code here is written anew. Where scripts go follows ViceHook's
and VISE's own install notes. The mod and script hook lists are
[PortWatch](https://portwatch-vi.xyz/mods/)'s.
