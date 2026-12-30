//! The engine this launcher carries (`vodka.exe`: this project's build of VODKA's engine, GPL-3.0-or-later)
//! and the storage folder it runs in:
//!
//! | folder | what |
//! | --- | --- |
//! | `play` | the program, its shader replacements, DLSS and FSR, and the player's mods |
//! | `cache` | prepared shaders and textures: kept by the engine, reused at every start |
//! | `data` | saves and the settings of the menu in the game (F10) |
//! | `logs` | each start's log |
//!
//! The engine finds what it prepared again only if it is started with the same program, folders and
//! `LARP_` switches (its `pipeline::manifest`), so every start here gives the same ones: Dev launch adds
//! only switches that list leaves out.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

/// The program's name. It stays this: graphics drivers know the engine by it.
pub const EXE: &str = "vodka.exe";
static PROGRAM: &[u8] = include_bytes!("../emulator/vodka.exe");
/// What lies beside the program (made by `pack-engine.ps1`).
static FILES: &[u8] = include_bytes!("../emulator/files.pack");
/// The title's folder in `data`.
const TITLE: &str = "7952987A";
/// The files of ours in `play`, so a later build can take out those it no longer has.
const LIST: &str = "scorpion-files.txt";
/// Room the cache should have: it can grow past 12 GB.
pub const ROOM_GB: u64 = 40;
const NO_WINDOW: u32 = 0x0800_0000;

// ---------------------------------------------------------------- the storage folder

#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    pub root: PathBuf,
}

impl Place {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Place { root: root.into() }
    }
    pub fn play(&self) -> PathBuf {
        self.root.join("play")
    }
    pub fn exe(&self) -> PathBuf {
        self.play().join(EXE)
    }
    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }
    pub fn data(&self) -> PathBuf {
        self.root.join("data")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    /// The settings of the menu in the game (F10).
    pub fn settings(&self) -> PathBuf {
        self.data().join(TITLE).join("settings.ini")
    }
    fn saves(&self) -> PathBuf {
        self.data().join(TITLE).join("saves")
    }
    /// The player's own switches (`LARP_NAME=value` lines), kept with the cache they belong to.
    pub fn switches(&self) -> PathBuf {
        self.root.join("scorpion-start.txt")
    }
    /// When the engine last wrote its list of prepared pipelines here; none without one.
    pub fn prepared(&self) -> Option<SystemTime> {
        let m = std::fs::metadata(self.cache().join("pipelines").join("created-pipelines.bin")).ok()?;
        (m.is_file() && m.len() > 0).then(|| m.modified().ok()).flatten()
    }
}

/// A storage folder made earlier: a folder at the top of one of `drives` with the program and prepared
/// shaders in it. The one prepared last, if there are more.
pub fn find(drives: &[PathBuf]) -> Option<Place> {
    let mut best: Option<(SystemTime, Place)> = None;
    for dir in drives.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
        let place = Place::new(dir.path());
        let Some(when) = place.prepared().filter(|_| place.exe().is_file()) else { continue };
        if best.as_ref().is_none_or(|(b, _)| when > *b) {
            best = Some((when, place));
        }
    }
    best.map(|(_, p)| p)
}

/// Where a first start keeps its things: the user's own folder if its drive has the room, else the
/// drive with the most.
pub fn default_place(local: &Path, drives: &[PathBuf], free: impl Fn(&Path) -> u64) -> Place {
    let home = Place::new(local.join("ScorpionEMU"));
    if home.root.is_dir() || free(local) >= ROOM_GB << 30 {
        return home;
    }
    match drives.iter().max_by_key(|d| free(d)) {
        Some(d) if free(d) > free(local) => Place::new(d.join("Scorpion EMU")),
        _ => home,
    }
}

/// Free bytes on the drive of `dir` (0 if it cannot be asked).
pub fn free(dir: &Path) -> u64 {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;
    let mut at = dir;
    while !at.is_dir() {
        let Some(p) = at.parent() else { return 0 };
        at = p;
    }
    let mut bytes = 0u64;
    // SAFETY: a terminated path and one number to write.
    let ok = unsafe { GetDiskFreeSpaceExW(&HSTRING::from(at.as_os_str()), Some(&mut bytes), None, None) };
    if ok.is_ok() { bytes } else { 0 }
}

// ---------------------------------------------------------------- the carried build

/// Whether `name` stays inside the folder it is joined to.
fn inside(name: &str) -> bool {
    !name.is_empty() && !name.contains([':', '\\']) && Path::new(name).components().all(|c| matches!(c, Component::Normal(_)))
}

/// The files of a pack (`pack-engine.ps1` says how it is laid out); none if it is damaged.
fn read_pack(pack: &[u8]) -> Option<BTreeMap<&str, &[u8]>> {
    let mut rest = pack.strip_prefix(b"SCPACK1\n")?;
    let mut out = BTreeMap::new();
    while !rest.is_empty() {
        let (n, r) = rest.split_first_chunk::<2>()?;
        let (name, r) = r.split_at_checked(u16::from_le_bytes(*n) as usize)?;
        let (len, r) = r.split_first_chunk::<8>()?;
        let (bytes, r) = r.split_at_checked(usize::try_from(u64::from_le_bytes(*len)).ok()?)?;
        let name = std::str::from_utf8(name).ok().filter(|n| inside(n))?;
        out.insert(name, bytes);
        rest = r;
    }
    Some(out)
}

/// Writes `bytes` to `file` unless it holds them already.
fn put(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let same = std::fs::metadata(file).is_ok_and(|m| m.len() == bytes.len() as u64) && std::fs::read(file).is_ok_and(|b| b == bytes);
    if same {
        return Ok(());
    }
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut part = file.as_os_str().to_owned();
    part.push(".part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, file)
}

/// Puts the carried build into the storage folder (again if it changed). Mods and everything else there
/// stay. Returns the program's path.
pub fn unpack(place: &Place) -> io::Result<PathBuf> {
    let files = read_pack(FILES).ok_or_else(|| io::Error::other("the launcher's own files are damaged: download it again"))?;
    for d in [place.play(), place.cache(), place.data(), place.logs()] {
        std::fs::create_dir_all(d)?;
    }
    unpack_files(&place.play(), &files)?;
    put(&place.exe(), PROGRAM)?;
    Ok(place.exe())
}

fn unpack_files(play: &Path, files: &BTreeMap<&str, &[u8]>) -> io::Result<()> {
    // A shader replacement an earlier build of ours had would still be used by this one: out with it.
    let list = play.join(LIST);
    for old in std::fs::read_to_string(&list).unwrap_or_default().lines() {
        if inside(old) && !files.contains_key(old) {
            let _ = std::fs::remove_file(play.join(old));
        }
    }
    for (name, bytes) in files {
        put(&play.join(name), bytes)?;
    }
    put(&list, (files.keys().copied().collect::<Vec<_>>().join("\n") + "\n").as_bytes())
}

/// Whether the program at `exe` is running (Windows lets no one write to it then).
pub fn in_use(exe: &Path) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    std::fs::File::options().write(true).open(exe).is_err_and(|e| e.raw_os_error() == Some(SHARING_VIOLATION))
}

// ---------------------------------------------------------------- starting it

/// What a start needs to know.
pub struct Run<'a> {
    pub place: &'a Place,
    /// The program: the carried one, or the player's own.
    pub exe: &'a Path,
    pub game: &'a Path,
    pub series_s: bool,
    /// The card has RT cores.
    pub rtx: bool,
    /// 8 GB of video memory or less.
    pub small_card: bool,
    pub nvidia: bool,
    pub windows_10: bool,
    pub dev: bool,
}

impl Run<'_> {
    fn console(&self) -> &'static str {
        if self.series_s { "series-s" } else { "series-x" }
    }

    /// The start's command line.
    pub fn play_args(&self) -> Vec<OsString> {
        vec!["run".into(), self.game.into(), "--execute".into(), "--console".into(), self.console().into()]
    }

    /// The command line that prepares every shader before the first game.
    pub fn prepare_args(&self) -> Vec<OsString> {
        let dir = self.game.parent().unwrap_or(Path::new(""));
        vec!["prepare-shaders".into(), dir.into(), "--console".into(), self.console().into(), "--pipelines".into()]
    }

    /// The switches of a start (`LARP_LOG_FILE` is the caller's), the player's own last.
    pub fn environment(&self) -> BTreeMap<String, OsString> {
        let here = self.exe.parent().unwrap_or(Path::new("")).to_path_buf();
        // The player's own build need not have these beside it.
        let beside = |name: &str| if here.join(name).is_dir() { here.join(name) } else { self.place.play().join(name) };
        let mut e: BTreeMap<String, OsString> = BTreeMap::new();
        let mut set = |k: &str, v: OsString| {
            e.insert(k.to_owned(), v);
        };
        set("NO_COLOR", "1".into());
        set("LARP_LOG", "info".into());
        set("LARP_GAME_DIR", self.game.parent().unwrap_or(Path::new("")).into());
        set("LARP_CACHE_DIR", self.place.cache().into());
        set("LARP_DATA_DIR", self.place.data().into());
        set("LARP_SHADER_REPLACE", beside("shader-replace").into());
        set("LARP_DLSS_PATH", beside("dlss").into());
        set("LARP_FSR_PATH", beside("fsr").into());
        set("LARP_MNK_BINDINGS", self.place.data().join("bindings.ini").into());
        if self.rtx {
            set("LARP_RT", "hardware".into());
        }
        if self.small_card {
            // The best drive on a 6 GB card (2026-12-25).
            set("LARP_INDIRECT_ADAPTIVE_SPLIT", "1".into());
            set("LARP_RESIDENCY_IDLE_LOW", "1".into());
            set("LARP_TEX_BLOCK_MB", "16".into());
            if self.nvidia {
                // Shaders not drawn for minutes make room for others. About NVIDIA's driver, and tried there alone.
                set("LARP_SHADER_ROOM", "1".into());
                if self.windows_10 {
                    // Some 325 MB less on the card with Resizable BAR and Windows' developer mode on; nothing changes
                    // without them. Newer Windows has this by itself, and more of it.
                    set("LARP_GPU_UPLOAD_OLD_WINDOWS", "1".into());
                }
            }
        }
        if self.dev {
            for (k, v) in DEV {
                set(k, v.into());
            }
        }
        for (k, v) in own_switches(&std::fs::read_to_string(self.place.switches()).unwrap_or_default()) {
            set(&k, v.into());
        }
        e
    }

    /// The program ready to start in its own folder, without the `LARP_` switches this PC may have set for
    /// another install.
    pub fn command(&self, args: Vec<OsString>) -> Command {
        let mut c = Command::new(self.exe);
        c.args(args).current_dir(self.exe.parent().unwrap_or(Path::new("")));
        for (k, _) in std::env::vars_os() {
            if k.to_string_lossy().to_ascii_uppercase().starts_with("LARP_") {
                c.env_remove(k);
            }
        }
        c.envs(self.environment());
        c
    }
}

/// What Dev launch adds: the memory account, the numbers on the picture, what each hitch waited for, and
/// once a minute what builds up while the game runs (it times the card for 4 seconds of each).
/// None of them changes a pipeline, so it uses all that PLAY prepared.
const DEV: [(&str, &str); 4] =
    [("LARP_MEM_LOG", "1"), ("LARP_PERF_OVERLAY", "1"), ("LARP_LOG_HITCH_DETAIL", "1"), ("LARP_LOG_BUILDUP", "1")];

/// The `LARP_NAME=value` lines of the player's own switches.
pub fn own_switches(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.trim().split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().to_owned()))
        .filter(|(k, _)| k.starts_with("LARP_") && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .collect()
}

/// Keyboard and mouse as the player left them (`LARP_MNK=0` among their switches is off).
pub fn keyboard(place: &Place) -> bool {
    let text = std::fs::read_to_string(place.switches()).unwrap_or_default();
    !own_switches(&text).iter().any(|(k, v)| k == "LARP_MNK" && v == "0")
}

pub fn set_keyboard(place: &Place, on: bool) -> io::Result<()> {
    let old = std::fs::read_to_string(place.switches()).unwrap_or_default();
    let ours = |l: &&str| !l.trim_start().to_ascii_uppercase().starts_with("LARP_MNK=");
    let mut lines: Vec<&str> = old.lines().filter(ours).collect();
    if !on {
        lines.push("LARP_MNK=0");
    }
    std::fs::create_dir_all(&place.root)?;
    std::fs::write(place.switches(), lines.iter().map(|l| format!("{l}\r\n")).collect::<String>())
}

/// A log file for a start, the oldest of ours taken out so that no more than a dozen stay.
pub fn new_log(place: &Place, dev: bool) -> io::Result<PathBuf> {
    let dir = place.logs();
    std::fs::create_dir_all(&dir)?;
    let mut ours = logs(&dir);
    for (_, old) in ours.drain(..ours.len().saturating_sub(11)) {
        let _ = std::fs::remove_file(old);
    }
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    Ok(dir.join(format!("{}-{secs}.log", if dev { DEV_LOG } else { PLAY_LOG })))
}

const PLAY_LOG: &str = "scorpion-play";
pub const DEV_LOG: &str = "scorpion-dev";

/// The logs this launcher's starts left in `dir`, oldest first.
pub fn logs(dir: &Path) -> Vec<(SystemTime, PathBuf)> {
    let ours = |n: &str| n.ends_with(".log") && (n.starts_with(PLAY_LOG) || n.starts_with(DEV_LOG));
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| ours(&e.file_name().to_string_lossy()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    out.sort();
    out
}

// ---------------------------------------------------------------- the settings of the game's own menu

/// The settings file's `key = value` lines, comments and section names passed over.
pub fn read_settings(text: &str) -> HashMap<String, String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter(|l| !l.trim_start().starts_with([';', '#', '[']))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

/// `text` with `changes` made to its `[picture]` keys, and every other line as it was.
pub fn change_settings(text: &str, changes: &[(&str, &str)]) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut left: Vec<(&str, &str)> = changes.to_vec();
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        let key = l.trim_start_matches('\u{feff}').split_once('=').map(|(k, _)| k.trim());
        match key.and_then(|k| changes.iter().find(|(c, _)| *c == k)) {
            Some((k, v)) => {
                left.retain(|(c, _)| c != k);
                out.push(format!("{k} = {v}"));
            }
            None => out.push(l.to_owned()),
        }
    }
    if !left.is_empty() {
        let new = left.iter().map(|(k, v)| format!("{k} = {v}"));
        match out.iter().position(|l| l.trim_start_matches('\u{feff}').trim() == "[picture]") {
            Some(at) => {
                out.splice(at + 1..at + 1, new);
            }
            None => {
                out.push("[picture]".into());
                out.extend(new);
            }
        }
    }
    out.join(newline) + newline
}

/// Makes `changes` in the settings file, which the game's own menu writes too: read again just before,
/// and one copy kept of how it was before this launcher first changed it.
pub fn save_settings(place: &Place, changes: &[(&str, &str)]) -> io::Result<()> {
    let file = place.settings();
    let old = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        // Not readable as text: left alone rather than replaced.
        Err(e) => return Err(e),
    };
    let new = change_settings(&old, changes);
    if new == old {
        return Ok(());
    }
    let first = file.with_file_name("settings.before-launcher.ini");
    if !old.is_empty() && !first.exists() {
        std::fs::write(&first, &old)?;
    }
    put(&file, new.as_bytes())
}

// ---------------------------------------------------------------- saves of the older Scorpion

/// Copies the saves of the engine Scorpion had until 0.2 (`old`: its data folder) into a storage folder
/// that has none yet. Returns how many files; the old ones stay where they are.
pub fn bring_saves(place: &Place, old: &Path) -> io::Result<usize> {
    let (from, to) = (old.join(TITLE).join("saves"), place.saves());
    if !from.is_dir() || holds_a_file(&to) {
        return Ok(0);
    }
    // Whole or not at all: copied beside it first.
    let part = to.with_file_name("saves.part");
    let _ = std::fs::remove_dir_all(&part);
    let n = copy_tree(&from, &part)?;
    if to.exists() {
        // Empty folders alone.
        std::fs::remove_dir_all(&to)?;
    }
    std::fs::rename(&part, &to)?;
    Ok(n)
}

fn holds_a_file(dir: &Path) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| match e.file_type() {
        Ok(t) if t.is_dir() => holds_a_file(&e.path()),
        // What cannot be told counts as a file: nothing is written over it.
        _ => true,
    })
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<usize> {
    std::fs::create_dir_all(to)?;
    let mut n = 0;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let t = e.file_type()?;
        if t.is_dir() {
            n += copy_tree(&e.path(), &to.join(e.file_name()))?;
        } else if t.is_file() {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
            n += 1;
        }
    }
    Ok(n)
}

// ---------------------------------------------------------------- what Microsoft, NVIDIA and AMD publish themselves

/// Files the engine uses that their makers publish: fetched from them, each checked by its SHA-256.
pub struct Part {
    pub id: &'static str,
    /// The folder beside the program.
    folder: &'static str,
    /// An archive, or the address the files' names follow.
    from: Source,
    /// Name here, name in the archive, SHA-256.
    files: &'static [(&'static str, &'static str, &'static str)],
}

enum Source {
    Archive(&'static str),
    Files(&'static str),
}

/// The same versions VODKA 0.9.0's own launcher fetches.
pub const PARTS: [Part; 4] = [
    Part {
        id: "d3d12",
        folder: "D3D12",
        from: Source::Archive("https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/1.620.2/microsoft.direct3d.d3d12.1.620.2.nupkg"),
        files: &[
            ("D3D12Core.dll", "build/native/bin/x64/D3D12Core.dll", "70a6d47d335b4a15180544c01a35b84474522a369dc582d85fe057313a3aeaa0"),
            ("LICENSE.txt", "LICENSE.txt", "c30b054818f141f016901bbb6260069bed3bdb0ee30bbad52f389258ec1a50af"),
        ],
    },
    Part {
        id: "dlss",
        folder: "dlss",
        from: Source::Files("https://github.com/NVIDIA/DLSS/raw/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel"),
        files: &[("nvngx_dlss.dll", "", "d00b5b0ab29c3ca101b70c3a5ecb3a01b7ef33766a3383a28a18623083e6123e")],
    },
    Part {
        id: "fsr",
        folder: "fsr",
        from: Source::Files("https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/raw/7539ae8b6568ad29ed78a753404351daf3b5cca7/Kits/FidelityFX/signedbin"),
        files: &[
            ("amd_fidelityfx_loader_dx12.dll", "", "e2191d3c0828be45eb8affd4e3ec0378f2293adc345b772a7170edcf3b021ecb"),
            ("amd_fidelityfx_upscaler_dx12.dll", "", "aad4fccccb29084a655f9a4f9f613bd22c8c03fb4a0f8840148cc6543b4ccace"),
            ("amd_fidelityfx_framegeneration_dx12.dll", "", "e6843252f58b0341a0d80f6a20bc0d840643ee95bc48c22cac08745344577bb6"),
        ],
    },
    Part {
        id: "streamline",
        folder: "streamline",
        from: Source::Archive("https://github.com/NVIDIA-RTX/Streamline/releases/download/v2.14.16/streamline-sdk-v2.14.16.zip"),
        files: &[
            ("sl.interposer.dll", "bin/x64/sl.interposer.dll", "b1d7395aebd7b9722841d64dcf7433680020b6a8e421f851c16d5ba0c2182edf"),
            ("sl.common.dll", "bin/x64/sl.common.dll", "38eea3b4209afc455636ea372b5933d65fcc13becec6c84d101dcfc4d8648f75"),
            ("sl.dlss_g.dll", "bin/x64/sl.dlss_g.dll", "3ed9538df724993bea8a050195a6a78b9c8c8a566d5b05ade477aab3c390e90f"),
            ("sl.reflex.dll", "bin/x64/sl.reflex.dll", "443577e869352436ff7ec8f4d9c90418d3e95368436ce219261e0f4f07a38122"),
            ("sl.pcl.dll", "bin/x64/sl.pcl.dll", "5698c38e722318681f215c9fe68e45b9bedd51378acc699d8eee26e961e57770"),
            ("nvngx_dlssg.dll", "bin/x64/nvngx_dlssg.dll", "8d59d49b36410dd6b62fef2503a5871d347415bd85d943fa0848563a95dd50c7"),
        ],
    },
];

/// Whether part `id`'s libraries lie beside the program in `play`.
pub fn has(id: &str, play: &Path) -> bool {
    PARTS.iter().filter(|p| p.id == id).any(|p| {
        let dlls = p.files.iter().filter(|(f, ..)| f.ends_with(".dll"));
        dlls.into_iter().all(|(f, ..)| std::fs::metadata(play.join(p.folder).join(f)).is_ok_and(|m| m.len() > 0))
    })
}

fn system32(exe: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    root.join("System32").join(exe)
}

fn curl(url: &str, to: &Path) -> Result<(), String> {
    let ok = Command::new(system32("curl.exe"))
        .args(["-L", "--fail", "-s", "-S", "-m", "1800", "--max-filesize", "1000000000", "-H", "User-Agent: ScorpionAIOLauncher", "-o"])
        .arg(to)
        .arg(url)
        .creation_flags(NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success());
    if ok { Ok(()) } else { Err(format!("{url} did not download")) }
}

/// Fetches part `id` into `play`: all its files are checked before the first is put in place.
pub fn fetch(id: &str, play: &Path) -> Result<(), String> {
    let part = PARTS.iter().find(|p| p.id == id).ok_or("no such part")?;
    let tmp = play.join(format!("download-{id}.part"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let done = fetch_into(part, &tmp, &play.join(part.folder));
    let _ = std::fs::remove_dir_all(&tmp);
    done
}

fn fetch_into(part: &Part, tmp: &Path, to: &Path) -> Result<(), String> {
    match part.from {
        Source::Files(base) => {
            for (name, ..) in part.files {
                curl(&format!("{base}/{name}"), &tmp.join(name))?;
            }
        }
        Source::Archive(url) => {
            let zip = tmp.join("archive.zip");
            curl(url, &zip)?;
            let ok = Command::new(system32("tar.exe"))
                .arg("-xf")
                .arg(&zip)
                .arg("-C")
                .arg(tmp)
                .args(part.files.iter().map(|(_, member, _)| member))
                .creation_flags(NO_WINDOW)
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                return Err("the archive could not be unpacked".into());
            }
        }
    }
    let at = |name: &str, member: &str| tmp.join(if member.is_empty() { name } else { member });
    for (name, member, want) in part.files {
        if crate::sha256(&at(name, member)).as_deref() != Some(*want) {
            return Err(format!("{name} is not the file expected (its SHA-256 differs): nothing was installed"));
        }
    }
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for (name, member, _) in part.files {
        std::fs::rename(at(name, member), to.join(name)).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("scorpion-engine-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Temp(d)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn pack(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = b"SCPACK1\n".to_vec();
        for (n, b) in files {
            out.extend((n.len() as u16).to_le_bytes());
            out.extend(n.as_bytes());
            out.extend((b.len() as u64).to_le_bytes());
            out.extend(*b);
        }
        out
    }

    #[test]
    fn the_carried_files_are_whole() {
        assert!(PROGRAM.starts_with(b"MZ"));
        let files = read_pack(FILES).expect("files.pack");
        assert!(files.contains_key("SDL3.dll"));
        assert!(files.keys().filter(|n| n.starts_with("shader-replace/")).count() > 100, "the engine stops without its shader replacements");
    }

    #[test]
    fn a_damaged_pack_or_one_reaching_outside_is_refused() {
        let good = pack(&[("a.txt", b"one"), ("d/b.txt", b"")]);
        assert_eq!(read_pack(&good).unwrap().len(), 2);
        assert!(read_pack(&good[..good.len() - 1]).is_none());
        assert!(read_pack(b"PK").is_none());
        for bad in ["../a", "/a", "C:/a", "a\\..\\b", "a/../../b", ""] {
            assert!(read_pack(&pack(&[(bad, b"x")])).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_new_build_takes_out_only_its_own_old_files() {
        let t = Temp::new("unpack");
        write(&t.0.join("mods/mine.dll"), "mod");
        write(&t.0.join("shader-replace/players.hlsl"), "kept");
        let (one, two) = (pack(&[("shader-replace/a", b"1"), ("SDL3.dll", b"s")]), pack(&[("shader-replace/b", b"2"), ("SDL3.dll", b"t")]));
        unpack_files(&t.0, &read_pack(&one).unwrap()).unwrap();
        unpack_files(&t.0, &read_pack(&two).unwrap()).unwrap();
        assert!(!t.0.join("shader-replace/a").exists() && t.0.join("shader-replace/b").is_file());
        assert_eq!(std::fs::read(t.0.join("SDL3.dll")).unwrap(), b"t");
        assert!(t.0.join("mods/mine.dll").is_file() && t.0.join("shader-replace/players.hlsl").is_file());
    }

    #[test]
    fn a_storage_folder_made_earlier_is_found_and_the_last_used_wins() {
        let t = Temp::new("find");
        assert_eq!(find(std::slice::from_ref(&t.0)), None);
        for (name, age) in [("old", 5000), ("scorpion-next", 10)] {
            let p = Place::new(t.0.join(name));
            write(&p.exe(), "MZ");
            let list = p.cache().join("pipelines/created-pipelines.bin");
            write(&list, "x");
            let when = SystemTime::now() - std::time::Duration::from_secs(age);
            std::fs::File::options().write(true).open(list).unwrap().set_modified(when).unwrap();
        }
        // Shaders without the program are another emulator's.
        write(&t.0.join("other/cache/pipelines/created-pipelines.bin"), "x");
        assert_eq!(find(std::slice::from_ref(&t.0)), Some(Place::new(t.0.join("scorpion-next"))));
    }

    #[test]
    fn a_first_start_goes_where_there_is_room() {
        let (local, drives) = (Path::new("Q:\\none\\local"), [PathBuf::from("Q:\\"), PathBuf::from("R:\\")]);
        let gb = |q: u64, r: u64| move |p: &Path| if p.starts_with("R:\\") { r << 30 } else { q << 30 };
        assert_eq!(default_place(local, &drives, gb(100, 900)).root, local.join("ScorpionEMU"));
        assert_eq!(default_place(local, &drives, gb(5, 90)).root, Path::new("R:\\Scorpion EMU"));
        assert_eq!(default_place(local, &drives, gb(5, 2)).root, local.join("ScorpionEMU"));
    }

    fn run<'a>(place: &'a Place, exe: &'a Path, dev: bool) -> Run<'a> {
        Run { place, exe, game: Path::new("E:\\Games\\Title\\game.exe"), series_s: true, rtx: true, small_card: true, nvidia: true, windows_10: true, dev }
    }

    #[test]
    fn dev_launch_finds_all_that_play_prepared() {
        let t = Temp::new("env");
        let place = Place::new(t.0.join("s"));
        write(&place.switches(), "# mine\r\nLARP_MNK=0\r\nPATH=x\r\nlarp_tex_block_mb = 8\r\n");
        let exe = place.exe();
        let (play, dev) = (run(&place, &exe, false).environment(), run(&place, &exe, true).environment());
        // The engine's list of switches that change no pipeline has every one of the difference.
        let more: Vec<&str> = dev.iter().filter(|(k, v)| play.get(*k) != Some(*v)).map(|(k, _)| k.as_str()).collect();
        assert_eq!(more, ["LARP_LOG_BUILDUP", "LARP_LOG_HITCH_DETAIL", "LARP_MEM_LOG", "LARP_PERF_OVERLAY"]);
        assert!(play.keys().all(|k| dev.contains_key(k)));
        assert_eq!(play["LARP_CACHE_DIR"], place.cache().into_os_string());
        assert_eq!(play["LARP_GAME_DIR"], "E:\\Games\\Title");
        assert_eq!(play["LARP_RT"], "hardware");
        // The player's own come last, and only the engine's are taken.
        assert_eq!((&play["LARP_MNK"], &play["LARP_TEX_BLOCK_MB"]), (&"0".into(), &"8".into()));
        assert!(!play.contains_key("PATH"));
        let args = run(&place, &exe, false).play_args();
        assert_eq!(args, ["run", "E:\\Games\\Title\\game.exe", "--execute", "--console", "series-s"]);
    }

    #[test]
    fn the_memory_switches_go_only_where_they_were_tried() {
        let t = Temp::new("room");
        let place = Place::new(&t.0);
        let exe = place.exe();
        let has = |small_card, nvidia, windows_10| {
            let e = Run { small_card, nvidia, windows_10, ..run(&place, &exe, false) }.environment();
            (e.contains_key("LARP_SHADER_ROOM"), e.contains_key("LARP_GPU_UPLOAD_OLD_WINDOWS"))
        };
        assert_eq!(has(true, true, true), (true, true));
        assert_eq!(has(true, true, false), (true, false));
        assert_eq!(has(true, false, true), (false, false));
        assert_eq!(has(false, true, true), (false, false));
    }

    #[test]
    fn keyboard_and_mouse_keep_the_players_other_switches() {
        let t = Temp::new("mnk");
        let place = Place::new(&t.0);
        assert!(keyboard(&place));
        write(&place.switches(), "LARP_CORES=6\r\n");
        set_keyboard(&place, false).unwrap();
        assert!(!keyboard(&place));
        set_keyboard(&place, true).unwrap();
        assert!(keyboard(&place));
        assert_eq!(std::fs::read_to_string(place.switches()).unwrap(), "LARP_CORES=6\r\n");
    }

    #[test]
    fn a_setting_changes_its_own_line_and_no_other() {
        let old = "; Upscaler. x = y\n[picture]\n\n; Values: default, dlss\nupscaler = default\ndraw_scale = 70%\n\n[untested]\nfoo = 1\n";
        let new = change_settings(old, &[("upscaler", "dlss"), ("frame_rate", "60")]);
        assert_eq!(new, "; Upscaler. x = y\n[picture]\nframe_rate = 60\n\n; Values: default, dlss\nupscaler = dlss\ndraw_scale = 70%\n\n[untested]\nfoo = 1\n");
        assert_eq!(change_settings(old, &[("draw_scale", "70%")]), old);
        assert_eq!(change_settings("", &[("upscaler", "dlss")]), "[picture]\nupscaler = dlss\n");
        let read = read_settings(&new);
        assert_eq!((read["upscaler"].as_str(), read["draw_scale"].as_str()), ("dlss", "70%"));
        assert!(!read.keys().any(|k| k.starts_with(';')));
    }

    #[test]
    fn the_settings_as_they_were_are_kept_once() {
        let t = Temp::new("ini");
        let place = Place::new(&t.0);
        write(&place.settings(), "[picture]\nupscaler = off\n");
        save_settings(&place, &[("upscaler", "dlss")]).unwrap();
        save_settings(&place, &[("upscaler", "fsr")]).unwrap();
        assert_eq!(std::fs::read_to_string(place.settings()).unwrap(), "[picture]\nupscaler = fsr\n");
        let first = place.settings().with_file_name("settings.before-launcher.ini");
        assert_eq!(std::fs::read_to_string(first).unwrap(), "[picture]\nupscaler = off\n");
    }

    #[test]
    fn old_saves_come_along_once_and_never_over_new_ones() {
        let t = Temp::new("saves");
        let (place, old) = (Place::new(t.0.join("new")), t.0.join("old"));
        assert_eq!(bring_saves(&place, &old).unwrap(), 0);
        write(&old.join(TITLE).join("saves/user/a"), "1");
        std::fs::create_dir_all(place.saves().join("empty")).unwrap();
        assert_eq!(bring_saves(&place, &old).unwrap(), 1);
        write(&place.saves().join("user/a"), "newer");
        assert_eq!(bring_saves(&place, &old).unwrap(), 0);
        assert_eq!(std::fs::read_to_string(place.saves().join("user/a")).unwrap(), "newer");
        assert!(old.join(TITLE).join("saves/user/a").is_file());
    }

    #[test]
    fn a_running_program_is_told_from_one_at_rest() {
        let t = Temp::new("running");
        let exe = t.0.join("sleeper.exe");
        std::fs::copy(system32("ping.exe"), &exe).unwrap();
        assert!(!in_use(&exe));
        let mut child = Command::new(&exe).args(["127.0.0.1", "-n", "30"]).creation_flags(NO_WINDOW).stdout(std::process::Stdio::null()).spawn().unwrap();
        let busy = in_use(&exe);
        let _ = child.kill();
        let _ = child.wait();
        assert!(busy);
        assert!(!in_use(&t.0.join("missing.exe")));
    }

    #[test]
    fn a_dozen_logs_of_ours_stay_and_all_others() {
        let t = Temp::new("logs");
        let place = Place::new(&t.0);
        for i in 0..20 {
            write(&place.logs().join(format!("{PLAY_LOG}-{i}.log")), "x");
        }
        write(&place.logs().join("next-1.txt"), "x");
        let log = new_log(&place, true).unwrap();
        assert!(log.file_name().unwrap().to_string_lossy().starts_with(DEV_LOG));
        assert_eq!(logs(&place.logs()).len(), 11);
        assert!(place.logs().join("next-1.txt").is_file());
    }

    /// The whole way (curl, tar, checksums, putting in place), from files on this PC.
    #[test]
    fn parts_are_fetched_checked_and_put_in_place() {
        let d = Temp::new("fetch");
        let still = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let there = d.0.join("maker");
        write(&there.join("a.dll"), "one");
        write(&there.join("bin/x64/b.dll"), "two");
        let zip = Command::new(system32("tar.exe")).args(["-a", "-cf", "all.zip", "a.dll", "bin"]).current_dir(&there).status().unwrap();
        assert!(zip.success());
        let sum = |f: &str| still(crate::sha256(&there.join(f)).unwrap());
        let url = |f: &str| still(format!("file:///{}{f}", there.display().to_string().replace('\\', "/")));
        let files = |b: &'static str| -> &'static [(&'static str, &'static str, &'static str)] {
            Box::leak(Box::new([("a.dll", "a.dll", sum("a.dll")), ("b.dll", "bin/x64/b.dll", b)]))
        };
        let part = |from: Source, files| Part { id: "t", folder: "t", from, files };
        let get = |p: &Part, to: &str| {
            let tmp = d.0.join("tmp");
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp).unwrap();
            fetch_into(p, &tmp, &d.0.join(to))
        };

        get(&part(Source::Archive(url("/all.zip")), files(sum("bin/x64/b.dll"))), "zip").unwrap();
        assert_eq!(std::fs::read_to_string(d.0.join("zip/a.dll")).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(d.0.join("zip/b.dll")).unwrap(), "two");

        // One file is not what it should be: none is installed.
        let e = get(&part(Source::Archive(url("/all.zip")), files(sum("a.dll"))), "wrong").unwrap_err();
        assert!(e.starts_with("b.dll is not the file expected"), "{e}");
        assert!(!d.0.join("wrong").exists());

        let one: &'static [_] = Box::leak(Box::new([("a.dll", "", sum("a.dll"))]));
        get(&part(Source::Files(url("")), one), "single").unwrap();
        assert_eq!(std::fs::read_to_string(d.0.join("single/a.dll")).unwrap(), "one");
        assert!(get(&part(Source::Files(url("/nowhere")), one), "gone").is_err());
    }

    /// The makers' own files, as a new player gets them. `SCORPION_FETCH_TEST`: an empty folder for them.
    #[test]
    #[ignore = "downloads 175 MB"]
    fn the_makers_files_arrive() {
        let to = PathBuf::from(std::env::var_os("SCORPION_FETCH_TEST").expect("SCORPION_FETCH_TEST"));
        for id in ["d3d12", "dlss", "fsr"] {
            assert!(!has(id, &to), "{id} is there already");
            fetch(id, &to).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert!(has(id, &to), "{id}");
        }
    }

    #[test]
    fn every_fetched_file_has_a_checksum_and_a_safe_name() {
        for p in &PARTS {
            assert!(inside(p.folder));
            for (name, member, sha) in p.files {
                assert!(inside(name) && (member.is_empty() || inside(member)), "{name}");
                assert!(sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{name}");
            }
        }
    }
}
