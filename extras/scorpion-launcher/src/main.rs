//! Scorpion AIO Launcher (WIP): checks the PC, picks settings for it, finds the game,
//! fetches what the emulator needs and starts it. Source in extras/scorpion-launcher of the emulator repository (GPL-3.0-or-later).
#![windows_subsystem = "windows"]

mod install;
mod mods;
mod preload;
mod report;
mod specs;
mod uninstall;
mod update;

use eframe::egui::{self, Color32, RichText};
use specs::{GpuKind, Specs};
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const GAME_EXE: &str = "game_scarlett_master.exe";
const EMU_EXE: &str = "victory.exe";
const NO_WINDOW: u32 = 0x0800_0000;
const NEW_CONSOLE: u32 = 0x0000_0010;
const REPO: &str = "https://github.com/Wallsy19/scorpion-emu";
const HUB: &str = "https://git.gtahub.st/Wallsy24/scorpion-emu";
const KOFI: &str = "https://ko-fi.com/wallsy24";
/// Ko-fi's own red, for its button.
const KOFI_RED: Color32 = Color32::from_rgb(255, 94, 91);

/// Opens `url` in the default browser (as the report's link is opened).
fn open_link(url: &str) {
    let _ = Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]).spawn();
}
/// The emulator (Scorpion EMU, GPL-3.0, source at REPO), carried inside this exe.
static EMULATOR: &[u8] = include_bytes!("../emulator/victory.exe");
/// The same emulator as its debug build (`--features diagnostics`), for Dev launch. Unpacked beside
/// the other, so both use the same mods, Direct3D files and preloaded shaders.
static EMULATOR_DEV: &[u8] = include_bytes!("../emulator/victory-dev.exe");
const DEV_EXE: &str = "victory-dev.exe";
/// The mod menu (F4 in game), loaded by the emulator from beside it or `VICTORY_MENU_PLUGIN`.
static MOD_MENU: &[u8] = include_bytes!("../emulator/scorpion-menu.dll");
const MENU_DLL: &str = "scorpion-menu.dll";
/// What this version brings, shown under "What's new" (open the first time it starts).
const NEWS: [&str; 4] = [
    "0.2.2: Dev launch runs as fast as PLAY now (it timed the graphics card at every step, which cost about a quarter of its time). From 0.2.1: the night city about twice as fast.",
    "No new preload: the shaders are the same as in 0.2.0.",
    "From 0.2.0: reflections without squares or daylight blotches, and Ray tracing under Settings (RTX cards; slow and unfinished, off unless you turn it on).",
    "Questions or ideas? The project has Discussions on GitHub. Something wrong in the game? Start it with Dev launch, then press Report a problem.",
];

/// Writes `bytes` to `file` unless it holds them already.
fn unpack(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let same = std::fs::metadata(file).is_ok_and(|m| m.len() == bytes.len() as u64) && std::fs::read(file).is_ok_and(|b| b == bytes);
    if !same {
        let part = file.with_extension("part");
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, file)?;
    }
    Ok(())
}

/// Puts the carried debug build beside the emulator (`emulator`). Returns its path.
fn unpack_dev(emulator: &Path) -> std::io::Result<PathBuf> {
    let exe = emulator.with_file_name(DEV_EXE);
    unpack(&exe, EMULATOR_DEV)?;
    Ok(exe)
}

/// Puts the carried emulator where it runs from (again if it changed). Returns its path.
fn unpack_emulator() -> std::io::Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ScorpionLauncher").join("emulator");
    std::fs::create_dir_all(&dir)?;
    unpack(&dir.join(MENU_DLL), MOD_MENU)?;
    let exe = dir.join(EMU_EXE);
    unpack(&exe, EMULATOR)?;
    Ok(exe)
}

fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--uninstall") {
        uninstall::run(launcher_file().parent().unwrap_or(Path::new("")));
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("Scorpion AIO Launcher {VERSION} (WIP)"))
            .with_inner_size([900.0, 700.0])
            .with_min_inner_size([700.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native("Scorpion AIO Launcher", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

// ---------------------------------------------------------------- settings

/// The choices the emulator's F1 menu keeps, plus the switches given at each start.
#[derive(Clone, PartialEq)]
struct Choice {
    series_s: bool,
    res: &'static str,
    dlss: &'static str,
    framegen: u32,
    fg_type: &'static str,
    fps: u32,
    hair: bool,
    mod_menu: bool,
    /// The game's own network open (`VICTORY_NET=1`), for multiplayer mods that use it.
    net: bool,
    /// Hardware ray tracing (`VICTORY_HW_RT=1`): the game's ray-traced light and reflections on the
    /// card's RT cores. Off by default; kept in launcher.txt (`ray_tracing=1`).
    ray_tracing: bool,
    display: String,
}

/// How the game is started.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Start {
    /// For playing: errors alone are logged, nothing of the debugging is on the picture.
    Play,
    /// [`Start::Play`] once every shader is made.
    Preload,
    /// The debug build with all it can tell, for finding a problem and reporting it.
    Dev,
}

/// The switches of a start for playing: what stopped it is still written down, and no more.
const PLAY_SETS: [&str; 3] = [PLAY_LOG, "VICTORY_ADVISOR=0", "VICTORY_PANEL=0"];
/// Marks the log of a start for playing ([`report::make`] passes it over: there is nothing in it).
const PLAY_LOG: &str = "VICTORY_LOG=error";
/// Dev launch's log: all of it but the four parts that name every texture and frame (90 MB a minute
/// between them, 2026-12-15: a report's last 5 MB were the last few seconds).
const DEV_LOG: &str =
    "VICTORY_LOG=debug,victory_gpu::draw=info,victory_gpu::frame=info,victory_gpu::resource=info,victory_gpu::texture=info";
/// Dev launch's: the log, what limits the frame rate and the numbers on the picture, the
/// card's time by pipeline (in one frame of sixteen: timed in every frame it cost the card about
/// a quarter of its time, so Dev launch ran slower than PLAY until 2026-12-17), barrier counts,
/// and every thread's stack if the game stops itself.
const DEV_SETS: [&str; 7] = [
    DEV_LOG,
    "VICTORY_ADVISOR=1",
    "VICTORY_PANEL=1",
    "VICTORY_FPS_LINE=1",
    "VICTORY_CARD_METER_PIPELINES=1",
    "VICTORY_BARRIER_STATS=1",
    "VICTORY_STACKS_AT_KILL=1",
];

/// How the Mods section orders PortWatch's list.
#[derive(Clone, Copy, PartialEq)]
enum ModSort {
    Popular,
    Trending,
    Newest,
}

impl ModSort {
    const ALL: [ModSort; 3] = [ModSort::Popular, ModSort::Trending, ModSort::Newest];
    fn name(self) -> &'static str {
        match self {
            ModSort::Popular => "Most stars",
            ModSort::Trending => "Trending",
            ModSort::Newest => "Newest",
        }
    }
}

/// A mod's Install, between its click and its end.
enum Inst {
    /// Asking GitHub for its latest release.
    Checking,
    /// Waiting for the player's OK to this plan.
    Ready(install::Plan),
    /// Downloading and installing.
    Working,
}

/// Mods shown at a time in the Mods section ("Show more" adds as many).
const MODS_PAGE: usize = 12;

/// One list's filters: the Mods section's (every category but script hooks)
/// or the Scripts section's (script hooks).
struct ListView {
    category: Option<&'static str>,
    query: String,
    sort: ModSort,
    shown: usize,
}

impl ListView {
    fn new() -> Self {
        ListView { category: None, query: String::new(), sort: ModSort::Popular, shown: MODS_PAGE }
    }
}

/// A colour per PortWatch category, for its tag.
fn category_color(id: &str) -> Color32 {
    match id {
        "launchers" => Color32::from_rgb(90, 150, 230),
        "menus" => Color32::from_rgb(170, 120, 230),
        "multiplayer" => Color32::from_rgb(60, 190, 160),
        "hooks" => Color32::from_rgb(230, 170, 70),
        "graphics" => Color32::from_rgb(230, 110, 160),
        "fixes" => Color32::from_rgb(120, 200, 90),
        "fun" => Color32::from_rgb(240, 120, 80),
        _ => Color32::from_rgb(150, 150, 160),
    }
}

/// `text` cut to about `max` characters at a word, with an ellipsis.
fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(a, _)| a);
    format!("{}\u{2026}", cut.trim_end_matches([',', '.', ';', ':', ' ']))
}

const DLSS_MODES: [&str; 6] =["off", "dlaa", "quality", "balanced", "performance", "ultraperformance"];
const FG_TYPES: [&str; 3] = ["auto", "dlss", "fsr"];
const RESOLUTIONS: [&str; 3] = ["1440", "1080to1440", "4k"];
const FPS_CAPS: [u32; 4] = [30, 60, 120, 1000];

/// Dark mode on (the launcher's own setting, kept in theme.txt).
static DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

fn theme_file() -> PathBuf {
    launcher_file().with_file_name("theme.txt")
}

/// The last version that started here (What's new opens once for each new one).
fn seen_file() -> PathBuf {
    launcher_file().with_file_name("seen-version.txt")
}

/// Whether this version starts here for the first time; notes it as seen.
fn first_start_of_version() -> bool {
    let first = std::fs::read_to_string(seen_file()).map_or(true, |s| s.trim() != VERSION);
    if first {
        if let Some(d) = seen_file().parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(seen_file(), VERSION);
    }
    first
}

fn set_dark(ctx: &egui::Context, dark: bool) {
    DARK.store(dark, std::sync::atomic::Ordering::Relaxed);
    ctx.set_theme(if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Good,
    Note,
    Warn,
    Bad,
}

impl Level {
    fn color(self) -> Color32 {
        if !DARK.load(std::sync::atomic::Ordering::Relaxed) {
            return match self {
                Level::Good => Color32::from_rgb(20, 120, 40),
                Level::Note => Color32::from_rgb(30, 80, 170),
                Level::Warn => Color32::from_rgb(170, 100, 0),
                Level::Bad => Color32::from_rgb(190, 30, 30),
            };
        }
        match self {
            Level::Good => Color32::from_rgb(110, 200, 120),
            Level::Note => Color32::from_rgb(150, 180, 230),
            Level::Warn => Color32::from_rgb(235, 190, 80),
            Level::Bad => Color32::from_rgb(235, 100, 90),
        }
    }
}

/// The best settings known for this PC today. A first guess from tests on one RTX 2060:
/// it needs reports from other PCs.
fn recommend(s: &Specs) -> (Choice, Vec<(Level, String)>) {
    let vram = (s.vram_mb + 512) / 1024;
    let mut notes = Vec::new();
    let kind = s.gpu_kind();
    let (series_s, dlss, framegen, fg_type) = match kind {
        GpuKind::NvidiaRtx(generation) => {
            let dlss = match vram {
                0..=6 => "performance",
                7..=9 => "balanced",
                _ => "quality",
            };
            let series_s = !(vram >= 16 && generation >= 40);
            let fg = if generation >= 40 { "auto" } else { "fsr" };
            (series_s, dlss, 2, fg)
        }
        GpuKind::NvidiaGtx | GpuKind::NvidiaGtxOld | GpuKind::Other => (true, "off", 0, "auto"),
    };
    match kind {
        GpuKind::NvidiaRtx(g) if g >= 40 => notes.push((Level::Good, "RTX 40/50: DLSS upscaling and DLSS frame generation.".into())),
        GpuKind::NvidiaRtx(_) => notes.push((Level::Good, "RTX card: DLSS upscaling, with AMD FSR 3 frame generation (DLSS frame generation needs RTX 40 or later).".into())),
        GpuKind::NvidiaGtx => notes.push((Level::Warn, "GTX 16 card: it runs, without DLSS, frame generation or ray tracing. Expect a low frame rate.".into())),
        GpuKind::NvidiaGtxOld => notes.push((Level::Bad, "GTX 10 card or older: it cannot run the game, which draws with mesh shaders these cards lack. A GTX 16 or RTX card is needed.".into())),
        GpuKind::Other => notes.push((Level::Bad, "This build is made for NVIDIA cards. Other cards may not start it or may draw wrong.".into())),
    }
    match vram {
        0..=5 => notes.push((Level::Bad, format!("{vram} GB of video memory: below the 6 GB it was tested on."))),
        6..=7 => notes.push((Level::Note, format!("{vram} GB of video memory: the tested size. Series S profile."))),
        _ => notes.push((Level::Good, format!("{vram} GB of video memory."))),
    }
    let ram = s.ram_gb.round() as u64;
    match ram {
        0..=15 => notes.push((Level::Bad, format!("{ram} GB RAM: the emulator uses about 23 GB in busy areas. It will likely stall or crash."))),
        16..=30 => notes.push((Level::Warn, format!("{ram} GB RAM: below the 32 GB it was tested on. Close other programs; the page file will be used."))),
        _ => notes.push((Level::Good, format!("{ram} GB RAM."))),
    }
    if s.threads < 12 {
        notes.push((Level::Warn, format!("{} CPU threads: the emulator likes 12 or more (6 cores).", s.threads)));
    }
    if s.win_build < 22000 {
        notes.push((Level::Note, "Windows 10: needs Microsoft's newer Direct3D 12 runtime (in Requirements below).".into()));
    }
    let res = if !series_s && s.disp_h >= 2160 { "4k" } else { "1440" };
    let hair = vram >= 12 && matches!(kind, GpuKind::NvidiaRtx(g) if g >= 40);
    let display = if s.disp_w > 0 { format!("{}x{}", s.disp_w, s.disp_h) } else { "1920x1080".into() };
    (Choice { series_s, res, dlss, framegen, fg_type, fps: 1000, hair, mod_menu: true, net: false, ray_tracing: false, display }, notes)
}

/// The emulator's settings folder (`VICTORY_HOME`, else %LOCALAPPDATA%\victory).
fn victory_home() -> PathBuf {
    if let Some(h) = std::env::var_os("VICTORY_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(h);
    }
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("victory")
}

/// Series S scene height for each DLSS mode (the emulator keeps the two matched).
fn s_res(dlss: &str) -> &'static str {
    match dlss {
        "balanced" => "626",
        "performance" => "540",
        "ultraperformance" => "360",
        _ => "720",
    }
}

/// Writes the choices into the emulator's menu file, which wins over start options.
fn write_menu(c: &Choice) -> std::io::Result<()> {
    let home = victory_home();
    std::fs::create_dir_all(&home)?;
    let file = home.join("victory-settings.txt");
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    let backup = home.join("victory-settings.before-launcher.txt");
    if !old.is_empty() && !backup.exists() {
        std::fs::write(&backup, &old)?;
    }
    let ours = [
        ("VICTORY_MENU_CONSOLE", if c.series_s { "series-s" } else { "series-x" }.to_string()),
        ("VICTORY_MENU_RES", c.res.to_string()),
        ("VICTORY_MENU_DLSS", c.dlss.to_string()),
        ("VICTORY_MENU_S_RES", s_res(c.dlss).to_string()),
        ("VICTORY_MENU_FRAMEGEN", c.framegen.to_string()),
        ("VICTORY_MENU_FG_TYPE", c.fg_type.to_string()),
        ("VICTORY_MENU_FPS", c.fps.to_string()),
    ];
    let mut out: Vec<String> = old
        .lines()
        .filter(|l| !ours.iter().any(|(k, _)| l.split_once('=').is_some_and(|(n, _)| n.trim() == *k)))
        .map(str::to_owned)
        .collect();
    out.extend(ours.iter().map(|(k, v)| format!("{k}={v}")));
    std::fs::write(&file, out.join("\r\n") + "\r\n")
}

/// The start's command line after `victory.exe`.
fn play_args(game: &Path, c: &Choice, start: Start, bridge: &[PathBuf]) -> Vec<String> {
    let mut a = vec!["play".to_string(), game.to_string_lossy().into_owned()];
    if c.series_s {
        a.push("--series-s".into());
    }
    a.extend(["--res".into(), c.res.into(), "--dlss".into(), c.dlss.into(), "--fg-type".into(), c.fg_type.into()]);
    if c.framegen >= 2 {
        a.extend(["--framegen".into(), c.framegen.to_string()]);
    }
    a.extend(["--fps".into(), c.fps.to_string()]);
    let mut sets = vec![
        format!("VICTORY_DISPLAY_MODE={}", c.display),
        "VICTORY_CARD_BUFFERS_MIN_KB=64".into(),
        "VICTORY_CARD_AWAKE=0".into(),
        "VICTORY_ALLOCATOR_TRIM=1".into(),
        "VICTORY_BUDGET_PACK=1".into(),
        "VICTORY_GUARD_HOT=50".into(),
        "VICTORY_AHEAD_GAP_KB=65536".into(),
    ];
    if c.hair {
        sets.push("VICTORY_THIN=0".into());
    }
    if c.net {
        sets.push("VICTORY_NET=1".into());
    }
    if c.ray_tracing {
        sets.push("VICTORY_HW_RT=1".into());
    }
    // Other emulators whose mods load in ours, where they are.
    let from: Vec<String> = bridge.iter().filter(|p| p.is_file()).map(|p| p.display().to_string()).collect();
    if !from.is_empty() {
        sets.push(format!("VICTORY_MODS_FROM={}", from.join(";")));
    }
    let dll = launcher_file().with_file_name("emulator").join(MENU_DLL);
    if !c.mod_menu {
        sets.push("VICTORY_MENU_PLUGIN=0".into());
    } else if dll.is_file() {
        sets.push(format!("VICTORY_MENU_PLUGIN={}", dll.display()));
    }
    let mode: &[&str] = if start == Start::Dev { &DEV_SETS } else { &PLAY_SETS };
    sets.extend(mode.iter().map(|s| s.to_string()));
    for s in sets {
        a.extend(["--set".into(), s]);
    }
    if start == Start::Preload {
        a.push("--preload".into());
    }
    a
}

// ---------------------------------------------------------------- saved paths

fn launcher_file() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ScorpionLauncher").join("launcher.txt")
}

fn load_paths() -> (Option<PathBuf>, Option<PathBuf>) {
    let text = std::fs::read_to_string(launcher_file()).unwrap_or_default();
    let get = |k: &str| {
        text.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(n, _)| *n == k)
            .map(|(_, v)| PathBuf::from(v.trim()))
            .filter(|p| p.is_file())
    };
    (get("game"), get("emulator"))
}

/// Rewrites launcher.txt's `keys` with `lines`, keeping its other lines.
fn save_keys(keys: &[&str], lines: Vec<String>) {
    let f = launcher_file();
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let old = std::fs::read_to_string(&f).unwrap_or_default();
    let mut t: String = old
        .lines()
        .filter(|l| !l.split_once('=').is_some_and(|(k, _)| keys.contains(&k)))
        .filter(|l| !l.trim().is_empty())
        .map(|l| format!("{l}\r\n"))
        .collect();
    for l in lines {
        t += &format!("{l}\r\n");
    }
    let _ = std::fs::write(f, t);
}

fn save_paths(game: &Option<PathBuf>, emu: &Option<PathBuf>) {
    let mut lines = Vec::new();
    if let Some(g) = game {
        lines.push(format!("game={}", g.display()));
    }
    if let Some(e) = emu {
        lines.push(format!("emulator={}", e.display()));
    }
    save_keys(&["game", "emulator"], lines);
}

/// Ray tracing as last chosen (`ray_tracing=1` in launcher.txt).
fn ray_tracing_saved() -> bool {
    std::fs::read_to_string(launcher_file()).unwrap_or_default().lines().any(|l| l.trim() == "ray_tracing=1")
}

/// launcher.txt's paths under `key` (one line each).
fn load_list(key: &str) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(launcher_file()).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once('=')).filter(|(k, _)| *k == key).map(|(_, v)| PathBuf::from(v.trim())).collect()
}

fn save_list(key: &str, list: &[PathBuf]) {
    save_keys(&[key], list.iter().map(|p| format!("{key}={}", p.display())).collect());
}

fn here() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

// ---------------------------------------------------------------- background jobs

enum Msg {
    Line(String),
    Found(PathBuf),
    SearchDone,
    JobDone(String, bool),
    /// A newer release is on GitHub.
    UpdateFound(update::Release),
    /// Its setup is downloaded and its SHA-256 checked.
    UpdateReady(PathBuf),
    UpdateFailed(String),
    /// PortWatch's mod list, or why it could not be fetched.
    Mods(Result<Vec<mods::Mod>, String>),
    /// Other emulators found on this PC.
    Others(Vec<mods::Other>),
    /// What Install would do for a mod, or why it can't.
    Plan(String, Result<install::Plan, String>),
    /// A mod installed (or removed), or why not.
    Installed(String, Result<String, String>),
}

/// Looks for the game on every fixed drive, a few folders deep (folder names only).
fn search(tx: Sender<Msg>, ctx: egui::Context) {
    const SKIP: [&str; 12] = [
        "windows", "programdata", "appdata", "system volume information", "$recycle.bin", "recovery",
        "node_modules", ".git", "target", "perflogs", "msocache", "windowsapps",
    ];
    let start = std::time::Instant::now();
    let mut queue: std::collections::VecDeque<(PathBuf, u32)> = specs::fixed_drives().into_iter().map(|d| (d, 0)).collect();
    let mut found = 0;
    while let Some((dir, depth)) = queue.pop_front() {
        if start.elapsed().as_secs() > 90 {
            let _ = tx.send(Msg::Line("Search stopped after 90 s: use Browse if the game was not found.".into()));
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_lowercase();
            if ft.is_file() && (name == "microsoftgame.config" || name == "common.rpf")
                && let Some(exe) = game_in(&dir)
            {
                found += 1;
                let _ = tx.send(Msg::Found(exe));
                ctx.request_repaint();
            } else if ft.is_dir() && depth < 5 && !SKIP.contains(&name.as_str()) && !name.starts_with('$') {
                queue.push_back((e.path(), depth + 1));
            }
        }
    }
    let _ = tx.send(Msg::Line(format!("Search finished: {found} copy(ies) of the game found.")));
    let _ = tx.send(Msg::SearchDone);
    ctx.request_repaint();
}

/// Files every copy of the game's build has in its folder.
const BUILD_FILES: [&str; 6] = ["common.rpf", "script.rpf", "shaders.rpf", "levels.rpf", "packs.rpf", "appdata0.rpf"];
/// The tested build: common.rpf's size and the exe's SHA-256 (any name).
const TESTED_COMMON_RPF: u64 = 6_642_192;
const TESTED_EXE_LEN: u64 = 120_181_760;
const TESTED_EXE_SHA: &str = "e95020b2fa4a721db3df59fdecf75621730ac559d8835252f6c3b658d5a08993";

fn sha256(p: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(p).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether `dir` is the game's folder: its MicrosoftGame.Config names the game's exe, or
/// it holds the build's .rpf files.
fn is_game_dir(dir: &Path) -> bool {
    let named = std::fs::read_to_string(dir.join("MicrosoftGame.Config")).is_ok_and(|c| c.to_lowercase().contains(GAME_EXE));
    named || BUILD_FILES.iter().all(|f| dir.join(f).is_file())
}

/// The game's exe in `dir`, if `dir` is the game's folder: the stock name, else (renamed)
/// the exe whose SHA-256 is the tested build's, else the folder's largest .exe.
fn game_in(dir: &Path) -> Option<PathBuf> {
    if !is_game_dir(dir) {
        return None;
    }
    let stock = dir.join(GAME_EXE);
    if stock.is_file() {
        return Some(stock);
    }
    let mut exes: Vec<(u64, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .filter_map(|e| Some((e.metadata().ok()?.len(), e.path())))
        .collect();
    if let Some((_, p)) = exes.iter().find(|(len, p)| *len == TESTED_EXE_LEN && sha256(p).as_deref() == Some(TESTED_EXE_SHA)) {
        return Some(p.clone());
    }
    exes.sort();
    exes.pop().map(|(_, p)| p)
}

/// Whether the game at `exe` is the build the settings were tested on.
fn tested_build(exe: &Path) -> bool {
    let common = exe.parent().map(|d| d.join("common.rpf"));
    let rpf = common.and_then(|c| std::fs::metadata(c).ok()).is_some_and(|m| m.len() == TESTED_COMMON_RPF);
    rpf && std::fs::metadata(exe).is_ok_and(|m| m.len() == TESTED_EXE_LEN) && sha256(exe).as_deref() == Some(TESTED_EXE_SHA)
}

/// Runs a program with no window and sends its output to the log.
fn run_logged(tx: &Sender<Msg>, ctx: &egui::Context, exe: &Path, args: &[&str]) -> bool {
    let child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(NO_WINDOW)
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(Msg::Line(format!("Could not start {}: {e}", exe.display())));
            return false;
        }
    };
    let pipe = |r: Box<dyn std::io::Read + Send>, tx: Sender<Msg>, ctx: egui::Context| {
        std::thread::spawn(move || {
            for line in BufReader::new(r).lines().map_while(Result::ok) {
                let _ = tx.send(Msg::Line(line));
                ctx.request_repaint();
            }
        })
    };
    let a = child.stdout.take().map(|o| pipe(Box::new(o), tx.clone(), ctx.clone()));
    let b = child.stderr.take().map(|o| pipe(Box::new(o), tx.clone(), ctx.clone()));
    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    for t in [a, b].into_iter().flatten() {
        let _ = t.join();
    }
    ok
}

/// Downloads and installs Microsoft's Visual C++ runtime (Windows asks for administrator rights).
fn install_vc(tx: &Sender<Msg>, ctx: &egui::Context) -> bool {
    let file = std::env::temp_dir().join("vc_redist.x64.exe");
    let _ = tx.send(Msg::Line("Downloading Microsoft Visual C++ runtime (about 25 MB)...".into()));
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    let curl = root.join("System32").join("curl.exe");
    let f = file.to_string_lossy().into_owned();
    if !run_logged(tx, ctx, &curl, &["-L", "--fail", "-s", "-S", "-o", &f, "https://aka.ms/vs/17/release/vc_redist.x64.exe"]) {
        return false;
    }
    let _ = tx.send(Msg::Line("Installing (Windows asks for permission)...".into()));
    let ps = format!(
        "$p = Start-Process -FilePath '{}' -ArgumentList '/install','/passive','/norestart' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
        f.replace('\'', "''")
    );
    let ok = run_logged(tx, ctx, Path::new("powershell.exe"), &["-NoProfile", "-Command", &ps]);
    let _ = std::fs::remove_file(&file);
    ok || specs::has_vc_runtime()
}

// ---------------------------------------------------------------- requirements

struct Need {
    name: &'static str,
    why: &'static str,
    have: bool,
    needed: bool,
    job: &'static str,
}

fn needs(s: &Specs, emu: Option<&Path>) -> Vec<Need> {
    let home = victory_home();
    let d3d12 = emu.and_then(Path::parent).is_some_and(|d| d.join("D3D12").join("D3D12Core.dll").is_file());
    let dlss = home.join("nvidia-sdk").join("Streamline").join("bin").join("x64").join("sl.interposer.dll").is_file();
    let fsr_dir = home.join("amd-fidelityfx");
    let fsr = ["amd_fidelityfx_loader_dx12.dll", "amd_fidelityfx_framegeneration_dx12.dll"].iter().all(|f| fsr_dir.join(f).is_file());
    let rtx = matches!(s.gpu_kind(), GpuKind::NvidiaRtx(_));
    vec![
        Need { name: "Visual C++ runtime", why: "Microsoft's runtime the emulator is built with", have: specs::has_vc_runtime(), needed: true, job: "vc" },
        Need { name: "Direct3D 12 runtime", why: "Microsoft's newer D3D12 (Windows 10 only, ~22 MB)", have: d3d12, needed: s.win_build < 22000, job: "get-d3d12" },
        Need { name: "NVIDIA DLSS files", why: "DLSS upscaling and frame generation (RTX, ~70 MB)", have: dlss, needed: rtx, job: "get-dlss" },
        Need { name: "AMD FSR 3 files", why: "frame generation on RTX 20/30 (~30 MB)", have: fsr, needed: rtx, job: "get-fsr" },
    ]
}

/// Runs one requirement's job.
fn do_job(tx: &Sender<Msg>, ctx: &egui::Context, emu: Option<&Path>, job: &str) -> bool {
    if job == "vc" {
        return install_vc(tx, ctx);
    }
    let Some(e) = emu else {
        let _ = tx.send(Msg::Line("Locate victory.exe first.".into()));
        return false;
    };
    let _ = tx.send(Msg::Line(format!("Running victory.exe {job}...")));
    run_logged(tx, ctx, e, &[job])
}

// ---------------------------------------------------------------- the window

struct App {
    specs: Specs,
    rec: Choice,
    notes: Vec<(Level, String)>,
    choice: Choice,
    game: Option<PathBuf>,
    emu: Option<PathBuf>,
    builtin: Option<PathBuf>,
    /// The debug build Dev launch starts (always the carried one).
    dev: Option<PathBuf>,
    custom: Option<PathBuf>,
    found: Vec<PathBuf>,
    tested: Option<(PathBuf, bool)>,
    searching: bool,
    busy: bool,
    play_after_jobs: Option<Start>,
    child: Option<std::process::Child>,
    /// How the game under way (or the last one) was started, and the code it stopped with.
    started: Start,
    crashed: Option<u32>,
    /// A newer release, its banner hidden with "Not now", its setup being downloaded.
    new_release: Option<update::Release>,
    release_hidden: bool,
    updating: bool,
    /// The first start of this version: What's new opens.
    news_open: bool,
    /// The Mods section: PortWatch's list (fetched when the section first opens), its filters.
    mods: Vec<mods::Mod>,
    mods_started: bool,
    mods_loading: bool,
    mods_note: Option<String>,
    mods_view: ListView,
    scripts_view: ListView,
    /// Other emulators found on this PC, whose mods load in ours (`bridge`) unless turned off
    /// (`bridge_off`); both saved in launcher.txt.
    others: Vec<mods::Other>,
    others_started: bool,
    others_searching: bool,
    bridge: Vec<PathBuf>,
    bridge_off: Vec<PathBuf>,
    /// Installs under way, by mod id, and the mods installed from here (id, release tag).
    inst: std::collections::HashMap<String, Inst>,
    /// Each mod's last Install or Remove result: worked, and what it says.
    inst_note: std::collections::HashMap<String, (bool, String)>,
    installed: std::collections::HashMap<String, String>,
    /// The preload's progress while one runs (read twice a second), and the picture behind it:
    /// one the player picked (preload_picture in launcher.txt), else ours, drawn.
    preload: Option<preload::Progress>,
    preload_read: std::time::Instant,
    preload_focused: bool,
    picture: Option<PathBuf>,
    picture_tex: Option<egui::TextureHandle>,
    picture_note: Option<String>,
    /// The emulator's console window shown (console=1 in launcher.txt; hidden by default),
    /// and a stop the player asked for (not reported as a crash).
    show_console: bool,
    stopped_by_user: bool,
    log: Vec<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        set_dark(ctx, std::fs::read_to_string(theme_file()).map_or(true, |t| t.trim() != "light"));
        let specs = Specs::read();
        let (rec, notes) = recommend(&specs);
        let (tx, rx) = channel();
        let (saved_game, saved_emu) = load_paths();
        let mut first = vec![format!("Scorpion AIO Launcher {VERSION}: work in progress. Settings are the best known today and need feedback from more PCs.")];
        let built_in = match unpack_emulator() {
            Ok(p) => Some(p),
            Err(e) => {
                first.push(format!("Could not unpack the built-in emulator: {e}"));
                None
            }
        };
        let dev = match built_in.as_deref().map(unpack_dev) {
            Some(Ok(p)) => Some(p),
            Some(Err(e)) => {
                first.push(format!("Could not unpack the debug build (Dev launch): {e}"));
                None
            }
            None => None,
        };
        let custom = saved_emu.filter(|s| Some(s) != built_in.as_ref());
        let emu = custom.clone().or(built_in.clone());
        let local = here().join(GAME_EXE);
        let game = saved_game.or_else(|| local.is_file().then_some(local));
        let mut app = App {
            choice: Choice { ray_tracing: ray_tracing_saved(), ..rec.clone() },
            specs,
            rec,
            notes,
            game,
            emu,
            builtin: built_in,
            dev,
            custom,
            found: Vec::new(),
            tested: None,
            searching: false,
            busy: false,
            play_after_jobs: None,
            child: None,
            started: Start::Play,
            crashed: None,
            new_release: None,
            release_hidden: false,
            updating: false,
            news_open: first_start_of_version(),
            mods: Vec::new(),
            mods_started: false,
            mods_loading: false,
            mods_note: None,
            mods_view: ListView::new(),
            scripts_view: ListView::new(),
            others: Vec::new(),
            others_started: false,
            others_searching: false,
            bridge: load_list("bridge"),
            bridge_off: load_list("bridge_off"),
            inst: std::collections::HashMap::new(),
            inst_note: std::collections::HashMap::new(),
            installed: install::installed(),
            preload: None,
            preload_read: std::time::Instant::now(),
            preload_focused: false,
            picture: load_list("preload_picture").into_iter().next(),
            picture_tex: None,
            picture_note: None,
            show_console: std::fs::read_to_string(launcher_file()).unwrap_or_default().lines().any(|l| l.trim() == "console=1"),
            stopped_by_user: false,
            log: first,
            tx,
            rx,
            ctx: ctx.clone(),
        };
        if app.game.is_none() {
            app.start_search();
        }
        app.check_for_update();
        app
    }

    /// Asks GitHub for the latest release in the background (one log line either way).
    fn check_for_update(&self) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let m = match update::latest() {
                Ok(r) if update::newer(&r.version, VERSION) => Msg::UpdateFound(r),
                Ok(r) => Msg::Line(format!("Up to date (the latest release is {}).", r.tag)),
                Err(e) => Msg::Line(format!("Could not check for updates: {e}.")),
            };
            let _ = tx.send(m);
            ctx.request_repaint();
        });
    }

    /// Downloads the newer setup and checks it; `Msg::UpdateReady` starts it.
    fn start_update(&mut self, r: update::Release) {
        if self.updating || self.running() {
            return;
        }
        self.updating = true;
        self.log.push(format!("Downloading the Scorpion AIO Launcher {} setup...", r.version));
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let m = match update::download(&r) {
                Ok(p) => Msg::UpdateReady(p),
                Err(e) => Msg::UpdateFailed(e),
            };
            let _ = tx.send(m);
            ctx.request_repaint();
        });
    }

    fn start_search(&mut self) {
        if self.searching {
            return;
        }
        self.searching = true;
        self.found.clear();
        self.log.push("Looking for the game on your drives...".into());
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || search(tx, ctx));
    }

    fn run_jobs(&mut self, jobs: Vec<&'static str>) {
        if self.busy || jobs.is_empty() {
            return;
        }
        self.busy = true;
        let emu = self.emu.clone();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut all = true;
            for job in jobs {
                let ok = do_job(&tx, &ctx, emu.as_deref(), job);
                all &= ok;
                let _ = tx.send(Msg::Line(format!("{job}: {}", if ok { "done" } else { "FAILED (see the lines above)" })));
            }
            let _ = tx.send(Msg::JobDone("requirements".into(), all));
            ctx.request_repaint();
        });
    }

    fn launch(&mut self, how: Start) {
        let emu = if how == Start::Dev { self.dev.clone() } else { self.emu.clone() };
        let (Some(game), Some(emu)) = (self.game.clone(), emu) else {
            self.log.push("Locate the game and victory.exe first.".into());
            return;
        };
        if let Err(e) = write_menu(&self.choice) {
            self.log.push(format!("Could not save the settings: {e}"));
            return;
        }
        save_paths(&self.game, &self.emu);
        let args = play_args(&game, &self.choice, how, &self.bridge);
        let dir = game.parent().map(Path::to_path_buf).unwrap_or_default();
        // Hidden unless asked for: its log is in the logs folder, and the launcher shows the preload.
        // With no window it has no one to answer its questions either, so its input is empty.
        let mut start = Command::new(&emu);
        start.args(&args).current_dir(&dir);
        if self.show_console || how == Start::Dev {
            start.creation_flags(NEW_CONSOLE);
        } else {
            start.creation_flags(NO_WINDOW).stdin(std::process::Stdio::null());
        }
        self.stopped_by_user = false;
        match start.spawn() {
            Ok(c) => {
                self.child = Some(c);
                self.started = how;
                self.crashed = None;
                let what = match how {
                    Start::Play => "Game",
                    Start::Preload => "Shader preload (the game starts after it)",
                    Start::Dev => "Dev launch (the debug build, with its console window)",
                };
                self.log.push(format!("{what} started in its own window."));
            }
            Err(e) => self.log.push(format!("Could not start {}: {e}", emu.display())),
        }
    }

    fn pc_report(&self) -> String {
        let s = &self.specs;
        let c = &self.choice;
        format!(
            "Scorpion AIO Launcher {VERSION}\nTested build: {}\nGPU: {} ({} MB)\nCPU: {} ({} threads)\nRAM: {:.0} GB\nWindows: {} (build {})\nDisplay: {}x{}\nSettings: {} | DLSS {} | frame gen {}x {} | fps cap {} | strand hair {} | mod menu {} | ray tracing {}\n",
            if self.tested.as_ref().is_some_and(|(_, t)| *t) { "yes" } else { "no" },
            s.gpu, s.vram_mb, s.cpu, s.threads, s.ram_gb, s.win_name, s.win_build, s.disp_w, s.disp_h,
            if c.series_s { "Series S" } else { "Series X" }, c.dlss, c.framegen, c.fg_type, c.fps, if c.hair { "on" } else { "off" }, if c.mod_menu { "on" } else { "off" },
            if c.ray_tracing { "on" } else { "off" }
        ) + &format!("Report at: {REPO}/issues
")
    }

    fn drain(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Line(l) => self.log.push(l),
                Msg::Found(p) if self.found.contains(&p) => {}
                Msg::Found(p) => {
                    self.log.push(format!("Found: {}", p.display()));
                    if self.game.is_none() {
                        self.game = Some(p.clone());
                        save_paths(&self.game, &self.emu);
                    }
                    self.found.push(p);
                }
                Msg::SearchDone => self.searching = false,
                Msg::UpdateFound(r) => {
                    self.log.push(format!("Update available: {} (this is {VERSION}).", r.tag));
                    self.new_release = Some(r);
                }
                Msg::UpdateReady(p) => {
                    self.log.push("Update downloaded, SHA-256 checked. Starting the setup; the launcher closes and opens again updated.".into());
                    match Command::new(&p).arg("--update").spawn() {
                        Ok(_) => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                        Err(e) => {
                            self.updating = false;
                            self.log.push(format!("Could not start the setup ({}): {e}", p.display()));
                        }
                    }
                }
                Msg::UpdateFailed(e) => {
                    self.updating = false;
                    self.log.push(format!("Update not installed: {e}."));
                }
                Msg::Mods(Ok(list)) => {
                    self.mods_loading = false;
                    self.mods_note = None;
                    self.log.push(format!("Mod list: {} mods from PortWatch.", list.len()));
                    self.mods = list;
                }
                Msg::Mods(Err(e)) => {
                    self.mods_loading = false;
                    self.log.push(format!("Mod list not updated: {e}."));
                    self.mods_note = Some(if self.mods.is_empty() {
                        format!("Could not get the list from PortWatch: {e}.")
                    } else {
                        format!("Showing the list saved last time ({e}).")
                    });
                }
                Msg::Others(list) => {
                    self.others_searching = false;
                    // One found for the first time, with mods or VISE, is used unless turned off.
                    let mut added = false;
                    for o in list.iter().filter(|o| o.mods > 0 || o.vise) {
                        if !self.bridge.contains(&o.exe) && !self.bridge_off.contains(&o.exe) {
                            self.log.push(format!(
                                "Found {} at {} with {} mod(s){}: they load in ours too (untick it under Mods to stop).",
                                o.kind,
                                o.exe.display(),
                                o.mods,
                                if o.vise { " and VISE" } else { "" }
                            ));
                            self.bridge.push(o.exe.clone());
                            added = true;
                        }
                    }
                    if added {
                        save_list("bridge", &self.bridge);
                    }
                    self.log.push(format!("Other emulators on this PC: {} found.", list.len()));
                    self.others = list;
                }
                Msg::Plan(id, Ok(p)) => {
                    self.inst.insert(id, Inst::Ready(p));
                }
                Msg::Plan(id, Err(e)) => {
                    self.inst.remove(&id);
                    self.log.push(format!("Install {id}: {e}."));
                    self.inst_note.insert(id, (false, format!("Not installed: {e}.")));
                }
                Msg::Installed(id, r) => {
                    self.inst.remove(&id);
                    self.installed = install::installed();
                    match r {
                        Ok(done) => {
                            self.log.push(format!("{id}: {done}."));
                            let head = if self.installed.contains_key(&id) { "Installed" } else { "Done" };
                            self.inst_note.insert(id, (true, format!("{head}: {done}.")));
                        }
                        Err(e) => {
                            self.log.push(format!("{id}: not done: {e}."));
                            self.inst_note.insert(id, (false, format!("Not done: {e}.")));
                        }
                    }
                }
                Msg::JobDone(j, ok) => {
                    self.log.push(format!("{j}: {}", if ok { "all done" } else { "something failed" }));
                    self.busy = false;
                    if let Some(how) = self.play_after_jobs.take() {
                        if ok {
                            self.launch(how);
                        } else {
                            self.log.push("A download failed, so the game was not started. Open Requirements below.".into());
                        }
                    }
                }
            }
        }
        if let Some(c) = &mut self.child
            && let Ok(Some(status)) = c.try_wait()
        {
            let code = status.code().unwrap_or(0) as u32;
            self.child = None;
            if std::mem::take(&mut self.stopped_by_user) {
                self.log.push("Stopped. What it made is kept.".into());
            } else if code != 0 {
                self.crashed = Some(code);
                self.log.push(format!("The emulator ended with code {code:#x}."));
            } else {
                self.log.push("The game closed.".into());
            }
        }
        if self.child.is_some() {
            if self.preload_read.elapsed() >= std::time::Duration::from_millis(450) {
                self.preload_read = std::time::Instant::now();
                self.preload = preload::Progress::read(&victory_home());
                // In front of the preload's console window once, for its bar.
                if self.preload.is_some() && !self.preload_focused {
                    self.preload_focused = true;
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
            let every = if self.preload.is_some() { 500 } else { 1000 };
            self.ctx.request_repaint_after(std::time::Duration::from_millis(every));
        } else if self.preload.take().is_some() {
            self.preload_focused = false;
        }
        if self.log.len() > 2000 {
            self.log.drain(..self.log.len() - 2000);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain();
        egui::Frame::central_panel(ui.style()).show(ui, |ui| {
            // Ko-fi: small, in the top left corner, outside the scrolling so it is always in sight.
            let coffee = egui::Button::new(RichText::new("\u{2615} Buy me a coffee").color(Color32::WHITE)).fill(KOFI_RED);
            if ui.add(coffee).on_hover_text(format!("Support Scorpion EMU on Ko-fi: {KOFI}")).clicked() {
                open_link(KOFI);
                self.log.push(format!("Opened {KOFI} in your browser. Thank you!"));
            }
            if let Some(p) = self.preload.clone() {
                ui.add_space(6.0);
                self.preload_card(ui, &p);
                ui.add_space(6.0);
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.body(ui));
        });
    }
}

impl App {
    fn body(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Scorpion AIO Launcher").size(28.0).strong());
            ui.label(RichText::new(" WORK IN PROGRESS ").background_color(Level::Warn.color()).color(Color32::BLACK).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut dark = DARK.load(std::sync::atomic::Ordering::Relaxed);
                let text = if dark { "🌙 Dark mode: on" } else { "☀ Dark mode: off" };
                if ui.toggle_value(&mut dark, text).changed() {
                    set_dark(ui.ctx(), dark);
                    if let Some(d) = theme_file().parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    let _ = std::fs::write(theme_file(), if dark { "dark" } else { "light" });
                }
            });
        });
        ui.label(RichText::new("Play it on your PC in one click. No commands, no setup files, no guessing settings.").size(16.0));
        ui.add_space(10.0);
        self.hero(ui);
        ui.add_space(12.0);
        egui::CollapsingHeader::new(RichText::new(format!("What's new in {VERSION}")).size(22.0).strong()).default_open(self.news_open).show(ui, |ui| {
            egui::Frame::group(ui.style()).fill(Level::Note.color().gamma_multiply(0.12)).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for n in NEWS {
                    ui.label(RichText::new(format!("\u{2022} {n}")).size(16.0));
                    ui.add_space(6.0);
                }
            });
        });
        let need_game = self.game.is_none() && !self.searching;
        egui::CollapsingHeader::new(RichText::new("Game and emulator").size(16.0)).default_open(need_game).show(ui, |ui| self.sec_game(ui));
        egui::CollapsingHeader::new(RichText::new("Settings (already tuned for your PC)").size(16.0)).show(ui, |ui| self.sec_settings(ui));
        egui::CollapsingHeader::new(RichText::new("Mods (list from PortWatch)").size(16.0)).show(ui, |ui| self.sec_mods(ui));
        egui::CollapsingHeader::new(RichText::new("Scripts and script hooks (list from PortWatch)").size(16.0)).show(ui, |ui| self.sec_scripts(ui));
        egui::CollapsingHeader::new(RichText::new("Your PC").size(16.0)).show(ui, |ui| self.sec_pc(ui));
        egui::CollapsingHeader::new(RichText::new("Requirements").size(16.0)).show(ui, |ui| self.sec_req(ui));
        egui::CollapsingHeader::new(RichText::new("Links and more").size(16.0)).show(ui, |ui| self.sec_more(ui));
        egui::CollapsingHeader::new(RichText::new("Log").size(16.0)).show(ui, |ui| self.sec_log(ui));
        ui.add_space(8.0);
        ui.label(RichText::new("Work in progress: settings are the best known today (tested on an RTX 2060 6 GB). Reports from Dev launch make them better.").color(Color32::GRAY));
    }

    /// The front: three steps, what is ready, and the big buttons.
    fn hero(&mut self, ui: &mut egui::Ui) {
        if let Some(r) = self.new_release.clone().filter(|_| !self.release_hidden) {
            egui::Frame::group(ui.style()).fill(Level::Note.color().gamma_multiply(0.25)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("Update available: Scorpion AIO Launcher {}", r.version)).size(17.0).strong());
                for n in &r.news {
                    ui.label(format!("\u{2022} {n}"));
                }
                ui.horizontal(|ui| {
                    let running = self.running();
                    let now = egui::Button::new(RichText::new("  Update now  ").size(16.0).strong().color(Color32::WHITE)).fill(Color32::from_rgb(40, 90, 160));
                    let resp = ui
                        .add_enabled(!running && !self.updating, now)
                        .on_hover_text("Downloads the new setup, checks its SHA-256 and installs it over this one (your settings stay)")
                        .on_disabled_hover_text(if running { "Close the game first" } else { "Downloading..." });
                    if resp.clicked() {
                        self.start_update(r.clone());
                    }
                    if ui.button("Release page").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(r.page.clone()));
                    }
                    if ui.add_enabled(!self.updating, egui::Button::new("Not now")).clicked() {
                        self.release_hidden = true;
                    }
                    if self.updating {
                        ui.spinner();
                        ui.label("Downloading the update...");
                    } else if running {
                        ui.label(RichText::new("Close the game first.").color(Level::Warn.color()));
                    }
                });
            });
            ui.add_space(8.0);
        }
        if let Some(code) = self.crashed.filter(|_| self.started != Start::Dev) {
            egui::Frame::group(ui.style()).fill(Level::Bad.color().gamma_multiply(0.25)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("The game stopped with an error (code {code:#x}).")).size(17.0).strong());
                ui.label("PLAY keeps no debug log. If it happens again, start it with Dev launch below: that finds out why and can make a report.");
                if ui.button("OK").clicked() {
                    self.crashed = None;
                }
            });
            ui.add_space(8.0);
        }
        if let Some(code) = self.crashed.filter(|_| self.started == Start::Dev) {
            egui::Frame::group(ui.style()).fill(Level::Bad.color().gamma_multiply(0.25)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("The game stopped with an error (code {code:#x}).")).size(17.0).strong());
                ui.label("The report is filled out for you: your PC, settings and the error log (your user and PC names taken out). Just press Send.");
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("  Send report  ").size(16.0).strong()).fill(Color32::from_rgb(150, 50, 50))).clicked() {
                        self.send_report();
                        self.crashed = None;
                    }
                    if ui.button("Not now").clicked() {
                        self.crashed = None;
                    }
                });
            });
            ui.add_space(8.0);
        }
        egui::Frame::group(ui.style()).inner_margin(14.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.columns(3, |cols| {
                let step = |ui: &mut egui::Ui, n: &str, title: &str, text: &str| {
                    ui.label(RichText::new(format!("{n}  {title}")).size(17.0).strong());
                    ui.label(text);
                };
                step(&mut cols[0], "1", "We find your game", "Searches your drives for your copy, even if it was renamed.");
                step(&mut cols[1], "2", "You press PLAY", "Settings are picked for your PC, and anything missing is downloaded first.");
                step(&mut cols[2], "3", "Something wrong?", "Start it with Dev launch: the debug build logs everything and fills out a report.");
            });
            ui.add_space(10.0);
            let missing: Vec<&'static str> = needs(&self.specs, self.emu.as_deref()).into_iter().filter(|n| n.needed && !n.have).map(|n| n.job).collect();
            let chip = |ui: &mut egui::Ui, ok: bool, yes: &str, no: &str| {
                let (c, t) = if ok { (Level::Good, format!("\u{2714} {yes}")) } else { (Level::Warn, format!("\u{2022} {no}")) };
                ui.label(RichText::new(t).color(c.color()).size(15.0));
            };
            ui.horizontal_wrapped(|ui| {
                if self.searching && self.game.is_none() {
                    ui.spinner();
                    ui.label(RichText::new("Looking for your game...").size(15.0));
                } else {
                    chip(ui, self.game.is_some(), "Game found", "Game not found: open \"Game and emulator\" below");
                }
                ui.add_space(14.0);
                chip(ui, missing.is_empty(), "Everything installed", "A few downloads on first PLAY");
                ui.add_space(14.0);
                chip(ui, true, "Settings tuned for your PC", "");
            });
            ui.add_space(12.0);
            let ready = self.game.is_some() && self.emu.is_some() && !self.busy && !self.running() && !self.updating;
            let mut go = None;
            ui.horizontal(|ui| {
                let label = if self.busy { "  Getting ready...  " } else if self.running() { "  Running  " } else { "   PLAY   " };
                let play = egui::Button::new(RichText::new(label).size(30.0).strong().color(Color32::WHITE))
                    .fill(Color32::from_rgb(34, 139, 72))
                    .min_size(egui::vec2(250.0, 64.0));
                if ui.add_enabled(ready, play).on_hover_text("Start playing now. Shaders are made as you go: some stutter at first.").clicked() {
                    go = Some(Start::Play);
                }
                let pre = egui::Button::new(RichText::new("  Preload, then PLAY  ").size(20.0).strong().color(Color32::WHITE))
                    .fill(Color32::from_rgb(40, 90, 160))
                    .min_size(egui::vec2(230.0, 64.0));
                if ui
                    .add_enabled(ready, pre)
                    .on_hover_text("Recommended the first time with this build: builds every shader first so play is smooth. A long wait once (hours on a slow PC); it can be stopped and goes on later.")
                    .clicked()
                {
                    go = Some(Start::Preload);
                }
                if self.busy {
                    ui.spinner();
                }
                ui.add_space(8.0);
                if self.running()
                    && ui
                        .button("Stop")
                        .on_hover_text("Ends the preload or the game at once. In the game, closing it from its own menu keeps the shaders it made that session.")
                        .clicked()
                {
                    self.stop_child();
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let dev = egui::Button::new(RichText::new("  Dev launch  ").size(16.0).strong().color(Color32::WHITE)).fill(Color32::from_rgb(120, 84, 24)).min_size(egui::vec2(140.0, 34.0));
                if ui
                    .add_enabled(ready && self.dev.is_some(), dev)
                    .on_hover_text("The debug build of the same emulator: its console window, the whole log, what limits the frame rate and the numbers on the picture. Slower than PLAY. Its first start loads shaders for a few minutes more: the graphics driver prepares them once for each build.")
                    .clicked()
                {
                    go = Some(Start::Dev);
                }
                if ui
                    .button("Report a problem")
                    .on_hover_text("Opens a GitHub issue with your PC and settings filled in, and saves the last Dev launch's log as a .txt file to attach. Nothing is sent by itself.")
                    .clicked()
                {
                    self.send_report();
                }
                ui.label(RichText::new("For testing and bug reports: everything logged, slower than PLAY.").color(Color32::GRAY));
            });
            if let Some(how) = go {
                if missing.is_empty() {
                    self.launch(how);
                } else {
                    self.log.push("Getting what is missing first, then it starts by itself.".into());
                    self.play_after_jobs = Some(how);
                    self.run_jobs(missing.clone());
                }
            }
            ui.add_space(6.0);
            ui.label(RichText::new("New to this build? Press \"Preload, then PLAY\" once: smooth play after. In game: F1 settings, F4 mod menu.").color(Level::Note.color()));
        });
    }

    /// The picture the player picked, made a texture the first time it is needed
    /// (a picture Windows cannot open is said once, and ours is drawn instead).
    fn picture_texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        if self.picture_tex.is_none()
            && self.picture_note.is_none()
            && let Some(path) = self.picture.clone()
        {
            match preload::load_picture(&path, 1920) {
                Ok(image) => self.picture_tex = Some(ctx.load_texture("preload-picture", image, egui::TextureOptions::LINEAR)),
                Err(e) => {
                    self.log.push(format!("The preload picture {} could not be shown: {e}.", path.display()));
                    self.picture_note = Some(e);
                }
            }
        }
        self.picture_tex.clone()
    }

    /// The preload screen: the picture, and over it how far the preload is.
    fn preload_card(&mut self, ui: &mut egui::Ui, p: &preload::Progress) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 300.0), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        match self.picture_texture(ui.ctx()) {
            Some(tex) => preload::paint_cover(&painter, rect, &tex),
            None => preload::paint_own_art(&painter, rect),
        }
        // A dark band behind the text, so it reads over any picture.
        let band = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 190.0), rect.right_bottom());
        painter.rect_filled(band, 0.0, Color32::from_black_alpha(170));
        let inner = band.shrink2(egui::vec2(18.0, 12.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| preload::show_text(ui, p));
    }

    /// Settings: the picture behind the preload screen.
    fn picture_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Preload screen picture:");
            let now = match &self.picture {
                Some(p) => p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()),
                None => "ours (a sunset, drawn by the launcher)".to_owned(),
            };
            ui.label(RichText::new(now).strong());
            if ui.button("Pick your own picture...").on_hover_text("Any picture on this PC: PNG, JPG, BMP (WebP, HEIF or AVIF where Windows can open them). It stays on your PC.").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Pictures", &["png", "jpg", "jpeg", "bmp", "gif", "tif", "tiff", "webp", "heic", "heif", "avif"])
                    .pick_file()
            {
                self.picture = Some(path.clone());
                self.picture_tex = None;
                self.picture_note = None;
                match self.picture_texture(ui.ctx()) {
                    Some(_) => {
                        save_list("preload_picture", std::slice::from_ref(&path));
                        self.log.push(format!("Preload screen picture: {}.", path.display()));
                    }
                    None => self.picture = None,
                }
            }
            if self.picture.is_some() && ui.button("Use ours").clicked() {
                self.picture = None;
                self.picture_tex = None;
                self.picture_note = None;
                save_list("preload_picture", &[]);
            }
        });
        if let Some(note) = &self.picture_note {
            ui.label(RichText::new(note).color(Level::Warn.color()));
        }
        // A look at it now, smaller.
        egui::CollapsingHeader::new("Show the preload screen").show(ui, |ui| {
            let sample = preload::Progress {
                step: 2,
                steps: 3,
                title: "Building the pipelines".into(),
                done: 2468,
                total: 5000,
                detail: "2,468 of 5,000 pipelines".into(),
                elapsed: 600.0,
                updated: 0,
            };
            self.preload_card(ui, &sample);
        });
    }

    /// Ends the emulator and what it started (the preload and its helpers): `taskkill /T`.
    fn stop_child(&mut self) {
        if let Some(c) = &self.child {
            self.stopped_by_user = true;
            let _ = Command::new("taskkill").args(["/PID", &c.id().to_string(), "/T", "/F"]).creation_flags(NO_WINDOW).status();
        }
    }

    fn send_report(&mut self) {
        match report::make(&victory_home(), &self.pc_report(), REPO) {
            Ok(m) => self.log.push(m),
            Err(e) => self.log.push(format!("Could not make the report: {e}")),
        }
    }

    fn running(&self) -> bool {
        self.child.is_some()
    }

    fn sec_pc(&mut self, ui: &mut egui::Ui) {
        // ---- PC
        let s = &self.specs;
        egui::Grid::new("pc").num_columns(2).spacing([20.0, 4.0]).show(ui, |ui| {
            for (k, v) in [
                ("Graphics card", format!("{}  ({:.1} GB)", s.gpu, s.vram_mb as f64 / 1024.0)),
                ("Processor", format!("{}  ({} threads)", s.cpu, s.threads)),
                ("Memory", format!("{:.0} GB", s.ram_gb)),
                ("Windows", format!("{} (build {})", s.win_name, s.win_build)),
                ("Display", format!("{}x{}", s.disp_w, s.disp_h)),
            ] {
                ui.label(k);
                ui.label(v);
                ui.end_row();
            }
        });
        for (lvl, n) in &self.notes {
            ui.label(RichText::new(format!("• {n}")).color(lvl.color()));
        }

    }

    fn sec_game(&mut self, ui: &mut egui::Ui) {
        // ---- game
        ui.horizontal(|ui| {
            ui.label("Game:");
            match &self.game {
                Some(g) => ui.label(RichText::new(g.display().to_string()).color(Level::Good.color())),
                None if self.searching => ui.label(RichText::new("searching your drives...").color(Level::Note.color())),
                None => ui.label(RichText::new(format!("not found: browse to {GAME_EXE}")).color(Level::Warn.color())),
            };
        });
        if let Some(g) = self.game.clone() {
            if self.tested.as_ref().is_none_or(|(p, _)| *p != g) {
                self.tested = Some((g.clone(), tested_build(&g)));
            }
            if self.tested.as_ref().is_some_and(|(_, t)| *t) {
                ui.label(RichText::new("✔ The build the settings were tested on (checked by SHA-256).").color(Level::Good.color()));
            } else {
                ui.label(RichText::new("A different build from the tested one: it may behave differently. Please say which build in feedback.").color(Level::Warn.color()));
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Browse for the game...").clicked()
                && let Some(p) = rfd::FileDialog::new().set_title(format!("Find {GAME_EXE}")).add_filter("Game", &["exe"]).pick_file()
            {
                let named = p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(GAME_EXE));
                if named || p.parent().and_then(game_in).is_some() {
                    self.game = Some(p);
                    save_paths(&self.game, &self.emu);
                } else {
                    self.log.push(format!("That is not the game: pick {GAME_EXE} (or its renamed copy) in the game's folder."));
                }
            }
            if ui.add_enabled(!self.searching, egui::Button::new("Search again")).clicked() {
                self.start_search();
            }
            if self.searching {
                ui.spinner();
            }
        });
        if self.found.len() > 1 {
            ui.label("More than one copy found, pick one:");
            for p in self.found.clone() {
                let sel = self.game.as_ref() == Some(&p);
                if ui.radio(sel, p.display().to_string()).clicked() {
                    self.game = Some(p);
                    save_paths(&self.game, &self.emu);
                }
            }
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Emulator").strong());
        let using_builtin = self.emu.is_some() && self.emu == self.builtin;
        ui.horizontal(|ui| {
            if ui.radio(using_builtin, "Built-in (recommended)").clicked() && !using_builtin {
                match &self.builtin {
                    Some(b) => {
                        self.emu = Some(b.clone());
                        save_paths(&self.game, &self.emu);
                        self.log.push("Now using the built-in emulator.".into());
                    }
                    None => self.log.push("The built-in emulator could not be unpacked (see the first lines of the log).".into()),
                }
            }
            if using_builtin {
                ui.label(RichText::new("✔ in use").color(Level::Good.color()));
            }
        });
        ui.horizontal(|ui| {
            let using_custom = self.emu.is_some() && !using_builtin;
            if ui.radio(using_custom, "My own victory.exe (for testing other builds)").clicked() && !using_custom {
                match &self.custom {
                    Some(c) => {
                        self.emu = Some(c.clone());
                        save_paths(&self.game, &self.emu);
                        self.log.push(format!("Now using {}.", c.display()));
                    }
                    None => self.log.push("Pick your own victory.exe with Browse first.".into()),
                }
            }
            if using_custom {
                ui.label(RichText::new("✔ in use").color(Level::Good.color()));
            }
        });
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            match &self.custom {
                Some(c) => ui.label(RichText::new(c.display().to_string()).color(Color32::GRAY)),
                None => ui.label(RichText::new("none picked").color(Color32::GRAY)),
            };
            if ui.button("Browse...").clicked()
                && let Some(p) = rfd::FileDialog::new().set_title("Find victory.exe").add_filter("Emulator", &["exe"]).pick_file()
            {
                self.log.push(format!("Now using {}.", p.display()));
                self.custom = Some(p.clone());
                self.emu = Some(p);
                save_paths(&self.game, &self.emu);
            }
        });

    }

    fn sec_req(&mut self, ui: &mut egui::Ui) {
        // ---- requirements
        let list = needs(&self.specs, self.emu.as_deref());
        let busy = self.busy;
        let mut clicked = None;
        egui::Grid::new("needs").num_columns(4).spacing([16.0, 6.0]).show(ui, |ui| {
            for n in &list {
                ui.label(RichText::new(n.name).strong());
                ui.label(n.why);
                if !n.needed {
                    ui.label(RichText::new("not needed").color(Color32::GRAY));
                    ui.label("");
                } else {
                    if n.have {
                        ui.label(RichText::new("ready").color(Level::Good.color()));
                    } else {
                        ui.label(RichText::new("missing").color(Level::Warn.color()));
                    }
                    if ui.add_enabled(!busy, egui::Button::new(if n.have { "Get again" } else { "Get" })).clicked() {
                        clicked = Some(n.job);
                    }
                }
                ui.end_row();
            }
        });
        if let Some(j) = clicked {
            self.run_jobs(vec![j]);
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new(RichText::new("Get everything missing").strong())).clicked() {
                let missing: Vec<&'static str> = list.iter().filter(|n| n.needed && !n.have).map(|n| n.job).collect();
                if missing.is_empty() {
                    self.log.push("Everything needed is already here.".into());
                }
                self.run_jobs(missing);
            }
            if busy {
                ui.spinner();
                ui.label("working...");
            }
        });
        ui.label(RichText::new("Downloads come from Microsoft and from NVIDIA's and AMD's own GitHub pages.").color(Color32::GRAY));

    }

    fn sec_settings(&mut self, ui: &mut egui::Ui) {
        // ---- settings
        let c = &mut self.choice;
        let r = &self.rec;
        let tag = |same: bool| if same { RichText::new("recommended").color(Level::Good.color()) } else { RichText::new("changed").color(Level::Warn.color()) };
        egui::Grid::new("settings").num_columns(3).spacing([20.0, 6.0]).show(ui, |ui| {
            ui.label("Console profile");
            egui::ComboBox::from_id_salt("console").selected_text(if c.series_s { "Series S (faster)" } else { "Series X (sharper, more memory)" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut c.series_s, true, "Series S (faster)");
                ui.selectable_value(&mut c.series_s, false, "Series X (sharper, more memory)");
            });
            ui.label(tag(c.series_s == r.series_s));
            ui.end_row();

            ui.label("DLSS");
            egui::ComboBox::from_id_salt("dlss").selected_text(c.dlss).show_ui(ui, |ui| {
                for m in DLSS_MODES {
                    ui.selectable_value(&mut c.dlss, m, m);
                }
            });
            ui.label(tag(c.dlss == r.dlss));
            ui.end_row();

            ui.label("Frame generation");
            egui::ComboBox::from_id_salt("fg").selected_text(if c.framegen == 0 { "off".to_string() } else { format!("{}x", c.framegen) }).show_ui(ui, |ui| {
                ui.selectable_value(&mut c.framegen, 0, "off");
                for n in 2..=4 {
                    ui.selectable_value(&mut c.framegen, n, format!("{n}x"));
                }
            });
            ui.label(tag(c.framegen == r.framegen));
            ui.end_row();

            ui.label("Frame generation type");
            egui::ComboBox::from_id_salt("fgt").selected_text(c.fg_type).show_ui(ui, |ui| {
                for t in FG_TYPES {
                    ui.selectable_value(&mut c.fg_type, t, t);
                }
            });
            ui.label(tag(c.fg_type == r.fg_type));
            ui.end_row();

            if !c.series_s {
                ui.label("Series X resolution");
                egui::ComboBox::from_id_salt("res").selected_text(c.res).show_ui(ui, |ui| {
                    for t in RESOLUTIONS {
                        ui.selectable_value(&mut c.res, t, t);
                    }
                });
                ui.label(tag(c.res == r.res));
                ui.end_row();
            }

            ui.label("Frame rate cap");
            egui::ComboBox::from_id_salt("fps").selected_text(if c.fps >= 1000 { "none".to_string() } else { c.fps.to_string() }).show_ui(ui, |ui| {
                for f in FPS_CAPS {
                    ui.selectable_value(&mut c.fps, f, if f >= 1000 { "none".to_string() } else { f.to_string() });
                }
            });
            ui.label(tag(c.fps == r.fps));
            ui.end_row();

            ui.label("Display size");
            ui.text_edit_singleline(&mut c.display);
            ui.label(tag(c.display == r.display));
            ui.end_row();

            ui.label("Mod menu");
            let text = if c.mod_menu { "on: F4 in game opens it" } else { "off" };
            ui.checkbox(&mut c.mod_menu, text);
            ui.label(tag(c.mod_menu == r.mod_menu));
            ui.end_row();

            ui.label("Strand hair (slower)");
            ui.checkbox(&mut c.hair, "hair and every head drawn (~18% fewer fps)");
            ui.label(tag(c.hair == r.hair));
            ui.end_row();

            ui.label("Game network");
            let text = if c.net { "on: the game itself reaches the internet (for multiplayer mods)" } else { "off: the game stays offline" };
            ui.checkbox(&mut c.net, text)
                .on_hover_text("VICTORY_NET=1. Only multiplayer mods that use the game's own connection need it; mods with their own connection work without it.");
            ui.label(tag(c.net == r.net));
            ui.end_row();

            ui.label("Ray tracing");
            let text = if c.ray_tracing { "on: ray-traced light and reflections (slower; needs RTX)" } else { "off" };
            if ui
                .checkbox(&mut c.ray_tracing, text)
                .on_hover_text("VICTORY_HW_RT=1: the game's ray tracing on your card's RT cores. Its shaders load once the first time (Preload, then PLAY; about 30 minutes), kept beside the others: turning it off again needs no new preload.")
                .changed()
            {
                save_keys(&["ray_tracing"], if c.ray_tracing { vec!["ray_tracing=1".into()] } else { Vec::new() });
            }
            ui.label(tag(c.ray_tracing == r.ray_tracing));
            ui.end_row();
        });
        if c.dlss == "off" && c.framegen > 0 {
            ui.label(RichText::new("Frame generation needs DLSS on: it will stay off.").color(Level::Warn.color()));
        }
        if ui.button("Back to recommended").clicked() {
            self.choice = self.rec.clone();
            save_keys(&["ray_tracing"], Vec::new());
        }
        ui.label(RichText::new("Saved into the emulator's F1 menu when you press Play; F1 in the game still changes them.").color(Color32::GRAY));
        ui.add_space(8.0);
        self.picture_row(ui);
        if ui
            .checkbox(&mut self.show_console, "Show the emulator's console window (for troubleshooting)")
            .on_hover_text("Off: the emulator runs without a window of its own; its log is in the logs folder, and the preload shows here.")
            .changed()
        {
            save_keys(&["console"], if self.show_console { vec!["console=1".into()] } else { Vec::new() });
        }
    }

    fn sec_more(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Project page:");
            ui.hyperlink_to(REPO, REPO);
            if ui.button("📋 Copy link").on_hover_text("Copies the GitHub link: paste it in your browser").clicked() {
                ui.ctx().copy_text(REPO.to_string());
                self.log.push(format!("Copied {REPO}: paste it in your browser."));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Support:");
            if ui.add(egui::Button::new(RichText::new("\u{2615} Buy me a coffee").color(Color32::WHITE)).fill(KOFI_RED)).on_hover_text(KOFI).clicked() {
                open_link(KOFI);
                self.log.push(format!("Opened {KOFI} in your browser. Thank you!"));
            }
            if ui.button("📋 Copy link").on_hover_text("Copies the Ko-fi link: paste it in your browser").clicked() {
                ui.ctx().copy_text(KOFI.to_string());
                self.log.push(format!("Copied {KOFI}: paste it in your browser."));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Mirror:");
            ui.hyperlink_to(HUB, HUB);
            if ui.button("📋 Copy mirror link").clicked() {
                ui.ctx().copy_text(HUB.to_string());
                self.log.push(format!("Copied {HUB}: paste it in your browser."));
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Copy PC info").on_hover_text("Your PC and settings, for feedback").clicked() {
                ui.ctx().copy_text(self.pc_report());
                self.log.push("PC info copied.".into());
            }
            if ui.button("Open logs folder").clicked() {
                let logs = victory_home().join("logs");
                let _ = std::fs::create_dir_all(&logs);
                let _ = Command::new("explorer").arg(logs).spawn();
            }
        });
        ui.label(RichText::new("Known: up to ~2,000 skipped draws outdoors, a speckled shiny bed indoors in daylight, a white flash on the neck now and then. Fixes are in progress.").color(Level::Note.color()));
    }

    /// The mods folder the community's installers use for VIctory and its forks (ViceHook's,
    /// Kerosene's): `%LOCALAPPDATA%\victory\mods`. It outlives launcher updates; the emulator also
    /// reads `mods` beside victory.exe.
    fn mods_folder(&self) -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(|l| PathBuf::from(l).join("victory").join("mods"))
    }

    /// The folder of the victory.exe in use: where VISE and proxy DLLs go.
    fn emulator_folder(&self) -> Option<PathBuf> {
        self.emu.as_ref().or(self.builtin.as_ref()).and_then(|e| e.parent()).map(Path::to_path_buf)
    }

    fn open_folder(&mut self, dir: Option<PathBuf>, what: &str) {
        match dir {
            Some(dir) => {
                let _ = std::fs::create_dir_all(&dir);
                let _ = Command::new("explorer").arg(&dir).spawn();
                self.log.push(format!("{what}: {}", dir.display()));
            }
            None => self.log.push("Locate victory.exe first (Game and emulator).".into()),
        }
    }

    /// The first time a list section opens: PortWatch's list (the saved copy, then a fresh one)
    /// and the other emulators on this PC.
    fn start_lists(&mut self) {
        if !self.mods_started {
            self.mods_started = true;
            self.mods = mods::cached().unwrap_or_default();
            self.fetch_mods();
        }
        if !self.others_started {
            self.others_started = true;
            self.find_others();
        }
    }

    /// Fetches PortWatch's mod list in the background (`Msg::Mods`).
    fn fetch_mods(&mut self) {
        if self.mods_loading {
            return;
        }
        self.mods_loading = true;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Mods(mods::fetch()));
            ctx.request_repaint();
        });
    }

    /// Looks for other emulators on this PC in the background (`Msg::Others`), ours left out.
    fn find_others(&mut self) {
        if self.others_searching {
            return;
        }
        self.others_searching = true;
        let mut skip: Vec<PathBuf> = launcher_file().parent().map(Path::to_path_buf).into_iter().collect();
        skip.extend(self.emulator_folder());
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Others(mods::find_others(specs::fixed_drives(), &skip)));
            ctx.request_repaint();
        });
    }

    /// Where a list comes from, credited first.
    fn credit(ui: &mut egui::Ui, what: &str) {
        egui::Frame::group(ui.style()).fill(Level::Note.color().gamma_multiply(0.15)).inner_margin(10.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{what} list from")).strong());
                if ui.link(RichText::new("PortWatch").strong()).on_hover_text(mods::SOURCE).clicked() {
                    open_link(mods::SOURCE);
                }
                ui.label("(portwatch-vi.xyz). Thank you to PortWatch, and to every author below.");
            });
            ui.label(
                RichText::new("Each one is its authors' own work, with its own licence. Open its page to read how to install it, and only install what you trust.")
                    .color(Color32::GRAY),
            );
        });
    }

    fn sec_mods(&mut self, ui: &mut egui::Ui) {
        self.start_lists();
        Self::credit(ui, "Mod");
        ui.add_space(6.0);
        let mut open_mods = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Mods load here as on LarpCity and vodka: put a mod's .dll or .asi files in the mods folder.");
            open_mods = ui.button("\u{1F4C2} Open mods folder").clicked();
        });
        if open_mods {
            self.open_folder(self.mods_folder(), "Mods folder");
        }
        ui.label(
            RichText::new("Files that replace the game's own go in mods\\game. A multiplayer mod may ask for Game network (Settings). Script hooks and their scripts: the next section.")
                .color(Color32::GRAY),
        );
        ui.add_space(6.0);
        self.others_box(ui);
        ui.add_space(6.0);
        self.mod_list(ui, false);
    }

    /// Other emulators on this PC: their mods load in ours where they are, each one on or off.
    fn others_box(&mut self, ui: &mut egui::Ui) {
        // Those found with something to load, then saved ones this search has not reached.
        let mut rows: Vec<mods::Other> = self.others.iter().filter(|o| o.mods > 0 || o.vise).cloned().collect();
        for p in &self.bridge {
            if !rows.iter().any(|o| &o.exe == p)
                && p.is_file()
                && let Some(o) = mods::describe(p)
            {
                rows.push(o);
            }
        }
        let quiet = self.others.iter().filter(|o| o.mods == 0 && !o.vise).count();
        let (mut look, mut toggles, mut open) = (false, Vec::new(), None);
        egui::Frame::group(ui.style()).inner_margin(10.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Mods you installed for other emulators").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    look = ui.add_enabled(!self.others_searching, egui::Button::new("\u{27F3} Look again")).clicked();
                    if self.others_searching {
                        ui.spinner();
                    }
                });
            });
            ui.label(
                RichText::new(
                    "larp, VODKA and other VIctory builds on this PC: their mods load in ours where they are, nothing copied, and VISE beside one of them too. A mod of the same name in our own mods folder wins; a mod made for one emulator only may not run here.",
                )
                .color(Color32::GRAY),
            );
            if rows.is_empty() {
                let text = if self.others_searching {
                    "Looking for larp, VODKA and other VIctory builds on your drives..."
                } else if self.others.is_empty() {
                    "None found on this PC."
                } else {
                    "Found, but with no mods in them yet."
                };
                ui.label(RichText::new(text).color(Color32::GRAY));
            }
            for o in &rows {
                ui.horizontal(|ui| {
                    let mut on = self.bridge.contains(&o.exe);
                    if ui.checkbox(&mut on, RichText::new(o.kind).strong()).on_hover_text("Load its mods in ours").changed() {
                        toggles.push((o.exe.clone(), on));
                    }
                    ui.label(RichText::new(o.exe.display().to_string()).monospace().size(12.0));
                    let mut facts = vec![format!("{} mod(s)", o.mods)];
                    if o.vise {
                        facts.push("VISE".into());
                    }
                    ui.label(RichText::new(facts.join("  \u{00B7}  ")).color(Color32::GRAY));
                    if ui.small_button("\u{1F4C2}").on_hover_text("Open its folder").clicked() {
                        open = o.exe.parent().map(Path::to_path_buf);
                    }
                });
            }
            if quiet > 0 && !rows.is_empty() {
                ui.label(RichText::new(format!("{quiet} more found with no mods in them.")).size(12.0).color(Color32::GRAY));
            }
        });
        if look {
            self.find_others();
        }
        if !toggles.is_empty() {
            for (exe, on) in toggles {
                self.bridge.retain(|p| p != &exe);
                self.bridge_off.retain(|p| p != &exe);
                self.log.push(format!("{} {}: its mods {} in ours.", if on { "Using" } else { "Not using" }, exe.display(), if on { "load" } else { "no longer load" }));
                if on {
                    self.bridge.push(exe);
                } else {
                    self.bridge_off.push(exe);
                }
            }
            save_list("bridge", &self.bridge);
            save_list("bridge_off", &self.bridge_off);
        }
        if open.is_some() {
            self.open_folder(open, "Folder");
        }
    }

    fn sec_scripts(&mut self, ui: &mut egui::Ui) {
        self.start_lists();
        Self::credit(ui, "Script hook");
        ui.add_space(6.0);
        let (mut open_mods, mut open_emu) = (false, false);
        egui::Grid::new("script_hooks").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label(RichText::new("ViceHook").strong());
            ui.vertical(|ui| {
                ui.label("ViceHook.dll and its .asi scripts go in the mods folder, its Lua scripts in mods\\scripts\\<name>. Its install.bat finds that folder by itself.");
                open_mods = ui.button("\u{1F4C2} Open mods folder").clicked();
            });
            ui.end_row();
            ui.label(RichText::new("VISE").strong());
            ui.vertical(|ui| {
                ui.label("Its files go beside victory.exe: Luau scripts in its scripts folder, plugins in plugins. VISE already beside larp or VODKA loads from there when that emulator is ticked under Mods.");
                open_emu = ui.button("\u{1F4C2} Open emulator folder").clicked();
            });
            ui.end_row();
            ui.label(RichText::new("Others").strong());
            ui.label("Audacity's mod loader, the modding SDK's runtime and other .dll or .asi script mods go in the mods folder too. Script Hook VI's shvi_core.dll loads when VICTORY_LOAD_DLLS names it.");
            ui.end_row();
        });
        ui.label(RichText::new("ViceMenu opens with F4, as our mod menu does: if both open, turn ours off in Settings (Mod menu).").color(Level::Warn.color()));
        if open_mods {
            self.open_folder(self.mods_folder(), "Mods folder");
        }
        if open_emu {
            self.open_folder(self.emulator_folder(), "Emulator folder");
        }
        ui.add_space(6.0);
        self.mod_list(ui, true);
    }

    /// PortWatch's list with its filters: the script hooks (`scripts`), or every other category.
    fn mod_list(&mut self, ui: &mut egui::Ui, scripts: bool) {
        // Mods: every category but launchers and script hooks; Scripts: the script hooks.
        let in_list = |m: &mods::Mod| if scripts { m.category == "hooks" } else { m.category != "hooks" && m.category != "launchers" };
        let (mut refresh, mut open): (bool, Option<String>) = (false, None);
        /// A card's Install buttons, done after the list is drawn.
        enum Act {
            Check(mods::Mod),
            Go(String),
            Cancel(String),
            Remove(String),
        }
        let mut acts: Vec<Act> = Vec::new();
        let running = self.running();
        let view = if scripts { &mut self.scripts_view } else { &mut self.mods_view };
        let (all_mods, loading) = (&self.mods, self.mods_loading);
        let (inst, installed, notes) = (&self.inst, &self.installed, &self.inst_note);

        // Filters.
        if !scripts {
            ui.horizontal_wrapped(|ui| {
                let all = all_mods.iter().filter(|m| in_list(m)).count();
                if ui.selectable_label(view.category.is_none(), format!("All {all}")).clicked() {
                    view.category = None;
                    view.shown = MODS_PAGE;
                }
                for (id, name) in mods::CATEGORIES {
                    if id == "hooks" || id == "launchers" {
                        continue;
                    }
                    let n = all_mods.iter().filter(|m| m.category == id || (id == "other" && !mods::CATEGORIES.iter().any(|(k, _)| *k == m.category))).count();
                    if n == 0 {
                        continue;
                    }
                    let on = view.category == Some(id);
                    let text = RichText::new(format!("{name} {n}")).color(if on { Color32::WHITE } else { category_color(id) });
                    if ui.selectable_label(on, text).clicked() {
                        view.category = if on { None } else { Some(id) };
                        view.shown = MODS_PAGE;
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label("\u{1F50D}");
            let search = ui.add(egui::TextEdit::singleline(&mut view.query).hint_text("Search name, author or text").desired_width(260.0));
            if search.changed() {
                view.shown = MODS_PAGE;
            }
            egui::ComboBox::from_id_salt(if scripts { "scripts_sort" } else { "mods_sort" }).selected_text(view.sort.name()).show_ui(ui, |ui| {
                for s in ModSort::ALL {
                    ui.selectable_value(&mut view.sort, s, s.name());
                }
            });
            refresh = ui.add_enabled(!loading, egui::Button::new("\u{27F3} Refresh")).clicked();
            if loading {
                ui.spinner();
                ui.label("Getting the list...");
            }
        });
        if let Some(note) = &self.mods_note {
            ui.label(RichText::new(note).color(Level::Warn.color()));
        }
        ui.add_space(4.0);

        // The list.
        let query = view.query.trim().to_lowercase();
        let mut list: Vec<&mods::Mod> = all_mods
            .iter()
            .filter(|m| in_list(m))
            .filter(|m| match view.category {
                None => true,
                Some("other") => m.category == "other" || !mods::CATEGORIES.iter().any(|(k, _)| *k == m.category),
                Some(c) => m.category == c,
            })
            .filter(|m| query.is_empty() || [&m.name, &m.author, &m.description].iter().any(|t| t.to_lowercase().contains(&query)))
            .collect();
        match view.sort {
            ModSort::Popular => list.sort_by(|a, b| b.stars.cmp(&a.stars).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))),
            ModSort::Trending => list.sort_by(|a, b| b.trending.cmp(&a.trending).then(b.stars.cmp(&a.stars))),
            ModSort::Newest => list.sort_by(|a, b| b.listed.cmp(&a.listed)),
        }
        if list.is_empty() && !loading {
            let what = if scripts { "script hook" } else { "mod" };
            ui.label(RichText::new(if all_mods.is_empty() { "No list yet: press Refresh.".to_string() } else { format!("No {what} matches.") }).color(Color32::GRAY));
        }
        for m in list.iter().take(view.shown) {
            egui::Frame::group(ui.style()).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&m.name).size(17.0).strong());
                    ui.label(RichText::new(format!("by {}", m.author)).color(Color32::GRAY));
                    if let Some(tag) = installed.get(&m.id) {
                        ui.label(RichText::new(format!("\u{2714} installed {tag}")).color(Level::Good.color()).strong());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let tag = format!(" {} ", mods::category_name(&m.category));
                        ui.label(RichText::new(tag).background_color(category_color(&m.category)).color(Color32::BLACK).strong().size(12.0));
                        if m.stars > 0 {
                            ui.label(RichText::new(format!("\u{2605} {}", m.stars)).color(Color32::from_rgb(240, 200, 80)));
                        }
                    });
                });
                if !m.description.is_empty() {
                    ui.label(short(&m.description, 240));
                }
                let mut facts: Vec<String> = Vec::new();
                for (port, yes, asked) in m.works.iter().take(3) {
                    facts.push(format!("worked on {port} for {yes} of {asked}"));
                }
                if !m.release.is_empty() {
                    facts.push(format!("release {}", m.release));
                }
                if !m.licence.is_empty() {
                    facts.push(m.licence.clone());
                }
                if !m.language.is_empty() {
                    facts.push(m.language.clone());
                }
                if !facts.is_empty() {
                    ui.label(RichText::new(facts.join("  \u{00B7}  ")).size(12.0).color(Color32::GRAY));
                }
                ui.horizontal(|ui| {
                    let github = install::repo_of(&m.repo_url).is_some();
                    match inst.get(&m.id) {
                        Some(Inst::Checking) => {
                            ui.spinner();
                            ui.label("Looking at its latest release...");
                        }
                        Some(Inst::Working) => {
                            ui.spinner();
                            ui.label("Working...");
                        }
                        Some(Inst::Ready(_)) => {}
                        None => {
                            let have = installed.contains_key(&m.id);
                            let label = if have { "\u{27F3} Update" } else { "\u{2B07} Install" };
                            let hover = if running {
                                "Close the game first: its mods are in use."
                            } else if !github {
                                "Only mods published on GitHub install from here: open its page."
                            } else {
                                "Downloads its latest release from GitHub, checks it, and puts its files where the emulator loads them."
                            };
                            let b = egui::Button::new(RichText::new(label).strong()).fill(Level::Good.color().gamma_multiply(0.35));
                            if ui.add_enabled(github && !running, b).on_hover_text(hover).on_disabled_hover_text(hover).clicked() {
                                acts.push(Act::Check(mods::Mod::clone(m)));
                            }
                            if have && ui.add_enabled(!running, egui::Button::new("Remove")).on_hover_text("Takes its files out and puts back any it replaced").clicked() {
                                acts.push(Act::Remove(m.id.clone()));
                            }
                        }
                    }
                    let pw = m.portwatch_url();
                    if ui.button("PortWatch page").on_hover_text(&pw).clicked() {
                        open = Some(pw);
                    }
                    let source = if m.repo_url.starts_with("https://github.com/") { "GitHub" } else { "Source" };
                    if ui.button(source).on_hover_text(&m.repo_url).clicked() {
                        open = Some(m.repo_url.clone());
                    }
                    if ui.small_button("\u{1F4CB}").on_hover_text("Copy the source link").clicked() {
                        ui.ctx().copy_text(m.repo_url.clone());
                    }
                });
                if inst.get(&m.id).is_none()
                    && let Some((ok, note)) = notes.get(&m.id)
                {
                    let color = if *ok { Level::Good.color() } else { Level::Bad.color() };
                    ui.label(RichText::new(note).color(color).strong());
                }
                if let Some(Inst::Ready(p)) = inst.get(&m.id) {
                    egui::Frame::group(ui.style()).fill(Level::Note.color().gamma_multiply(0.15)).inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let what = if p.is_program() {
                            format!("Download and start {} {}: {}. It is a program or setup of its own, and installs itself.", m.name, p.tag, p.summary())
                        } else {
                            format!("Download and install {} {}: {}, from GitHub, checked by its SHA-256.", m.name, p.tag, p.summary())
                        };
                        ui.label(what);
                        if !p.before.is_empty() {
                            ui.label(RichText::new("It needs these first, so they are installed before it:").strong());
                            for (line, _) in &p.before {
                                ui.label(format!("\u{2022} {line}"));
                            }
                        }
                        for (ok, note) in &p.notes {
                            let (mark, color) = if *ok { ("\u{2714}", Level::Good.color()) } else { ("\u{26A0}", Level::Warn.color()) };
                            ui.label(RichText::new(format!("{mark} {note}")).color(color));
                        }
                        ui.horizontal(|ui| {
                            let go = if p.is_program() {
                                "Yes, download and start"
                            } else if p.before.is_empty() {
                                "Yes, install"
                            } else {
                                "Yes, install them all"
                            };
                            if ui.button(RichText::new(go).strong()).clicked() {
                                acts.push(Act::Go(m.id.clone()));
                            }
                            if ui.button("Cancel").clicked() {
                                acts.push(Act::Cancel(m.id.clone()));
                            }
                        });
                    });
                }
            });
            ui.add_space(4.0);
        }
        if list.len() > view.shown {
            let left = list.len() - view.shown;
            if ui.button(format!("Show more ({left} more)")).clicked() {
                view.shown += MODS_PAGE;
            }
        }
        if refresh {
            self.fetch_mods();
        }
        if let Some(url) = open {
            open_link(&url);
            self.log.push(format!("Opened {url} in your browser."));
        }
        for a in acts {
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            match a {
                Act::Check(m) => {
                    self.inst.insert(m.id.clone(), Inst::Checking);
                    // What it needs is looked up in the whole list, and against what is beside victory.exe.
                    let (catalogue, emu) = (self.mods.clone(), self.emulator_folder());
                    std::thread::spawn(move || {
                        let plan = install::plan_all(&m, &catalogue, emu.as_deref());
                        let _ = tx.send(Msg::Plan(m.id, plan));
                        ctx.request_repaint();
                    });
                }
                Act::Go(id) => {
                    let Some(Inst::Ready(mut plan)) = self.inst.remove(&id) else { continue };
                    let (Some(mods), Some(emu)) = (self.mods_folder(), self.emulator_folder()) else {
                        self.log.push("Locate victory.exe first (Game and emulator).".into());
                        continue;
                    };
                    let first = std::mem::take(&mut plan.before);
                    for (_, p) in &first {
                        self.log.push(format!("{}: downloading {} (needed by {id})...", p.id, p.summary()));
                        self.inst.insert(p.id.clone(), Inst::Working);
                    }
                    self.log.push(format!("{id}: downloading {}...", plan.summary()));
                    self.inst.insert(id.clone(), Inst::Working);
                    std::thread::spawn(move || {
                        // What it needs first, in order; it is not installed if one of them fails.
                        let mut failed = None;
                        for (_, p) in &first {
                            if failed.is_some() {
                                let _ = tx.send(Msg::Installed(p.id.clone(), Err(format!("not installed: {} failed first", failed.as_ref().unwrap_or(&String::new())))));
                                continue;
                            }
                            let r = install::install(p, &mods, &emu);
                            if r.is_err() {
                                failed = Some(p.id.clone());
                            }
                            let _ = tx.send(Msg::Installed(p.id.clone(), r));
                            ctx.request_repaint();
                        }
                        let r = match &failed {
                            Some(need) => Err(format!("{need}, which it needs, could not be installed, so it was not installed either")),
                            None => install::install(&plan, &mods, &emu),
                        };
                        let _ = tx.send(Msg::Installed(id, r));
                        ctx.request_repaint();
                    });
                }
                Act::Cancel(id) => {
                    self.inst.remove(&id);
                }
                Act::Remove(id) => {
                    self.inst.insert(id.clone(), Inst::Working);
                    std::thread::spawn(move || {
                        let r = install::remove(&id);
                        let _ = tx.send(Msg::Installed(id, r));
                        ctx.request_repaint();
                    });
                }
            }
        }
    }

    fn sec_log(&mut self, ui: &mut egui::Ui) {
        // ---- log
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("log").max_height(200.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
                for l in &self.log {
                    ui.label(RichText::new(l).monospace().size(12.0));
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice() -> Choice {
        Choice {
            series_s: true,
            res: "1440",
            dlss: "performance",
            framegen: 2,
            fg_type: "fsr",
            fps: 1000,
            hair: false,
            mod_menu: false,
            net: false,
            ray_tracing: false,
            display: "2560x1440".into(),
        }
    }

    #[test]
    fn play_logs_errors_alone_and_dev_launch_all_it_can() {
        let args = |how| play_args(Path::new("game.exe"), &choice(), how, &[]);
        let has = |a: &[String], set: &str| a.windows(2).any(|w| w[0] == "--set" && w[1] == set);
        for how in [Start::Play, Start::Preload] {
            let a = args(how);
            assert!(PLAY_SETS.iter().all(|s| has(&a, s)), "{how:?}");
            assert!(!DEV_SETS.iter().any(|s| has(&a, s)), "{how:?}");
            assert_eq!(a.contains(&"--preload".to_string()), how == Start::Preload);
        }
        let a = args(Start::Dev);
        assert!(DEV_SETS.iter().all(|s| has(&a, s)));
        assert!(!PLAY_SETS.iter().any(|s| has(&a, s)));
        assert!(!a.contains(&"--preload".to_string()));
    }

    #[test]
    fn the_two_emulators_are_different_builds() {
        assert!(EMULATOR.starts_with(b"MZ") && EMULATOR_DEV.starts_with(b"MZ"));
        assert_ne!(EMULATOR, EMULATOR_DEV);
    }
}
