//! Scorpion AIO Launcher (WIP): checks the PC, picks settings for it, finds the game,
//! fetches what the emulator needs and starts it. Source in extras/scorpion-launcher of the emulator repository (GPL-3.0-or-later).
#![windows_subsystem = "windows"]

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
/// The mod menu (F4 in game), loaded by the emulator from beside it or `VICTORY_MENU_PLUGIN`.
static MOD_MENU: &[u8] = include_bytes!("../emulator/scorpion-menu.dll");
const MENU_DLL: &str = "scorpion-menu.dll";
/// What this version brings, shown under "What's new" (open the first time it starts).
const NEWS: [&str; 3] = [
    "Fixed: car headlights, tail lights, light bars and their glare no longer turn neon green at night. Also fixed: copies the graphics card refuses no longer end the game, and a crash closes the game at once instead of freezing the PC.",
    "Fixes from other projects: a race in the game that could hang or crash it, and NVIDIA shader fixes for black or flashing objects. Test sessions of over two hours in the city closed normally.",
    "New shaders: press Preload, then PLAY once (about 30 minutes) for smooth play after.",
];

/// Puts the carried emulator where it runs from (again if it changed). Returns its path.
fn unpack_emulator() -> std::io::Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ScorpionLauncher").join("emulator");
    std::fs::create_dir_all(&dir)?;
    let dll = dir.join(MENU_DLL);
    if !std::fs::read(&dll).is_ok_and(|b| b == MOD_MENU) {
        let part = dir.join("scorpion-menu.dll.part");
        std::fs::write(&part, MOD_MENU)?;
        std::fs::rename(&part, &dll)?;
    }
    let exe = dir.join(EMU_EXE);
    let same = std::fs::metadata(&exe).is_ok_and(|m| m.len() == EMULATOR.len() as u64) && std::fs::read(&exe).is_ok_and(|b| b == EMULATOR);
    if !same {
        let part = dir.join("victory.exe.part");
        std::fs::write(&part, EMULATOR)?;
        std::fs::rename(&part, &exe)?;
    }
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
    display: String,
}

const DLSS_MODES: [&str; 6] = ["off", "dlaa", "quality", "balanced", "performance", "ultraperformance"];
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
        GpuKind::NvidiaGtx | GpuKind::Other => (true, "off", 0, "auto"),
    };
    match kind {
        GpuKind::NvidiaRtx(g) if g >= 40 => notes.push((Level::Good, "RTX 40/50: DLSS upscaling and DLSS frame generation.".into())),
        GpuKind::NvidiaRtx(_) => notes.push((Level::Good, "RTX card: DLSS upscaling, with AMD FSR 3 frame generation (DLSS frame generation needs RTX 40 or later).".into())),
        GpuKind::NvidiaGtx => notes.push((Level::Warn, "GTX card: no DLSS, so no frame generation either. Expect a low frame rate.".into())),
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
    (Choice { series_s, res, dlss, framegen, fg_type, fps: 1000, hair, mod_menu: true, display }, notes)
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
fn play_args(game: &Path, c: &Choice, preload: bool) -> Vec<String> {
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
    let dll = launcher_file().with_file_name("emulator").join(MENU_DLL);
    if !c.mod_menu {
        sets.push("VICTORY_MENU_PLUGIN=0".into());
    } else if dll.is_file() {
        sets.push(format!("VICTORY_MENU_PLUGIN={}", dll.display()));
    }
    for s in sets {
        a.extend(["--set".into(), s]);
    }
    if preload {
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

fn save_paths(game: &Option<PathBuf>, emu: &Option<PathBuf>) {
    let f = launcher_file();
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let mut t = String::new();
    if let Some(g) = game {
        t += &format!("game={}\r\n", g.display());
    }
    if let Some(e) = emu {
        t += &format!("emulator={}\r\n", e.display());
    }
    let _ = std::fs::write(f, t);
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
    custom: Option<PathBuf>,
    found: Vec<PathBuf>,
    tested: Option<(PathBuf, bool)>,
    searching: bool,
    busy: bool,
    play_after_jobs: Option<bool>,
    child: Option<std::process::Child>,
    crashed: Option<u32>,
    /// A newer release, its banner hidden with "Not now", its setup being downloaded.
    new_release: Option<update::Release>,
    release_hidden: bool,
    updating: bool,
    /// The first start of this version: What's new opens.
    news_open: bool,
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
        let custom = saved_emu.filter(|s| Some(s) != built_in.as_ref());
        let emu = custom.clone().or(built_in.clone());
        let local = here().join(GAME_EXE);
        let game = saved_game.or_else(|| local.is_file().then_some(local));
        let mut app = App {
            choice: rec.clone(),
            specs,
            rec,
            notes,
            game,
            emu,
            builtin: built_in,
            custom,
            found: Vec::new(),
            tested: None,
            searching: false,
            busy: false,
            play_after_jobs: None,
            child: None,
            crashed: None,
            new_release: None,
            release_hidden: false,
            updating: false,
            news_open: first_start_of_version(),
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

    fn launch(&mut self, preload: bool) {
        let (Some(game), Some(emu)) = (self.game.clone(), self.emu.clone()) else {
            self.log.push("Locate the game and victory.exe first.".into());
            return;
        };
        if let Err(e) = write_menu(&self.choice) {
            self.log.push(format!("Could not save the settings: {e}"));
            return;
        }
        save_paths(&self.game, &self.emu);
        let args = play_args(&game, &self.choice, preload);
        let dir = game.parent().map(Path::to_path_buf).unwrap_or_default();
        match Command::new(&emu).args(&args).current_dir(&dir).creation_flags(NEW_CONSOLE).spawn() {
            Ok(c) => {
                self.child = Some(c);
                self.crashed = None;
                self.log.push(format!(
                    "{} started in its own window.",
                    if preload { "Shader preload (the game starts after it)" } else { "Game" }
                ));
            }
            Err(e) => self.log.push(format!("Could not start victory.exe: {e}")),
        }
    }

    fn pc_report(&self) -> String {
        let s = &self.specs;
        let c = &self.choice;
        format!(
            "Scorpion AIO Launcher {VERSION}\nTested build: {}\nGPU: {} ({} MB)\nCPU: {} ({} threads)\nRAM: {:.0} GB\nWindows: {} (build {})\nDisplay: {}x{}\nSettings: {} | DLSS {} | frame gen {}x {} | fps cap {} | strand hair {} | mod menu {}\n",
            if self.tested.as_ref().is_some_and(|(_, t)| *t) { "yes" } else { "no" },
            s.gpu, s.vram_mb, s.cpu, s.threads, s.ram_gb, s.win_name, s.win_build, s.disp_w, s.disp_h,
            if c.series_s { "Series S" } else { "Series X" }, c.dlss, c.framegen, c.fg_type, c.fps, if c.hair { "on" } else { "off" }, if c.mod_menu { "on" } else { "off" }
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
                Msg::JobDone(j, ok) => {
                    self.log.push(format!("{j}: {}", if ok { "all done" } else { "something failed" }));
                    self.busy = false;
                    if let Some(preload) = self.play_after_jobs.take() {
                        if ok {
                            self.launch(preload);
                        } else {
                            self.log.push("A download failed, so the game was not started. Open Requirements below, or press Report a problem.".into());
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
            if code != 0 {
                self.crashed = Some(code);
                self.log.push(format!("The emulator ended with code {code:#x}."));
            } else {
                self.log.push("The game closed.".into());
            }
        }
        if self.child.is_some() {
            self.ctx.request_repaint_after(std::time::Duration::from_secs(1));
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
        egui::CollapsingHeader::new(RichText::new(format!("What's new in {VERSION}")).size(16.0)).default_open(self.news_open).show(ui, |ui| {
            for n in NEWS {
                ui.label(format!("\u{2022} {n}"));
            }
        });
        let need_game = self.game.is_none() && !self.searching;
        egui::CollapsingHeader::new(RichText::new("Game and emulator").size(16.0)).default_open(need_game).show(ui, |ui| self.sec_game(ui));
        egui::CollapsingHeader::new(RichText::new("Settings (already tuned for your PC)").size(16.0)).show(ui, |ui| self.sec_settings(ui));
        egui::CollapsingHeader::new(RichText::new("Your PC").size(16.0)).show(ui, |ui| self.sec_pc(ui));
        egui::CollapsingHeader::new(RichText::new("Requirements").size(16.0)).show(ui, |ui| self.sec_req(ui));
        egui::CollapsingHeader::new(RichText::new("Links and more").size(16.0)).show(ui, |ui| self.sec_more(ui));
        egui::CollapsingHeader::new(RichText::new("Log").size(16.0)).show(ui, |ui| self.sec_log(ui));
        ui.add_space(8.0);
        ui.label(RichText::new("Work in progress: settings are the best known today (tested on an RTX 2060 6 GB). Every report makes them better.").color(Color32::GRAY));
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
        if let Some(code) = self.crashed {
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
                step(&mut cols[2], "3", "Problem? One click", "If it crashes, the report fills itself out. Press Send.");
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
                    go = Some(false);
                }
                let pre = egui::Button::new(RichText::new("  Preload, then PLAY  ").size(20.0).strong().color(Color32::WHITE))
                    .fill(Color32::from_rgb(40, 90, 160))
                    .min_size(egui::vec2(230.0, 64.0));
                if ui
                    .add_enabled(ready, pre)
                    .on_hover_text("Recommended the first time with this build: builds every shader first so play is smooth. A long wait once (hours on a slow PC); it can be stopped and goes on later.")
                    .clicked()
                {
                    go = Some(true);
                }
                if self.busy {
                    ui.spinner();
                }
                ui.add_space(8.0);
                if ui.button("Report a problem").on_hover_text("Filled out for you: PC, settings and the error log").clicked() {
                    self.send_report();
                }
            });
            if let Some(preload) = go {
                if missing.is_empty() {
                    self.launch(preload);
                } else {
                    self.log.push("Getting what is missing first, then it starts by itself.".into());
                    self.play_after_jobs = Some(preload);
                    self.run_jobs(missing.clone());
                }
            }
            ui.add_space(6.0);
            ui.label(RichText::new("New to this build? Press \"Preload, then PLAY\" once: smooth play after. In game: F1 settings, F4 mod menu.").color(Level::Note.color()));
        });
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
        });
        if c.dlss == "off" && c.framegen > 0 {
            ui.label(RichText::new("Frame generation needs DLSS on: it will stay off.").color(Level::Warn.color()));
        }
        if ui.button("Back to recommended").clicked() {
            self.choice = self.rec.clone();
        }
        ui.label(RichText::new("Saved into the emulator's F1 menu when you press Play; F1 in the game still changes them.").color(Color32::GRAY));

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
