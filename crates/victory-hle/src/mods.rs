//! Scorpion EMU: native mods, loaded the way the other ports load theirs, so
//! the same mods run here without changes.
//!
//! * Every `.dll` and `.asi` in a mods folder is loaded into this process
//!   before the title is mapped, as LarpCity's and vodka's `mods\` loader
//!   does. The folders, in order: `VICTORY_MODS_DIR` (or `LARP_MODS_DIR`),
//!   `mods` beside `victory.exe`, and `%LOCALAPPDATA%\victory\mods` (where
//!   VIctory-MA looks, and where Kerosene's installers put their files). A
//!   file name already loaded from an earlier folder is skipped.
//! * In a folder holding `ViceHook.dll`, the `.asi` files are ViceHook's
//!   plugins: ViceHook loads them itself once it has loaded, so they are left
//!   to it; if it fails to load, they are loaded here as without it.
//! * Once the title is mapped and bound, before any of its code runs, every
//!   loaded mod, and every DLL named in `VICTORY_LOAD_DLLS` (or
//!   `LARP_LOAD_DLLS`, paths separated by `;`), is told where the title is:
//!   the VIctory host ABI's `int victory_on_title_mapped(const
//!   VictoryTitleInfo*)` (version 1, 32 bytes; ScriptHook VI's `shvi_core.dll`
//!   installs its hooks from it), VIctory-MA's
//!   `void VictoryModOnGameReady(size_t base, size_t size, const char* blake3)`,
//!   and VIctory-MA's `uint32_t VictoryModInputCapture(void)`, asked while the
//!   title reads its input: non-zero keeps the keyboard and mouse buttons from
//!   the title, as an open menu of ours does.
//! * Mods installed for another emulator load here too, where they are, with
//!   nothing copied: `VICTORY_MODS_FROM` names those emulators (their exe or
//!   folder, `;`-separated; the launcher finds them), and each one's mods
//!   folders are taken by that emulator's own rules: larp's `mods` beside
//!   `larp.exe` and beside its `bin` folder and `%LOCALAPPDATA%\larp\mods`,
//!   VODKA's beside `vodka.exe` and `%LOCALAPPDATA%\VODKA\mods`, another
//!   VIctory build's beside its `victory.exe`. They come after ours, so a mod
//!   of the same name in one of our folders wins. VISE installed beside one of
//!   them (`xinput1_4.dll` with `vise_core.dll`) is loaded from there, unless
//!   VISE is beside this `victory.exe` already; it keeps its plugins and
//!   scripts in its own folder.
//! * `VICTORY_NO_MODS=1` (or `LARP_NO_MODS=1`) turns all of it off.
//!
//! Proxy DLLs need nothing from here: `victory.exe` imports `winmm.dll`,
//! `xinput1_4.dll` and `dxgi.dll` by name and none of them is a Windows
//! known DLL, so a proxy of that name beside `victory.exe` (an ASI loader,
//! VISE's `xinput1_4.dll`, a `dxgi.dll` menu) loads as beside `larp.exe`.
//! Script hooks find the title by themselves, by what the mapped image keeps
//! of the title's own headers: ViceHook by its debug record, VISE and the
//! modding SDK by its size and time stamp; Audacity's loader through
//! ViceHook's exports.
//!
//! A mod is code of its own running with the game's rights: only files the
//! player put in a mods folder, or named, are loaded.
//!
//! The rules follow LarpCity's and vodka's mod loader, ReVIctory's (after
//! larp's) host ABI and VIctory-MA's exports; written anew here.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Plugin hosts that load the `.asi` files beside them themselves.
const ASI_HOSTS: &[&str] = &["vicehook.dll"];

/// The mods loaded, by path, with their module handles.
static LOADED: Mutex<Vec<(PathBuf, usize)>> = Mutex::new(Vec::new());

fn on(names: &[&str]) -> bool {
    names
        .iter()
        .any(|n| std::env::var(n).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes")))
}

/// `VICTORY_NO_MODS=1` or `LARP_NO_MODS=1`.
pub fn off() -> bool {
    on(&["VICTORY_NO_MODS", "LARP_NO_MODS"])
}

/// Paths separated by `;`, empty ones dropped.
fn paths(list: &str) -> Vec<PathBuf> {
    list.split(';').map(str::trim).filter(|p| !p.is_empty()).map(PathBuf::from).collect()
}

fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn this_exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf))
}

/// Made absolute, each folder once.
fn distinct(dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    dirs.into_iter()
        .map(|d| std::path::absolute(&d).unwrap_or(d))
        .filter(|d| seen.insert(d.to_string_lossy().to_lowercase()))
        .collect()
}

/// Our own mods folders, in search order (some may not exist):
/// `VICTORY_MODS_DIR` and `LARP_MODS_DIR` (`;`-separated lists), `mods` beside
/// `victory.exe`, `VICTORY_HOME\mods`, `%LOCALAPPDATA%\victory\mods`.
pub fn own_folders() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for var in ["VICTORY_MODS_DIR", "LARP_MODS_DIR"] {
        if let Ok(list) = std::env::var(var) {
            dirs.extend(paths(&list));
        }
    }
    if let Some(dir) = this_exe_dir() {
        dirs.push(dir.join("mods"));
    }
    if let Some(home) = victory_core::config::home_override() {
        dirs.push(home.join("mods"));
    }
    if let Some(local) = local_app_data() {
        dirs.push(local.join("victory").join("mods"));
    }
    distinct(dirs)
}

/// Every mods folder, in search order: ours, then those of the other
/// emulators `VICTORY_MODS_FROM` names.
pub fn folders() -> Vec<PathBuf> {
    let local = local_app_data();
    let mut dirs = own_folders();
    for (dir, kind) in runners() {
        dirs.extend(runner_mods(&dir, &kind, local.as_deref()));
    }
    distinct(dirs)
}

/// The other emulators `VICTORY_MODS_FROM` names: each one's folder and kind.
pub fn runners() -> Vec<(PathBuf, String)> {
    std::env::var("VICTORY_MODS_FROM").map(|list| paths(&list).iter().map(|p| runner(p)).collect()).unwrap_or_default()
}

/// An emulator named by its exe (`E:\Larp\bin\larp.exe`) or its folder: the
/// folder, and its kind, the exe's name in lower case without `.exe`
/// (`larp`, `larp-amd`, `vodka`, `victory`); for a folder, the first of
/// larp's, VODKA's and VIctory's exes found in it, else empty.
fn runner(entry: &Path) -> (PathBuf, String) {
    if has_ext(entry, "exe") {
        let dir = entry.parent().map(Path::to_path_buf).unwrap_or_default();
        let kind = entry.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        return (dir, kind);
    }
    let kind = ["larp", "vodka", "victory"].into_iter().find(|k| entry.join(format!("{k}.exe")).is_file()).unwrap_or_default();
    (entry.to_path_buf(), kind.to_string())
}

/// An emulator's mods folders by its own rules: `mods` beside its exe, and
/// beside its `bin` folder when the exe is in one; larp's (and its builds')
/// `%LOCALAPPDATA%\larp\mods`, VODKA's `%LOCALAPPDATA%\VODKA\mods`, VIctory's
/// `%LOCALAPPDATA%\victory\mods`.
fn runner_mods(dir: &Path, kind: &str, local: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = vec![dir.join("mods")];
    if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin"))
        && let Some(up) = dir.parent()
    {
        dirs.push(up.join("mods"));
    }
    if let Some(local) = local {
        let shared = if kind.starts_with("larp") {
            Some("larp")
        } else if kind.starts_with("vodka") {
            Some("VODKA")
        } else if kind.starts_with("victory") {
            Some("victory")
        } else {
            None
        };
        if let Some(name) = shared {
            dirs.push(local.join(name).join("mods"));
        }
    }
    dirs
}

/// VISE's proxy beside one of `runners`, when VISE is not beside `own` (this
/// `victory.exe`'s folder) already: `xinput1_4.dll` with `vise_core.dll`.
fn vise_beside(own: Option<&Path>, runners: &[PathBuf]) -> Option<PathBuf> {
    let vise = |dir: &Path| dir.join("vise_core.dll").is_file() && dir.join("xinput1_4.dll").is_file();
    if own.is_some_and(vise) {
        return None;
    }
    runners.iter().find(|d| vise(d)).map(|d| d.join("xinput1_4.dll"))
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn lower_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// A folder's `.dll` and `.asi` files (not its subfolders), sorted.
fn files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && (has_ext(p, "dll") || has_ext(p, "asi")))
        .collect();
    files.sort();
    files
}

/// What happened to one file in [`load_folders`].
#[derive(Debug, PartialEq, Eq)]
enum Event {
    Loaded(PathBuf),
    /// The loader failed with this Windows error.
    Failed(PathBuf, u32),
    /// An `.asi` beside a plugin host that loaded: the host loads it.
    LeftToHost(PathBuf),
}

/// Loads `folders`' files (each folder's in name order) with `load`, a name
/// already seen in an earlier folder skipped; in a folder with a plugin host,
/// the `.asi` files wait for it, left to it once it has loaded, loaded after it
/// if it failed.
fn load_folders(folders: Vec<Vec<PathBuf>>, mut load: impl FnMut(&Path) -> Result<usize, u32>, mut event: impl FnMut(Event, Option<usize>)) {
    let mut seen: HashSet<String> = HashSet::new();
    let mut one = |path: PathBuf, event: &mut dyn FnMut(Event, Option<usize>)| match load(&path) {
        Ok(module) => {
            event(Event::Loaded(path), Some(module));
            true
        }
        Err(code) => {
            event(Event::Failed(path, code), None);
            false
        }
    };
    for files in folders {
        let host = files.iter().find(|p| ASI_HOSTS.contains(&lower_name(p).as_str()) && !seen.contains(&lower_name(p))).cloned();
        let (mut waiting, mut host_loaded) = (Vec::new(), false);
        for path in files {
            if !seen.insert(lower_name(&path)) {
                continue;
            }
            if host.is_some() && has_ext(&path, "asi") {
                waiting.push(path);
            } else if host.as_ref() == Some(&path) {
                host_loaded = one(path, &mut event);
            } else {
                one(path, &mut event);
            }
        }
        for asi in waiting {
            if host_loaded {
                event(Event::LeftToHost(asi), None);
            } else {
                one(asi, &mut event);
            }
        }
    }
}

#[cfg(windows)]
fn load_library(path: &Path) -> Result<usize, u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW};
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a NUL-terminated absolute path; the module stays loaded for the
    // process. Its dependencies are looked for beside it, then where Windows
    // looks by default.
    let module = unsafe {
        LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)
    };
    if module.is_null() {
        // SAFETY: no arguments.
        Err(unsafe { GetLastError() })
    } else {
        Ok(module as usize)
    }
}

#[cfg(not(windows))]
fn load_library(_: &Path) -> Result<usize, u32> {
    Err(0)
}

/// Loads the mods of every mods folder, before the title is mapped; the
/// second call and later do nothing. Prints a line for each, as the rest of
/// the start does.
pub fn load() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(load_once);
}

fn load_once() {
    if off() {
        println!("mods           off (VICTORY_NO_MODS=1)");
        tracing::info!("mods: off");
        return;
    }
    let runners = runners();
    for (dir, kind) in &runners {
        let kind = if kind.is_empty() { "another emulator" } else { kind.as_str() };
        println!("mods           also those of {kind} at {}", dir.display());
        tracing::info!(dir = %dir.display(), kind, "mods: bridged from another emulator");
    }
    let runner_dirs: Vec<PathBuf> = runners.into_iter().map(|(d, _)| d).collect();
    if let Some(proxy) = vise_beside(this_exe_dir().as_deref(), &runner_dirs) {
        match load_library(&proxy) {
            Ok(module) => {
                println!("mods           VISE loaded from {} (its plugins and scripts stay there)", proxy.display());
                tracing::info!(path = %proxy.display(), "mods: VISE loaded from another emulator's folder");
                LOADED.lock().unwrap_or_else(|e| e.into_inner()).push((proxy, module));
            }
            Err(code) => {
                println!("mods           VISE at {} did not load (Windows error {code})", proxy.display());
                tracing::warn!(path = %proxy.display(), error = code, "mods: VISE not loaded");
            }
        }
    }
    let dirs = folders();
    let folders: Vec<Vec<PathBuf>> = dirs.iter().map(|d| files(d)).collect();
    if folders.iter().all(Vec::is_empty) {
        tracing::info!(folders = ?dirs, "mods: none");
        return;
    }
    load_folders(folders, load_library, |event, module| match event {
        Event::Loaded(path) => {
            println!("mods           {} loaded", path.display());
            tracing::info!(path = %path.display(), "mod loaded");
            if let Some(module) = module {
                LOADED.lock().unwrap_or_else(|e| e.into_inner()).push((path, module));
            }
        }
        Event::Failed(path, code) => {
            println!("mods           {} did not load (Windows error {code}): running without it", path.display());
            tracing::warn!(path = %path.display(), error = code, "mod not loaded");
        }
        Event::LeftToHost(path) => {
            tracing::info!(path = %path.display(), "mod left to ViceHook, which loads the .asi files beside it");
        }
    });
}

/// The DLLs `VICTORY_LOAD_DLLS` and `LARP_LOAD_DLLS` name: paths separated by
/// `;`, empty ones dropped.
fn named_dlls(lists: impl IntoIterator<Item = String>) -> Vec<PathBuf> {
    lists.into_iter().flat_map(|l| paths(&l)).collect()
}

/// `VictoryTitleInfo`, version 1 of the VIctory host ABI: 32 bytes, this
/// order, as ScriptHook VI's `host_info.h` declares it.
#[repr(C)]
struct TitleInfo {
    struct_size: u32,
    version: u32,
    image_base: *mut core::ffi::c_void,
    image_size: u64,
    exe_path: *const u16,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<TitleInfo>() == 32);

/// Tells every mod, and every DLL `VICTORY_LOAD_DLLS` names, where the title
/// is mapped (`exe`: the title's executable; `blake3`: its hash in hex).
/// Called once the image is bound and our own hooks are placed, before any
/// title code runs.
#[cfg(windows)]
pub fn title_mapped(image_base: usize, image_size: usize, exe: &Path, blake3: &str) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

    if off() {
        return;
    }
    let mut modules = LOADED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let lists = ["VICTORY_LOAD_DLLS", "LARP_LOAD_DLLS"].into_iter().filter_map(|v| std::env::var(v).ok());
    for path in named_dlls(lists) {
        match load_library(&path) {
            Ok(module) => {
                println!("mods           {} loaded (VICTORY_LOAD_DLLS)", path.display());
                modules.push((path, module));
            }
            Err(code) => println!("mods           {} did not load (Windows error {code})", path.display()),
        }
    }
    let mut seen = HashSet::new();
    modules.retain(|(_, m)| seen.insert(*m));
    if modules.is_empty() {
        return;
    }
    // The ABI lets a DLL keep these pointers for the whole run.
    let exe_wide: &'static [u16] = Vec::leak(exe.as_os_str().encode_wide().chain([0]).collect());
    let hash: &'static std::ffi::CStr = Box::leak(std::ffi::CString::new(blake3).unwrap_or_default().into_boxed_c_str());
    let info = TitleInfo {
        struct_size: 32,
        version: 1,
        image_base: image_base as *mut core::ffi::c_void,
        image_size: image_size as u64,
        exe_path: exe_wide.as_ptr(),
    };
    type Mapped = unsafe extern "C" fn(*const TitleInfo) -> i32;
    type Ready = unsafe extern "C" fn(usize, usize, *const core::ffi::c_char);
    type Capture = extern "C" fn() -> u32;
    for (path, module) in modules {
        let find = |name: &core::ffi::CStr| {
            // SAFETY: a loaded module and a NUL-terminated name.
            unsafe { GetProcAddress(module as _, name.as_ptr().cast()) }
        };
        if let Some(f) = find(c"victory_on_title_mapped") {
            // SAFETY: the host ABI's `int(const VictoryTitleInfo*)`; `info` outlives the call.
            let rc = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Mapped>(f)(&info) };
            println!("mods           {}: told where the title is (returned {rc})", path.display());
            tracing::info!(path = %path.display(), rc, "victory_on_title_mapped");
        }
        if let Some(f) = find(c"VictoryModOnGameReady") {
            // SAFETY: VIctory-MA's `void(size_t, size_t, const char*)`; the hash lives for the run.
            unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Ready>(f)(image_base, image_size, hash.as_ptr()) };
            tracing::info!(path = %path.display(), "VictoryModOnGameReady");
        }
        if let Some(f) = find(c"VictoryModInputCapture") {
            // SAFETY: VIctory-MA's `uint32_t(void)`, callable from any thread.
            victory_gpu::add_mod_input_capture(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Capture>(f) });
            tracing::info!(path = %path.display(), "VictoryModInputCapture: asked while the title reads input");
        }
    }
}

#[cfg(not(windows))]
pub fn title_mapped(_: usize, _: usize, _: &Path, _: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(folders: Vec<Vec<&str>>, fail: &[&str]) -> Vec<Event> {
        let folders = folders.into_iter().map(|f| f.into_iter().map(PathBuf::from).collect()).collect();
        let mut events = Vec::new();
        load_folders(folders, |p| if fail.iter().any(|f| p.ends_with(f)) { Err(126) } else { Ok(1) }, |e, _| events.push(e));
        events
    }

    #[test]
    fn dlls_and_asis_load_once_by_name() {
        let events = run(vec![vec!["a/menu.dll", "a/trainer.asi"], vec!["b/MENU.dll", "b/other.dll"]], &[]);
        assert_eq!(
            events,
            vec![Event::Loaded("a/menu.dll".into()), Event::Loaded("a/trainer.asi".into()), Event::Loaded("b/other.dll".into())]
        );
    }

    #[test]
    fn asis_beside_vicehook_are_left_to_it_unless_it_fails() {
        let events = run(vec![vec!["m/x.asi", "m/ViceHook.dll", "m/y.dll"]], &[]);
        assert_eq!(
            events,
            vec![Event::Loaded("m/ViceHook.dll".into()), Event::Loaded("m/y.dll".into()), Event::LeftToHost("m/x.asi".into())]
        );
        let events = run(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &["ViceHook.dll"]);
        assert_eq!(events, vec![Event::Failed("m/ViceHook.dll".into(), 126), Event::Loaded("m/x.asi".into())]);
    }

    #[test]
    fn only_dlls_and_asis_at_the_top_of_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["b.ASI", "a.dll", "notes.txt", "c.ini"] {
            std::fs::write(dir.path().join(f), b"").unwrap();
        }
        std::fs::create_dir(dir.path().join("game")).unwrap();
        std::fs::write(dir.path().join("game").join("d.dll"), b"").unwrap();
        let names: Vec<String> = files(dir.path()).iter().map(|p| lower_name(p)).collect();
        assert_eq!(names, ["a.dll", "b.asi"]);
    }

    #[test]
    fn other_emulators_mods_folders_follow_their_own_rules() {
        let local = Path::new("L:\\local");
        let (dir, kind) = runner(Path::new("E:\\Larp\\bin\\larp.exe"));
        assert_eq!((dir.as_path(), kind.as_str()), (Path::new("E:\\Larp\\bin"), "larp"));
        assert_eq!(
            runner_mods(&dir, &kind, Some(local)),
            [PathBuf::from("E:\\Larp\\bin\\mods"), PathBuf::from("E:\\Larp\\mods"), PathBuf::from("L:\\local\\larp\\mods")]
        );
        assert_eq!(runner_mods(Path::new("D:\\VODKA"), "vodka", Some(local)), [PathBuf::from("D:\\VODKA\\mods"), PathBuf::from("L:\\local\\VODKA\\mods")]);
        assert_eq!(runner_mods(Path::new("F:\\fork"), "victory", Some(local)), [PathBuf::from("F:\\fork\\mods"), PathBuf::from("L:\\local\\victory\\mods")]);
        assert_eq!(runner_mods(Path::new("G:\\x"), "", Some(local)), [PathBuf::from("G:\\x\\mods")]);
    }

    #[test]
    fn vise_beside_another_emulator_loads_unless_it_is_beside_ours() {
        let (ours, theirs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let runners = [theirs.path().to_path_buf()];
        assert_eq!(vise_beside(Some(ours.path()), &runners), None);
        for f in ["xinput1_4.dll", "vise_core.dll"] {
            std::fs::write(theirs.path().join(f), b"").unwrap();
        }
        assert_eq!(vise_beside(Some(ours.path()), &runners), Some(theirs.path().join("xinput1_4.dll")));
        for f in ["xinput1_4.dll", "vise_core.dll"] {
            std::fs::write(ours.path().join(f), b"").unwrap();
        }
        assert_eq!(vise_beside(Some(ours.path()), &runners), None);
    }

    #[test]
    fn named_dll_lists_split_on_semicolons() {
        assert_eq!(named_dlls([" C:\\a\\shvi_core.dll ; ;D:\\b.dll".to_string(), String::new()]), [PathBuf::from("C:\\a\\shvi_core.dll"), PathBuf::from("D:\\b.dll")]);
    }
}
