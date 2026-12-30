//! Scorpion AIO Launcher (WIP): checks the PC, picks settings for it, finds the game,
//! fetches what the emulator needs and starts it. Source in extras/scorpion-launcher of the emulator repository (GPL-3.0-or-later).
#![windows_subsystem = "windows"]

mod engine;
mod install;
mod logo;
mod mods;
mod preload;
mod report;
mod specs;
mod uninstall;
mod update;

use eframe::egui::{self, Color32, RichText};
use engine::{Place, Run};
use specs::{GpuKind, Specs};
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const GAME_EXE: &str = "game_scarlett_master.exe";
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

/// What this version brings, shown under "What's new" (open the first time it starts).
const NEWS: [&str; 6] = [
    "0.3.1: less video memory in use on NVIDIA cards with 8 GB or less. Shaders that were not used for minutes make room for new ones. Dev launch now also notes once a minute what builds up on long drives. Your prepared shaders, saves and mods stay as they are.",
    "0.3.0: a new engine. PLAY and Dev launch now run Scorpion on VODKA's engine, with our own changes for cards with little memory. Thank you to VODKA's authors.",
    "Everything lies in one storage folder: prepared shaders, saves, settings and mods (see Game and emulator). One you already have is found and used as it is, so nothing is prepared twice.",
    "Mods install to where this engine loads them, and the build made for it is picked. Mods of the older Scorpion stay in its own folder: install those you want again from the list.",
    "The game has its own settings menu: F10. The launcher shows the same settings and changes only what you change here.",
    "Questions or ideas? The project has Discussions on GitHub. Something wrong in the game? Start it with Dev launch, then press Report a problem.",
];


fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--uninstall") {
        uninstall::run(launcher_file().parent().unwrap_or(Path::new("")));
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: logo::on_window(egui::ViewportBuilder::default())
            .with_title(format!("Scorpion AIO Launcher {VERSION} (WIP)"))
            .with_inner_size([900.0, 700.0])
            .with_min_inner_size([700.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native("Scorpion AIO Launcher", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

// ---------------------------------------------------------------- settings

/// The choices of the Settings section. All but the console and the keyboard are the game's own
/// menu's (F10), by its names and values.
#[derive(Clone, PartialEq, Debug)]
struct Choice {
    series_s: bool,
    upscaler: String,
    upscaler_mode: String,
    frame_generation: String,
    frame_generator: String,
    frame_rate: String,
    display_mode: String,
    keyboard: bool,
}

impl Choice {
    /// The settings file's keys and their values.
    fn ini(&self) -> [(&'static str, &str); 6] {
        [
            ("upscaler", &self.upscaler),
            ("upscaler_mode", &self.upscaler_mode),
            ("frame_generation", &self.frame_generation),
            ("frame_generator", &self.frame_generator),
            ("frame_rate", &self.frame_rate),
            ("display_mode", &self.display_mode),
        ]
    }

    /// The player's own choices: their settings file and switches in `place`, else `rec`.
    fn of(place: &Place, rec: &Choice, series_s: Option<bool>) -> Choice {
        let mut c = Choice { series_s: series_s.unwrap_or(rec.series_s), keyboard: engine::keyboard(place), ..rec.clone() };
        if let Ok(text) = std::fs::read_to_string(place.settings()) {
            let have = engine::read_settings(&text);
            let get = |k: &str| have.get(k).cloned().unwrap_or_else(|| "default".into());
            c.upscaler = get("upscaler");
            c.upscaler_mode = get("upscaler_mode");
            c.frame_generation = get("frame_generation");
            c.frame_generator = get("frame_generator");
            c.frame_rate = get("frame_rate");
            c.display_mode = get("display_mode");
        }
        c
    }
}

/// What a card of 6 GB or less starts with besides: as tested on one.
const FIRST_ON_SMALL_CARDS: [(&str, &str); 2] = [("texture_detail", "2 levels down"), ("draw_scale", "70%")];

/// How the game is started.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Start {
    /// For playing.
    Play,
    /// [`Start::Play`] once every shader is prepared.
    Preload,
    /// The same program with its console window, the numbers on the picture and a fuller log, for
    /// finding a problem and reporting it.
    Dev,
}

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

const UPSCALERS: [&str; 4] = ["default", "dlss", "fsr", "off"];
const UPSCALER_MODES: [&str; 7] = ["default", "native", "ultra quality", "quality", "balanced", "performance", "ultra performance"];
const FRAME_GENERATIONS: [&str; 5] = ["default", "off", "2x", "3x", "4x"];
const FRAME_GENERATORS: [&str; 3] = ["default", "dlss", "fsr"];
const FRAME_RATES: [&str; 6] = ["default", "20", "30", "40", "60", "120"];
const DISPLAY_MODES: [&str; 3] = ["default", "borderless", "windowed"];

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

/// The card's memory in whole GB.
fn vram_gb(s: &Specs) -> u64 {
    (s.vram_mb + 512) / 1024
}

/// The best settings known for this PC today. A first guess from tests on one RTX 2060:
/// it needs reports from other PCs.
fn recommend(s: &Specs) -> (Choice, Vec<(Level, String)>) {
    let vram = vram_gb(s);
    let mut notes = Vec::new();
    let kind = s.gpu_kind();
    let (series_s, upscaler, framegen, generator) = match kind {
        GpuKind::NvidiaRtx(g) if g >= 40 => (vram < 16, "dlss", "2x", "dlss"),
        GpuKind::NvidiaRtx(_) => (true, "dlss", "2x", "fsr"),
        GpuKind::NvidiaGtx | GpuKind::NvidiaGtxOld | GpuKind::Other => (true, "fsr", "off", "default"),
    };
    let mode = if vram < 10 { "balanced" } else { "quality" };
    match kind {
        GpuKind::NvidiaRtx(g) if g >= 40 => notes.push((Level::Good, "RTX 40/50: DLSS upscaling and DLSS frame generation.".into())),
        GpuKind::NvidiaRtx(_) => notes.push((Level::Good, "RTX card: DLSS upscaling, with AMD FSR frame generation (DLSS frame generation needs RTX 40 or later).".into())),
        GpuKind::NvidiaGtx => notes.push((Level::Warn, "GTX 16 card: no DLSS and no ray tracing. AMD FSR upscales instead. Expect a low frame rate.".into())),
        GpuKind::NvidiaGtxOld => notes.push((Level::Bad, "GTX 10 card or older: it cannot run the game, which draws with mesh shaders these cards lack. A GTX 16 or RTX card is needed.".into())),
        GpuKind::Other => notes.push((Level::Warn, "Not an NVIDIA card: this build has only been tested on NVIDIA. It may not start or may draw wrong.".into())),
    }
    match vram {
        0..=5 => notes.push((Level::Bad, format!("{vram} GB of video memory: below the 6 GB it was tested on."))),
        6..=7 => notes.push((Level::Note, format!("{vram} GB of video memory: the tested size. Series S profile."))),
        _ => notes.push((Level::Good, format!("{vram} GB of video memory."))),
    }
    let ram = s.ram_gb.round() as u64;
    match ram {
        0..=15 => notes.push((Level::Bad, format!("{ram} GB RAM: too little for busy areas. It will likely stall or crash."))),
        16..=30 => notes.push((Level::Warn, format!("{ram} GB RAM: below the 32 GB it was tested on. Close other programs; the page file will be used."))),
        _ => notes.push((Level::Good, format!("{ram} GB RAM."))),
    }
    if s.threads < 12 {
        notes.push((Level::Warn, format!("{} CPU threads: the emulator likes 12 or more (6 cores).", s.threads)));
    }
    let choice = Choice {
        series_s,
        upscaler: upscaler.into(),
        upscaler_mode: mode.into(),
        frame_generation: framegen.into(),
        frame_generator: generator.into(),
        frame_rate: "default".into(),
        display_mode: "default".into(),
        keyboard: true,
    };
    (choice, notes)
}

/// The data folder of the engine Scorpion had until 0.2 (its saves are brought along once).
fn old_data() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    var("VICTORY_DATA_DIR")
        .or_else(|| var("VICTORY_HOME").map(|h| h.join("data")))
        .unwrap_or_else(|| var("LOCALAPPDATA").unwrap_or_default().join("victory").join("data"))
}

/// The storage folder: the one saved, else one made earlier, else a new one where there is room.
fn storage(saved: Option<PathBuf>, say: &mut Vec<String>) -> Place {
    if let Some(s) = saved {
        if s.is_dir() {
            return Place::new(s);
        }
        say.push(format!("The storage folder {} is not there (is its drive connected?).", s.display()));
    }
    let drives = specs::fixed_drives();
    if let Some(p) = engine::find(&drives) {
        say.push(format!("Found your storage folder {}: its shaders, saves, settings and mods are used as they are.", p.root.display()));
        return p;
    }
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default());
    engine::default_place(&local, &drives, engine::free)
}

/// Puts the carried build into `place`, and the older Scorpion's saves if it has none. Returns the program.
fn settle(place: &Place, say: &mut Vec<String>) -> Option<PathBuf> {
    let exe = match engine::unpack(place) {
        Ok(p) => Some(p),
        Err(e) => {
            say.push(format!("Could not put the emulator into {}: {e}", place.play().display()));
            Some(place.exe()).filter(|p| p.is_file())
        }
    };
    match engine::bring_saves(place, &old_data()) {
        Ok(0) => {}
        Ok(n) => say.push(format!("Your saves of the older Scorpion were copied here ({n} files; the old ones stay where they are).")),
        Err(e) => say.push(format!("Could not copy the older Scorpion's saves: {e}")),
    }
    exe
}

/// The storage folder a player means by `dir`: itself, or the one its `cache` or `play` folder is in.
fn storage_of(dir: &Path) -> Place {
    let inner = dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("cache") || n.eq_ignore_ascii_case("play"));
    match dir.parent().filter(|_| inner).map(Place::new) {
        Some(p) if p.prepared().is_some() || p.exe().is_file() => p,
        _ => Place::new(dir),
    }
}

/// Starts the game. Its log is `log`: written by the engine itself if it has a console `window`.
fn start_game(run: &Run, log: &Path, window: bool) -> std::io::Result<Child> {
    let mut c = run.command(run.play_args());
    if window {
        c.env("LARP_LOG_FILE", log).creation_flags(NEW_CONSOLE);
    } else {
        // With no window it has no one to answer its questions either, so its input is empty.
        let out = std::fs::File::create(log)?;
        c.stdout(out.try_clone()?).stderr(out).stdin(Stdio::null()).creation_flags(NO_WINDOW);
    }
    c.spawn()
}

/// Starts preparing every shader; how far it is comes back as [`Msg::Progress`].
fn start_preparing(run: &Run, log: &Path, tx: Sender<Msg>, ctx: egui::Context) -> std::io::Result<Child> {
    let mut child = run
        .command(run.prepare_args())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(log)?)
        .creation_flags(NO_WINDOW)
        .spawn()?;
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let m = match preload::counted(&line) {
                    Some((done, total)) => Msg::Progress(done, total),
                    None if line.trim().is_empty() => continue,
                    None => Msg::Line(line),
                };
                let _ = tx.send(m);
                ctx.request_repaint();
            }
        });
    }
    Ok(child)
}

// ---------------------------------------------------------------- saved paths

fn launcher_file() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ScorpionLauncher").join("launcher.txt")
}

/// The game, the player's own build of the engine and the storage folder, as saved.
fn load_paths() -> (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) {
    let get = |k: &str| load_list(k).into_iter().next();
    (get("game").filter(|p| p.is_file()), get("engine").filter(|p| p.is_file()), get("storage"))
}

/// The console profile last chosen (`console_profile` in launcher.txt).
fn console_saved() -> Option<bool> {
    let text = std::fs::read_to_string(launcher_file()).unwrap_or_default();
    text.lines().find_map(|l| match l.trim() {
        "console_profile=series-s" => Some(true),
        "console_profile=series-x" => Some(false),
        _ => None,
    })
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
    /// Shaders prepared so far, of how many.
    Progress(u64, u64),
    /// A newer release is on GitHub.
    UpdateFound(update::Release),
    /// Its setup is downloaded and its SHA-256 checked.
    UpdateReady(PathBuf),
    UpdateFailed(String),
    /// PortWatch's mod list, or why it could not be fetched.
    Mods(Result<Vec<mods::Mod>, String>),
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

/// What a start needs in `play` (the program's folder) and on this PC.
fn needs(s: &Specs, play: Option<&Path>) -> Vec<Need> {
    let have = |id: &str| play.is_some_and(|p| engine::has(id, p));
    let (rtx, rtx40) = match s.gpu_kind() {
        GpuKind::NvidiaRtx(g) => (true, g >= 40),
        _ => (false, false),
    };
    vec![
        Need { name: "Visual C++ runtime", why: "Microsoft's runtime the emulator is built with", have: specs::has_vc_runtime(), needed: true, job: "vc" },
        Need { name: "Direct3D 12 runtime", why: "Microsoft's newer Direct3D 12", have: have("d3d12"), needed: true, job: "d3d12" },
        Need { name: "NVIDIA DLSS", why: "DLSS upscaling (RTX, 56 MB)", have: have("dlss"), needed: rtx, job: "dlss" },
        Need { name: "NVIDIA Streamline", why: "DLSS frame generation (RTX 40 and later)", have: have("streamline"), needed: rtx40, job: "streamline" },
        Need { name: "AMD FSR", why: "FSR upscaling and frame generation (83 MB)", have: have("fsr"), needed: !rtx40, job: "fsr" },
    ]
}

/// Runs one requirement's job.
fn do_job(tx: &Sender<Msg>, ctx: &egui::Context, play: Option<&Path>, job: &str) -> bool {
    if job == "vc" {
        return install_vc(tx, ctx);
    }
    let Some(play) = play else {
        let _ = tx.send(Msg::Line("The emulator has no folder yet: see Game and emulator.".into()));
        return false;
    };
    let _ = tx.send(Msg::Line(format!("Downloading {job} from its maker...")));
    match engine::fetch(job, play) {
        Ok(()) => true,
        Err(e) => {
            let _ = tx.send(Msg::Line(format!("{job}: {e}")));
            false
        }
    }
}

// ---------------------------------------------------------------- the window

struct App {
    specs: Specs,
    rec: Choice,
    notes: Vec<(Level, String)>,
    choice: Choice,
    game: Option<PathBuf>,
    /// Where the emulator, its mods, prepared shaders and saves lie.
    place: Place,
    /// The program in use: the carried one in `place`, or the player's own.
    emu: Option<PathBuf>,
    builtin: Option<PathBuf>,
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
    /// Installs under way, by mod id, and the mods installed from here (id, release tag).
    inst: std::collections::HashMap<String, Inst>,
    /// Each mod's last Install or Remove result: worked, and what it says.
    inst_note: std::collections::HashMap<String, (bool, String)>,
    installed: std::collections::HashMap<String, String>,
    /// How far the shaders are while they are prepared, and since when; and the picture behind it:
    /// one the player picked (preload_picture in launcher.txt), else ours, drawn.
    preload: Option<preload::Progress>,
    preload_start: std::time::Instant,
    picture: Option<PathBuf>,
    picture_tex: Option<egui::TextureHandle>,
    logo: Option<egui::TextureHandle>,
    picture_note: Option<String>,
    /// The emulator's console window shown (console=1 in launcher.txt; hidden by default), a stop
    /// the player asked for (not reported as a crash), and when it is no longer waited for.
    show_console: bool,
    stopped_by_user: bool,
    stop_by: Option<std::time::Instant>,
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
        let (saved_game, custom, saved_place) = load_paths();
        let mut first = vec![format!("Scorpion AIO Launcher {VERSION}: work in progress. Settings are the best known today and need feedback from more PCs.")];
        let place = storage(saved_place, &mut first);
        let builtin = settle(&place, &mut first);
        first.push(format!("Storage folder: {} ({} GB free on its drive).", place.root.display(), engine::free(&place.root) >> 30));
        let emu = custom.clone().or(builtin.clone());
        let local = here().join(GAME_EXE);
        let game = saved_game.or_else(|| local.is_file().then_some(local));
        let installed = install::installed(emu.as_deref().and_then(Path::parent));
        let mut app = App {
            choice: Choice::of(&place, &rec, console_saved()),
            specs,
            rec,
            notes,
            game,
            place,
            emu,
            builtin,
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
            inst: std::collections::HashMap::new(),
            inst_note: std::collections::HashMap::new(),
            installed,
            preload: None,
            preload_start: std::time::Instant::now(),
            picture: load_list("preload_picture").into_iter().next(),
            picture_tex: None,
            logo: logo::texture(ctx),
            picture_note: None,
            show_console: std::fs::read_to_string(launcher_file()).unwrap_or_default().lines().any(|l| l.trim() == "console=1"),
            stopped_by_user: false,
            stop_by: None,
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
        let play = self.emulator_folder();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut all = true;
            for job in jobs {
                let ok = do_job(&tx, &ctx, play.as_deref(), job);
                all &= ok;
                let _ = tx.send(Msg::Line(format!("{job}: {}", if ok { "done" } else { "FAILED (see the lines above)" })));
            }
            let _ = tx.send(Msg::JobDone("requirements".into(), all));
            ctx.request_repaint();
        });
    }

    /// Saves the game, the storage folder and the player's own build in launcher.txt.
    fn save_paths(&self) {
        let mut lines = vec![format!("storage={}", self.place.root.display())];
        if let Some(g) = &self.game {
            lines.push(format!("game={}", g.display()));
        }
        if let Some(e) = self.custom.as_ref().filter(|c| self.emu.as_ref() == Some(*c)) {
            lines.push(format!("engine={}", e.display()));
        }
        save_keys(&["game", "engine", "storage"], lines);
    }

    /// The settings a first start writes: every choice, and what a small card needs besides.
    fn first_settings(&self) -> std::io::Result<()> {
        let mut all = self.choice.ini().to_vec();
        if vram_gb(&self.specs) <= 6 {
            all.extend(FIRST_ON_SMALL_CARDS);
        }
        engine::save_settings(&self.place, &all)
    }

    /// Keeps what changed since `before` in the Settings section, and nothing else.
    fn keep_choice(&mut self, before: &Choice) {
        let now = &self.choice;
        if now.series_s != before.series_s {
            save_keys(&["console_profile"], vec![format!("console_profile={}", if now.series_s { "series-s" } else { "series-x" })]);
        }
        let mut kept = Ok(());
        if now.keyboard != before.keyboard {
            kept = engine::set_keyboard(&self.place, now.keyboard);
        }
        if now.ini() != before.ini() {
            let changed: Vec<_> = now.ini().into_iter().zip(before.ini()).filter(|(a, b)| a != b).map(|(a, _)| a).collect();
            let wrote = if self.place.settings().exists() { engine::save_settings(&self.place, &changed) } else { self.first_settings() };
            kept = kept.and(wrote);
        }
        if let Err(e) = kept {
            self.log.push(format!("Could not save the settings: {e}"));
        }
    }

    fn launch(&mut self, how: Start) {
        let (Some(game), Some(emu)) = (self.game.clone(), self.emu.clone()) else {
            self.log.push("Locate the game first (Game and emulator).".into());
            return;
        };
        if engine::in_use(&emu) {
            self.log.push("The game is already running: close it first.".into());
            return;
        }
        if !self.place.settings().exists()
            && let Err(e) = self.first_settings()
        {
            self.log.push(format!("Could not save the settings: {e}"));
            return;
        }
        self.save_paths();
        let run = Run {
            place: &self.place,
            exe: &emu,
            game: &game,
            series_s: self.choice.series_s,
            rtx: matches!(self.specs.gpu_kind(), GpuKind::NvidiaRtx(_)),
            small_card: vram_gb(&self.specs) <= 8,
            nvidia: self.specs.gpu_kind() != GpuKind::Other,
            // (0: Windows did not say)
            windows_10: (1..22000).contains(&self.specs.win_build),
            dev: how == Start::Dev,
        };
        let started = engine::new_log(&self.place, run.dev).and_then(|log| match how {
            Start::Preload => start_preparing(&run, &log, self.tx.clone(), self.ctx.clone()),
            _ => start_game(&run, &log, self.show_console || run.dev),
        });
        self.stopped_by_user = false;
        self.stop_by = None;
        match started {
            Ok(c) => {
                self.child = Some(c);
                self.started = how;
                self.crashed = None;
                if how == Start::Preload {
                    self.preload_start = std::time::Instant::now();
                    self.preload = Some(preload::Progress::default());
                }
                let what = match how {
                    Start::Play => "The game started in its own window.",
                    Start::Preload => "Preparing the shaders; the game starts after it.",
                    Start::Dev => "Dev launch started: the game, its console window and a fuller log.",
                };
                self.log.push(what.into());
            }
            Err(e) => self.log.push(format!("Could not start {}: {e}", emu.display())),
        }
    }

    fn pc_report(&self) -> String {
        let s = &self.specs;
        let text = std::fs::read_to_string(self.place.settings()).unwrap_or_default();
        let mut own: Vec<String> = engine::read_settings(&text).into_iter().filter(|(_, v)| v != "default").map(|(k, v)| format!("{k}={v}")).collect();
        own.sort();
        format!(
            "Scorpion AIO Launcher {VERSION}\nTested build: {}\nGPU: {} ({} MB)\nCPU: {} ({} threads)\nRAM: {:.0} GB\nWindows: {} (build {})\nDisplay: {}x{}\nSettings: {} | {}\nReport at: {REPO}/issues\n",
            if self.tested.as_ref().is_some_and(|(_, t)| *t) { "yes" } else { "no" },
            s.gpu,
            s.vram_mb,
            s.cpu,
            s.threads,
            s.ram_gb,
            s.win_name,
            s.win_build,
            s.disp_w,
            s.disp_h,
            if self.choice.series_s { "Series S" } else { "Series X" },
            if own.is_empty() { "all default".into() } else { own.join(" | ") }
        )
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
                        self.save_paths();
                    }
                    self.found.push(p);
                }
                Msg::SearchDone => self.searching = false,
                Msg::Progress(done, total) => {
                    if self.preload.is_some() {
                        self.preload = Some(preload::Progress { done, total, elapsed: self.preload_start.elapsed().as_secs_f64() });
                    }
                }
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
                    self.installed = install::installed(self.emulator_folder().as_deref());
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
            self.preload = None;
            self.stop_by = None;
            // The menu in the game may have changed them.
            self.choice = Choice::of(&self.place, &self.rec, Some(self.choice.series_s));
            let prepared = self.started == Start::Preload;
            if std::mem::take(&mut self.stopped_by_user) {
                self.log.push("Stopped. What it made is kept.".into());
            } else if code != 0 && prepared {
                self.log.push(format!("Preparing the shaders ended with code {code:#x}: PLAY makes the rest as you go. Its log is in the logs folder."));
            } else if code != 0 {
                self.crashed = Some(code);
                self.log.push(format!("The emulator ended with code {code:#x}."));
            } else if prepared {
                self.launch(Start::Play);
            } else {
                self.log.push("The game closed.".into());
            }
        }
        if self.child.is_some() {
            if self.stop_by.is_some_and(|t| std::time::Instant::now() >= t) {
                self.end_child();
            }
            self.ctx.request_repaint_after(std::time::Duration::from_millis(1000));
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
            if let Some(t) = &self.logo {
                ui.image((t.id(), egui::vec2(48.0, 48.0)));
            }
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
                ui.label("If it happens again, start it with Dev launch below: that writes down more about why and can make a report.");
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
                step(&mut cols[2], "3", "Something wrong?", "Start it with Dev launch: it writes down more and fills out a report.");
            });
            ui.add_space(10.0);
            let missing: Vec<&'static str> = needs(&self.specs, self.emulator_folder().as_deref()).into_iter().filter(|n| n.needed && !n.have).map(|n| n.job).collect();
            let prepared = self.place.prepared().is_some();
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
                chip(ui, prepared, "Shaders ready", "Shaders are prepared on the first start");
            });
            ui.add_space(12.0);
            let ready = self.game.is_some() && self.emu.is_some() && !self.busy && !self.running() && !self.updating;
            let mut go = None;
            ui.horizontal(|ui| {
                let label = if self.busy { "  Getting ready...  " } else if self.running() { "  Running  " } else { "   PLAY   " };
                let play = egui::Button::new(RichText::new(label).size(30.0).strong().color(Color32::WHITE))
                    .fill(Color32::from_rgb(34, 139, 72))
                    .min_size(egui::vec2(250.0, 64.0));
                if ui.add_enabled(ready, play).on_hover_text("Start playing now. Shaders already prepared are used; new ones are made as you go.").clicked() {
                    go = Some(Start::Play);
                }
                let pre = egui::Button::new(RichText::new("  Preload, then PLAY  ").size(20.0).strong().color(Color32::WHITE))
                    .fill(Color32::from_rgb(40, 90, 160))
                    .min_size(egui::vec2(230.0, 64.0));
                if ui
                    .add_enabled(ready, pre)
                    .on_hover_text("For the first time only: prepares every shader first so play is smooth. Shaders already prepared are kept and not made again. A long wait once (hours on a slow PC); it can be stopped and goes on later.")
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
                        .on_hover_text("Closes the game (it is ended after 10 seconds if it does not answer), or ends the preload. What was made is kept.")
                        .clicked()
                {
                    self.stop_child();
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let dev = egui::Button::new(RichText::new("  Dev launch  ").size(16.0).strong().color(Color32::WHITE)).fill(Color32::from_rgb(120, 84, 24)).min_size(egui::vec2(140.0, 34.0));
                if ui
                    .add_enabled(ready, dev)
                    .on_hover_text("The same emulator with its console window, the numbers on the picture and a fuller log. It uses the same shaders, saves and mods as PLAY, so it needs no preload of its own.")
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
                ui.label(RichText::new("For testing and bug reports: numbers on the picture and a fuller log.").color(Color32::GRAY));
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
            let hint = if prepared {
                "Your prepared shaders are in use: no preload needed. In game: F10 settings, F9 performance."
            } else {
                "New to this build? Press \"Preload, then PLAY\" once: smooth play after. In game: F10 settings, F9 performance."
            };
            ui.label(RichText::new(hint).color(Level::Note.color()));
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
            let sample = preload::Progress { done: 2468, total: 5000, elapsed: 600.0 };
            self.preload_card(ui, &sample);
        });
    }

    /// Asks the game to close, so it writes its saves and shaders to the end; [`App::end_child`] follows if
    /// it does not. Preparing shaders has no window to ask, and each one is kept as it is made.
    fn stop_child(&mut self) {
        let Some(c) = &self.child else { return };
        self.stopped_by_user = true;
        if self.started == Start::Preload {
            self.end_child();
            return;
        }
        let _ = Command::new("taskkill").args(["/PID", &c.id().to_string()]).creation_flags(NO_WINDOW).status();
        self.stop_by = Some(std::time::Instant::now() + std::time::Duration::from_secs(10));
    }

    /// Ends the emulator and what it started: `taskkill /T`.
    fn end_child(&mut self) {
        self.stop_by = None;
        if let Some(c) = &self.child {
            let _ = Command::new("taskkill").args(["/PID", &c.id().to_string(), "/T", "/F"]).creation_flags(NO_WINDOW).status();
        }
    }

    fn send_report(&mut self) {
        match report::make(&self.place.logs(), &self.pc_report(), REPO) {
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
                    self.save_paths();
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
                    self.save_paths();
                }
            }
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Storage folder").strong());
        let free = engine::free(&self.place.root) >> 30;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(self.place.root.display().to_string()).color(Level::Good.color()));
            let color = if free < 10 { Level::Warn.color() } else { Color32::GRAY };
            ui.label(RichText::new(format!("{free} GB free")).color(color));
            if self.place.prepared().is_some() {
                ui.label(RichText::new("\u{2714} prepared shaders found, in use").color(Level::Good.color()));
            }
        });
        ui.label(RichText::new("Holds the emulator, your mods, prepared shaders and textures (12 GB or more in time), saves and settings.").color(Color32::GRAY));
        let mut pick = false;
        let mut open = false;
        ui.horizontal(|ui| {
            pick = ui
                .add_enabled(!self.running() && !self.busy, egui::Button::new("Use another folder..."))
                .on_hover_text("Pick a storage folder you already have, and its shaders, saves and mods are used as they are; or an empty folder, to start anew there. Nothing is moved or deleted.")
                .clicked();
            open = ui.button("\u{1F4C2} Open").clicked();
        });
        if open {
            self.open_folder(Some(self.place.root.clone()), "Storage folder");
        }
        if pick && let Some(dir) = rfd::FileDialog::new().set_title("Storage folder").pick_folder() {
            self.change_place(&dir);
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Emulator").strong());
        let using_builtin = self.emu.is_some() && self.emu == self.builtin;
        let mut switch = None;
        ui.horizontal(|ui| {
            if ui.radio(using_builtin, "Built-in (recommended)").clicked() && !using_builtin {
                switch = Some(self.builtin.clone());
            }
            if using_builtin {
                ui.label(RichText::new("✔ in use").color(Level::Good.color()));
            }
        });
        ui.horizontal(|ui| {
            let using_custom = self.emu.is_some() && !using_builtin;
            if ui.radio(using_custom, "My own vodka.exe (for testing other builds; its mods are those beside it)").clicked() && !using_custom {
                switch = Some(self.custom.clone());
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
                && let Some(p) = rfd::FileDialog::new().set_title("Find vodka.exe").add_filter("Emulator", &["exe"]).pick_file()
            {
                self.custom = Some(p.clone());
                switch = Some(Some(p));
            }
        });
        match switch {
            Some(Some(_)) if self.running() => self.log.push("Close the game first.".into()),
            Some(Some(p)) => {
                self.log.push(format!("Now using {}.", p.display()));
                self.emu = Some(p);
                self.installed = install::installed(self.emulator_folder().as_deref());
                self.save_paths();
            }
            Some(None) => self.log.push("There is none yet: pick your own with Browse, or see the first lines of the log.".into()),
            None => {}
        }
    }

    /// Uses the storage folder the player picked. The one before stays as it is.
    fn change_place(&mut self, dir: &Path) {
        let mut place = storage_of(dir);
        let ours = place.prepared().is_some() || place.exe().is_file();
        // Not in among someone's other files.
        if !ours && std::fs::read_dir(&place.root).is_ok_and(|mut d| d.next().is_some()) {
            place = Place::new(place.root.join("Scorpion EMU"));
        }
        let mut say = Vec::new();
        let builtin = settle(&place, &mut say);
        self.log.append(&mut say);
        if builtin.is_none() {
            self.log.push(format!("Still using {}.", self.place.root.display()));
            return;
        }
        if self.emu == self.builtin {
            self.emu = builtin.clone();
        }
        self.builtin = builtin;
        self.place = place;
        self.choice = Choice::of(&self.place, &self.rec, Some(self.choice.series_s));
        self.installed = install::installed(self.emulator_folder().as_deref());
        self.save_paths();
        let shaders = if self.place.prepared().is_some() { "its prepared shaders, saves, settings and mods are used as they are" } else { "shaders are prepared anew here" };
        self.log.push(format!("Storage folder: {}: {shaders}.", self.place.root.display()));
    }

    fn sec_req(&mut self, ui: &mut egui::Ui) {
        // ---- requirements
        let list = needs(&self.specs, self.emulator_folder().as_deref());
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
        ui.label(RichText::new("Downloads come from Microsoft, NVIDIA and AMD themselves, each checked by its SHA-256.").color(Color32::GRAY));

    }

    fn sec_settings(&mut self, ui: &mut egui::Ui) {
        // ---- settings
        let before = self.choice.clone();
        let running = self.running();
        let r = self.rec.clone();
        let c = &mut self.choice;
        let tag = |same: bool| if same { RichText::new("recommended").color(Level::Good.color()) } else { RichText::new("your own").color(Level::Note.color()) };
        ui.add_enabled_ui(!running, |ui| {
            egui::Grid::new("settings").num_columns(3).spacing([20.0, 6.0]).show(ui, |ui| {
                ui.label("Console profile");
                egui::ComboBox::from_id_salt("console").selected_text(if c.series_s { "Series S (faster)" } else { "Series X (sharper, more memory)" }).show_ui(ui, |ui| {
                    ui.selectable_value(&mut c.series_s, true, "Series S (faster)");
                    ui.selectable_value(&mut c.series_s, false, "Series X (sharper, more memory)");
                });
                ui.label(tag(c.series_s == r.series_s));
                ui.end_row();

                let mut row = |name: &str, now: &mut String, rec: &str, values: &[&str]| {
                    ui.label(name);
                    egui::ComboBox::from_id_salt(name).selected_text(now.as_str()).show_ui(ui, |ui| {
                        for v in values {
                            ui.selectable_value(now, (*v).to_string(), *v);
                        }
                    });
                    ui.label(tag(now == rec));
                    ui.end_row();
                };
                row("Upscaler", &mut c.upscaler, &r.upscaler, &UPSCALERS);
                row("Upscaler quality", &mut c.upscaler_mode, &r.upscaler_mode, &UPSCALER_MODES);
                row("Frame generation", &mut c.frame_generation, &r.frame_generation, &FRAME_GENERATIONS);
                row("Frame generation by", &mut c.frame_generator, &r.frame_generator, &FRAME_GENERATORS);
                row("Frame rate limit", &mut c.frame_rate, &r.frame_rate, &FRAME_RATES);
                row("Window", &mut c.display_mode, &r.display_mode, &DISPLAY_MODES);

                ui.label("Keyboard and mouse");
                let text = if c.keyboard { "on: they play the game too" } else { "off: controller only" };
                ui.checkbox(&mut c.keyboard, text);
                ui.label(tag(c.keyboard == r.keyboard));
                ui.end_row();
            });
            if c.frame_generator == "fsr" && matches!(c.frame_generation.as_str(), "3x" | "4x") {
                ui.label(RichText::new("AMD FSR makes 2x only; 3x and 4x need DLSS frame generation.").color(Level::Warn.color()));
            }
            if ui.button("Back to recommended").on_hover_text("The settings above only; the others of the F10 menu stay as they are.").clicked() {
                *c = r.clone();
            }
        });
        if self.choice != before {
            self.keep_choice(&before);
        }
        let note = if running {
            "While the game runs, change them in its own menu: F10."
        } else {
            "The same settings as the F10 menu in the game, which has many more. \"default\" is the game's own."
        };
        ui.label(RichText::new(note).color(Color32::GRAY));
        ui.add_space(8.0);
        self.picture_row(ui);
        if ui
            .checkbox(&mut self.show_console, "Show the emulator's console window (for troubleshooting)")
            .on_hover_text("Off: the emulator runs without a window of its own; its log is in the logs folder.")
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
                self.open_folder(Some(self.place.logs()), "Logs folder");
            }
        });
        ui.label(RichText::new("Known: busy places are still slow on cards with 6 GB. Work on that goes on.").color(Level::Note.color()));
        ui.label(RichText::new("The engine is this project's modified build of VODKA (GPL-3.0-or-later). It is not an official VODKA release.").color(Color32::GRAY));
    }

    /// The mods folder: beside the program in use, the one place the engine loads native mods from.
    fn mods_folder(&self) -> Option<PathBuf> {
        self.emulator_folder().map(|d| install::mods_dir(&d))
    }

    /// The folder of the program in use: where VISE, its plugins and scripts go.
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
            None => self.log.push("The emulator has no folder yet: see Game and emulator.".into()),
        }
    }

    /// The first time a list section opens: PortWatch's list, the saved copy and then a fresh one.
    fn start_lists(&mut self) {
        if !self.mods_started {
            self.mods_started = true;
            self.mods = mods::cached().unwrap_or_default();
            self.fetch_mods();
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
            ui.label("Install puts each file where this emulator loads it. By hand: a mod's .dll or .asi files go in the mods folder.");
            open_mods = ui.button("\u{1F4C2} Open mods folder").clicked();
        });
        if open_mods {
            self.open_folder(self.mods_folder(), "Mods folder");
        }
        ui.label(RichText::new("Mods made for larp or VODKA are the ones that fit. Script hooks and their scripts: the next section.").color(Color32::GRAY));
        ui.add_space(6.0);
        self.mod_list(ui, false);
    }

    fn sec_scripts(&mut self, ui: &mut egui::Ui) {
        self.start_lists();
        Self::credit(ui, "Script hook");
        ui.add_space(6.0);
        let (mut open_mods, mut open_emu) = (false, false);
        egui::Grid::new("script_hooks").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label(RichText::new("VISE").strong());
            ui.vertical(|ui| {
                ui.label("Install it from the list below: its files go beside the emulator, its plugins in plugins, Luau scripts in scripts.");
                open_emu = ui.button("\u{1F4C2} Open emulator folder").clicked();
            });
            ui.end_row();
            ui.label(RichText::new("ViceHook").strong());
            ui.vertical(|ui| {
                ui.label("ViceHook.dll and its .asi scripts go in the mods folder, its Lua scripts in mods\\scripts\\<name>. With VISE's own ViceHook.dll beside the emulator, they go in plugins instead.");
                open_mods = ui.button("\u{1F4C2} Open mods folder").clicked();
            });
            ui.end_row();
        });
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
            // Also a game started before this launcher was opened.
            if let Act::Go(id) | Act::Remove(id) = &a
                && self.emu.as_deref().is_some_and(engine::in_use)
            {
                self.inst_note.insert(id.clone(), (false, "Close the game first: its mods are in use.".into()));
                self.inst.remove(id);
                continue;
            }
            match a {
                Act::Check(m) => {
                    self.inst.insert(m.id.clone(), Inst::Checking);
                    // What it needs is looked up in the whole list, and against what is beside the emulator.
                    let (catalogue, emu) = (self.mods.clone(), self.emulator_folder());
                    std::thread::spawn(move || {
                        let plan = install::plan_all(&m, &catalogue, emu.as_deref());
                        let _ = tx.send(Msg::Plan(m.id, plan));
                        ctx.request_repaint();
                    });
                }
                Act::Go(id) => {
                    let Some(Inst::Ready(mut plan)) = self.inst.remove(&id) else { continue };
                    let Some(emu) = self.emulator_folder() else {
                        self.log.push("The emulator has no folder yet: see Game and emulator.".into());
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
                            let r = install::install(p, &emu);
                            if r.is_err() {
                                failed = Some(p.id.clone());
                            }
                            let _ = tx.send(Msg::Installed(p.id.clone(), r));
                            ctx.request_repaint();
                        }
                        let r = match &failed {
                            Some(need) => Err(format!("{need}, which it needs, could not be installed, so it was not installed either")),
                            None => install::install(&plan, &emu),
                        };
                        let _ = tx.send(Msg::Installed(id, r));
                        ctx.request_repaint();
                    });
                }
                Act::Cancel(id) => {
                    self.inst.remove(&id);
                }
                Act::Remove(id) => {
                    let Some(emu) = self.emulator_folder() else { continue };
                    self.inst.insert(id.clone(), Inst::Working);
                    std::thread::spawn(move || {
                        let r = install::remove(&id, &emu);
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

    fn card(gpu: &str, vram_mb: u64) -> Specs {
        Specs {
            gpu: gpu.into(),
            vendor: 0x10DE,
            vram_mb,
            cpu: "CPU".into(),
            threads: 12,
            ram_gb: 32.0,
            win_build: 19045,
            win_name: "Windows 10".into(),
            disp_w: 2560,
            disp_h: 1440,
        }
    }

    #[test]
    fn recommended_values_are_ones_the_menu_has() {
        for (gpu, mb) in [("NVIDIA GeForce RTX 2060", 6144), ("NVIDIA GeForce RTX 4080", 16384), ("NVIDIA GeForce GTX 1650", 4096)] {
            let c = recommend(&card(gpu, mb)).0;
            let lists: [&[&str]; 6] = [&UPSCALERS, &UPSCALER_MODES, &FRAME_GENERATIONS, &FRAME_GENERATORS, &FRAME_RATES, &DISPLAY_MODES];
            for ((k, v), all) in c.ini().into_iter().zip(lists) {
                assert!(all.contains(&v), "{gpu}: {k} = {v}");
            }
        }
        // DLSS frame generation and its files only where the card has it.
        let job = |gpu: &str, mb, job: &str| needs(&card(gpu, mb), None).into_iter().find(|n| n.job == job).unwrap().needed;
        assert!(job("NVIDIA GeForce RTX 4080", 16384, "streamline") && !job("NVIDIA GeForce RTX 2060", 6144, "streamline"));
        assert!(job("NVIDIA GeForce RTX 2060", 6144, "fsr") && !job("NVIDIA GeForce GTX 1650", 4096, "dlss"));
        for n in needs(&card("NVIDIA GeForce RTX 2060", 6144), None) {
            assert!(n.job == "vc" || engine::PARTS.iter().any(|p| p.id == n.job), "{}", n.job);
        }
    }

    #[test]
    fn the_players_own_settings_are_shown_and_not_the_recommended() {
        let root = std::env::temp_dir().join(format!("scorpion-choice-test-{}", std::process::id()));
        let place = Place::new(&root);
        let rec = recommend(&card("NVIDIA GeForce RTX 2060", 6144)).0;
        assert_eq!(Choice::of(&place, &rec, None), rec);
        std::fs::create_dir_all(place.settings().parent().unwrap()).unwrap();
        std::fs::write(place.settings(), "[picture]\nupscaler_mode = ultra quality\nupscaler = xess\n").unwrap();
        std::fs::write(place.switches(), "LARP_MNK=0\r\n").unwrap();
        let c = Choice::of(&place, &rec, Some(false));
        assert_eq!((c.upscaler.as_str(), c.upscaler_mode.as_str(), c.frame_generation.as_str()), ("xess", "ultra quality", "default"));
        assert!(!c.series_s && !c.keyboard);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_storage_folder_is_known_by_its_cache_folder_too() {
        let root = std::env::temp_dir().join(format!("scorpion-storage-test-{}", std::process::id()));
        let place = Place::new(&root);
        std::fs::create_dir_all(place.cache().join("pipelines")).unwrap();
        assert_eq!(storage_of(&place.cache()), Place::new(place.cache()), "an empty cache is a folder like any other");
        std::fs::write(place.cache().join("pipelines").join("created-pipelines.bin"), "x").unwrap();
        assert_eq!(storage_of(&place.cache()), place);
        assert_eq!(storage_of(&root), place);
        let _ = std::fs::remove_dir_all(&root);
    }
}
