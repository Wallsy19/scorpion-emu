//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
//! [`device`] is the device object titles create, [`dxgi`] its adapter side,
//! [`resource`] heaps and resources, [`fence`] fences, [`queue`] command
//! queues, [`list`] command allocators and lists, [`descriptor`]
//! descriptor heaps, [`root`] root signatures, [`query`] query heaps,
//! [`signature`] command signatures, [`pipeline`] pipeline states,
//! [`frame`] frame pacing, [`object`] what all console graphics objects
//! share, [`console`] which console model the title sees. Planned:
//! `present` (swap chain).

/// Microsoft's newer Direct3D 12 runtime for the unit tests, from `D3D12\` beside
/// their executable (victory-shader's lib.rs has the same, and how to ask for it):
/// on Windows 10's own every test that makes a pipeline of a translated shader
/// found no device that takes one.
#[cfg(all(test, windows))]
mod agility {
    #[unsafe(no_mangle)]
    #[used]
    #[allow(non_upper_case_globals)]
    pub static D3D12SDKVersion: u32 = 614;

    /// A pointer to the path, as Direct3D 12 reads it.
    #[repr(transparent)]
    pub struct Path(*const u8);
    // SAFETY: a pointer to a static string, never written.
    unsafe impl Sync for Path {}

    #[unsafe(no_mangle)]
    #[used]
    #[allow(non_upper_case_globals)]
    pub static D3D12SDKPath: Path = Path(b".\\D3D12\\\0".as_ptr());
}

#[cfg(windows)]
mod ahead;
#[cfg(windows)]
mod alias_rt;
mod copyprobe;
#[cfg(windows)]
mod barstat;
mod ambient;
#[cfg(windows)]
mod mirror;
#[cfg(all(windows, feature = "diagnostics"))]
mod capture;
#[cfg(windows)]
mod cardmeter;
#[cfg(windows)]
pub mod screenshot;
#[cfg(windows)]
mod compose;
pub mod console;
#[cfg(all(windows, feature = "diagnostics"))]
mod copystat;

/// mimalloc instead of the Windows heap: our threads make and free many
/// small blocks a frame (lists, steps, tables). Diagnostics builds count
/// every block over it (`copystat`'s `Counting`). After HotScarlett (GPL-3.0),
/// which measured it with fat LTO; mimalloc is MIT.
#[cfg(not(all(windows, feature = "diagnostics")))]
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;
#[cfg(all(windows, feature = "diagnostics"))]
mod memprobe;
#[cfg(all(windows, feature = "diagnostics"))]
mod faultbook;
#[cfg(windows)]
mod cores;
pub mod descriptor;
pub mod device;
#[cfg(windows)]
mod draw;
#[cfg(windows)]
pub mod dxr;
pub mod dxgi;
#[cfg(windows)]
mod external;
#[cfg(windows)]
mod fileback;
/// Configure optional file-backed CPU mirrors before the GPU is initialised.
/// The caller must validate this absolute folder with `ensure_outside_repo`.
/// Only submission-owned two-sided copies use it; no file is imported by D3D12.
#[cfg(windows)]
pub fn cpu_mirror_files(folder: std::path::PathBuf) -> std::io::Result<()> {
    shadow::cpu_mirror_files(folder)
}
pub mod fence;
#[cfg(windows)]
pub mod finals;
pub mod frame;
#[cfg(all(windows, feature = "diagnostics"))]
mod book;
#[cfg(windows)]
mod gpudetile;
#[cfg(windows)]
mod heap_marks;
#[cfg(windows)]
pub mod heap_hooks;
#[cfg(windows)]
pub mod heapfeed;
#[cfg(windows)]
mod host;
#[cfg(windows)]
pub use host::{settings_pad_capture, settings_pad_key};
/// Controller access to the in-process settings menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPadMode {
    Off,
    MenuOnly,
    StickShortcut,
}

#[cfg(windows)]
pub fn settings_pad_mode() -> SettingsPadMode {
    static MODE: std::sync::OnceLock<SettingsPadMode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("VICTORY_MENU_PAD").as_deref() {
        Ok("menu") => SettingsPadMode::MenuOnly,
        Ok("1") => SettingsPadMode::StickShortcut,
        _ => SettingsPadMode::Off,
    })
}
/// The F1 settings menu is shown (`host/menu.rs`): the title gets no keyboard meanwhile
/// (read by the input module).
pub static SETTINGS_MENU_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Scorpion EMU: the mod menu DLL (`host/plugin.rs`) is open: the title gets no keyboard or mouse
/// buttons, as with F1, but F1's own box stays shut.
pub static MOD_MENU_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Scorpion EMU: the title's own cheat codes answer as unlocked (`victory_hle::cheatunlock`, when
/// its id list is there); the mod menu turns it off and on.
pub static CHEATS_UNLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Scorpion EMU: natives of the title the mod menu asks to have called, with the player's handle
/// first (`victory_hle::natives` calls them on the title's script thread).
pub mod native_asks {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    struct Repeat {
        rva: usize,
        extra: Vec<u64>,
        every: Duration,
        last: Option<Instant>,
    }

    struct Asks {
        once: Vec<(usize, Vec<u64>)>,
        repeat: Vec<Repeat>,
    }

    static ASKS: Mutex<Asks> = Mutex::new(Asks { once: Vec::new(), repeat: Vec::new() });
    /// Anything asked: read on every call of the hooked native, so it stays a load when idle.
    pub static ANY: AtomicBool = AtomicBool::new(false);
    /// The script-thread hook is in, so what is asked gets done (`victory_hle::natives`).
    pub static READY: AtomicBool = AtomicBool::new(false);
    static TELEPORT_WAYPOINT: AtomicBool = AtomicBool::new(false);

    /// Requests the built-in waypoint sequence on the title's script thread.
    pub fn teleport_waypoint() {
        TELEPORT_WAYPOINT.store(true, Ordering::Relaxed);
        ANY.store(true, Ordering::Relaxed);
    }

    /// Takes one pending waypoint request from the script-thread hook.
    pub fn take_teleport_waypoint() -> bool {
        TELEPORT_WAYPOINT.swap(false, Ordering::Relaxed)
    }

    /// Keeps the script-thread hook active while a built-in sequence is waiting for its next tick.
    pub fn wake() {
        ANY.store(true, Ordering::Relaxed);
    }

    fn settle(a: &Asks) {
        ANY.store(!a.once.is_empty() || !a.repeat.is_empty(), Ordering::Relaxed);
    }

    /// Calls native `rva` (the title's image) with the player and `extra` once, or with
    /// `every_ms` > 0 that often until [`stop`] (replacing an earlier repeat of the same native).
    pub fn ask(rva: usize, extra: Vec<u64>, every_ms: u32) {
        let mut a = ASKS.lock().unwrap_or_else(|e| e.into_inner());
        if every_ms == 0 {
            a.once.push((rva, extra));
        } else {
            a.repeat.retain(|r| r.rva != rva);
            a.repeat.push(Repeat { rva, extra, every: Duration::from_millis(u64::from(every_ms)), last: None });
        }
        settle(&a);
    }

    /// Ends the repeat of native `rva`.
    pub fn stop(rva: usize) {
        let mut a = ASKS.lock().unwrap_or_else(|e| e.into_inner());
        a.repeat.retain(|r| r.rva != rva);
        settle(&a);
    }

    /// The calls due now: every one-off, and each repeat whose time has come.
    pub fn due() -> Vec<(usize, Vec<u64>)> {
        let mut a = ASKS.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = std::mem::take(&mut a.once);
        for r in &mut a.repeat {
            if r.last.is_none_or(|t| t.elapsed() >= r.every) {
                r.last = Some(Instant::now());
                out.push((r.rva, r.extra.clone()));
            }
        }
        settle(&a);
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn once_runs_once_and_repeats_until_stopped() {
            ask(0x10, vec![1], 0);
            ask(0x20, vec![], 60_000);
            let first = due();
            assert!(first.contains(&(0x10, vec![1])) && first.contains(&(0x20, vec![])));
            assert!(due().iter().all(|c| c.0 != 0x10 && c.0 != 0x20));
            stop(0x20);
            assert!(!ANY.load(Ordering::Relaxed) || due().iter().all(|c| c.0 != 0x20));
        }
    }
}
/// Scorpion EMU: mods that say when they have the keyboard and mouse (VIctory-MA's
/// `VictoryModInputCapture` export, `victory_hle::mods`): non-zero while a mod's own menu is open.
static MOD_INPUT_CAPTURES: std::sync::RwLock<Vec<extern "C" fn() -> u32>> = std::sync::RwLock::new(Vec::new());
static ANY_MOD_INPUT_CAPTURE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Adds a mod's `VictoryModInputCapture`, asked from then on by [`input_taken`].
pub fn add_mod_input_capture(capture: extern "C" fn() -> u32) {
    MOD_INPUT_CAPTURES.write().unwrap_or_else(|e| e.into_inner()).push(capture);
    ANY_MOD_INPUT_CAPTURE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a menu of ours has the keyboard and mouse (F1's, the F4 list, or the mod menu DLL),
/// or a mod's own menu does.
pub fn input_taken() -> bool {
    SETTINGS_MENU_OPEN.load(std::sync::atomic::Ordering::Relaxed)
        || MOD_MENU_OPEN.load(std::sync::atomic::Ordering::Relaxed)
        || (ANY_MOD_INPUT_CAPTURE.load(std::sync::atomic::Ordering::Relaxed)
            && MOD_INPUT_CAPTURES.read().unwrap_or_else(|e| e.into_inner()).iter().any(|capture| capture() != 0))
}
/// The shader translator's fingerprint (BLAKE3 of its sources, `build.rs`): the translations,
/// and so the pipelines made from them, last as long as it does.
pub const TRANSLATOR: &str = env!("VICTORY_TRANSLATOR");
/// Scorpion EMU: a button sequence the F4 list (`host/menu.rs`) asks the stand-in pad to press,
/// taken by the input module's pad macro.
static PAD_MACRO: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// Asks the stand-in pad to press `steps` (the input module's pad macro format).
pub fn ask_pad_macro(steps: String) {
    *PAD_MACRO.lock().unwrap_or_else(|e| e.into_inner()) = Some(steps);
}
/// The button sequence asked for since the last call, if any.
pub fn take_pad_macro() -> Option<String> {
    PAD_MACRO.lock().unwrap_or_else(|e| e.into_inner()).take()
}
/// Counts the times F1's KEY BINDINGS wrote the mouse and keyboard bindings file: the input
/// module reads the file again when it changes.
pub static MNK_BINDINGS_CHANGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Accumulated `WM_MOUSEWHEEL` delta (`WHEEL_DELTA = 120` per notch) while [`SETTINGS_MENU_OPEN`]
/// is true (pushed by the window procedure, drained by `host/menu.rs`).
pub static SETTINGS_MENU_WHEEL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Accumulates a `WM_MOUSEWHEEL` delta for the F1 settings menu when it is open.
pub fn push_settings_menu_wheel(delta: i16) {
    if SETTINGS_MENU_OPEN.load(std::sync::atomic::Ordering::Relaxed) {
        SETTINGS_MENU_WHEEL.fetch_add(i32::from(delta), std::sync::atomic::Ordering::Relaxed);
    }
}

/// Drains whole wheel notches (`delta / 120`, keeping any sub-notch remainder) queued for the F1
/// settings menu. Positive values scroll up (away from the user); negative values scroll down.
pub fn take_settings_menu_wheel_notches() -> i32 {
    const WHEEL_DELTA: i32 = 120;
    let mut cur = SETTINGS_MENU_WHEEL.load(std::sync::atomic::Ordering::Relaxed);
    loop {
        let notches = cur / WHEEL_DELTA;
        if notches == 0 {
            return 0;
        }
        let rem = cur % WHEEL_DELTA;
        match SETTINGS_MENU_WHEEL.compare_exchange_weak(
            cur,
            rem,
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
        ) {
            Ok(_) => return notches,
            Err(actual) => cur = actual,
        }
    }
}
/// Hardware ray tracing (`VICTORY_HW_RT=1`): DXR 1.1 structures for the
/// title's `XboxBvhBuilder` calls (`victory-hle`'s `xboxbvh` module).
#[cfg(windows)]
pub mod hwrt;
#[cfg(windows)]
mod indirect;
#[cfg(windows)]
mod hlsl;
mod mesh_rest;
#[cfg(windows)]
mod inplace;
#[cfg(windows)]
mod port;

/// Whether renderer port 1 (`VICTORY_PORT_CONSTANTS`) is on, as the GPU side
/// decides it (unset: on, except on Ampere cards). The runtime's memory side
/// asks this, so both halves agree (xmem arranges the 32-bit heap's pages
/// only when the port will open it).
#[cfg(windows)]
pub fn port_constants_on() -> bool {
    port::on()
}
#[cfg(windows)]
mod port_cbv;
#[cfg(windows)]
mod land;
pub mod list;
pub mod object;
pub mod pipeline;
#[cfg(windows)]
mod picked;
#[cfg(windows)]
pub mod pieces;
#[cfg(windows)]
mod pool;
#[cfg(all(windows, feature = "diagnostics"))]
mod popwatch;
#[cfg(windows)]
pub mod procmem;
#[cfg(windows)]
mod primitive;
pub mod query;
pub mod queue;
#[cfg(all(windows, feature = "diagnostics"))]
pub mod replay;
#[cfg(windows)]
mod residency;
mod fetchmem;
mod memguard;
mod compilemem;
#[cfg(windows)]
mod drivercache;
pub mod resource;
pub mod save_share;
pub mod root;
#[cfg(windows)]
mod safecopy;
#[cfg(windows)]
mod sampler;
#[cfg(windows)]
mod sampled;
#[cfg(windows)]
pub mod shader_cache;
#[cfg(windows)]
mod memory;
#[cfg(windows)]
mod pairmiss;
#[cfg(windows)]
mod shadow;
#[cfg(windows)]
mod tiles;
#[cfg(windows)]
mod ui_half;
pub mod signature;
pub mod achievements;
#[cfg(windows)]
pub mod start_notice;
#[cfg(windows)]
pub mod streamline;
#[cfg(windows)]
pub mod upscale_fallback;
mod switch;
mod sweeping;
mod hot;
// Also in builds with the `ab` feature alone (A/B in a release build).
#[cfg(all(windows, any(feature = "diagnostics", feature = "ab")))]
mod ab;

/// Whether `switch` is on now, if `VICTORY_AB` names it (switches another
/// crate reads, as `victory-hle` the title's processors).
#[cfg(all(windows, any(feature = "diagnostics", feature = "ab")))]
pub fn ab_pick(switch: &str) -> Option<bool> {
    ab::pick(switch)
}

/// `hook` is told each change of a switch `VICTORY_AB` names, after it changed.
#[cfg(all(windows, any(feature = "diagnostics", feature = "ab")))]
pub fn ab_on_change(hook: fn(&str, bool)) {
    ab::on_change(hook);
}
#[cfg(windows)]
mod tdr;
#[cfg(windows)]
mod texture;
pub mod timeline;
#[cfg(windows)]
pub mod titlewrite;
#[cfg(windows)]
mod upload;
#[cfg(all(windows, feature = "diagnostics"))]
mod facewatch;
#[cfg(windows)]
mod watch;
#[cfg(windows)]
mod texback;

#[cfg(windows)]
pub use host::on_failure;
pub use host::log_defrag_counters;

/// Drops spare D3D12 upload scratch buffers to reclaim Windows committed memory.
/// Returns the bytes freed; call before retrying a failed [`VirtualAlloc(MEM_COMMIT)`].
#[cfg(windows)]
pub use host::trim_spare_chunks;
/// Reserves the address space for memory shaders read by address; call it
/// first thing, before the process's other allocations can fill [4 GiB, 2^37).
#[cfg(windows)]
pub use upload::reserve_space as reserve_upload_space;

/// Whether `switch` is on now, if it is one of those `VICTORY_AB` turns on and
/// off while the title runs (`ab`).
#[cfg(all(windows, any(feature = "diagnostics", feature = "ab")))]
pub fn switched(switch: &str) -> Option<bool> {
    ab::pick(switch)
}

/// What the frame is at (`copystat::phase`), for the sampling profiler.
#[cfg(all(windows, feature = "diagnostics"))]
pub fn frame_phase() -> u32 {
    copystat::phase()
}

/// For a run of the title, not for the tools: the process on the cores with the larger
/// last-level cache, where a processor has them on one half (`VICTORY_CACHE_CORES`).
#[cfg(windows)]
pub fn place_process() {
    cores::place_process();
}

/// For a thread of another crate below the frame's in priority (DirectStorage's): on the
/// half the process was not placed on ([`place_process`]); nothing where it was not.
#[cfg(windows)]
pub fn keep_off_the_frames_cores(what: &str) {
    cores::keep_off_the_frames_cores(what);
}

/// The logical processors [`keep_off_the_frames_cores`] leaves a thread on.
pub fn off_the_frames_cores() -> usize {
    #[cfg(windows)]
    {
        cores::off_the_frames_cores()
    }
    #[cfg(not(windows))]
    {
        std::thread::available_parallelism().map_or(4, |n| n.get())
    }
}

/// Frames the title has begun (its frame waits that ended), for logs.
pub fn frames_begun() -> u64 {
    frame::current()
}

/// When the first frame of 500 draws or more was presented: the world, past
/// the menus and loading screens (the same test as `VICTORY_CAPTURE_WORLD`).
/// Scripted keys count from it with `VICTORY_KEYS_FROM=world`.
pub fn world_since() -> Option<std::time::Instant> {
    WORLD_SINCE.get().copied()
}

static WORLD_SINCE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// At a present: the draws run on the host so far.
#[cfg(windows)]
pub(crate) fn world_frame(drawn: u64) {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let before = LAST.swap(drawn, Relaxed);
    // `VICTORY_FRAME_INTERVAL_DRAWS`: the clock by the frame's draws.
    crate::frame::frame_drew(drawn.saturating_sub(before));
    if WORLD_SINCE.get().is_none() && world_reached(before, drawn) && WORLD_SINCE.set(std::time::Instant::now()).is_ok() {
        tracing::info!(frames = frames_begun(), "the world: the first frame of 500 draws or more");
    }
}

/// Whether a frame that ran the draws from `before` to `drawn` is one of the world's.
fn world_reached(before: u64, drawn: u64) -> bool {
    drawn.saturating_sub(before) >= 500
}

#[cfg(windows)]
pub use inplace::{title_memory_freeing, title_memory_section, title_memory_section_gone, title_memory_view};
#[cfg(windows)]
pub use shadow::{
    title_memory_gpu_readonly, title_memory_gpu_writable, title_memory_protection, title_memory_write_combined,
};
#[cfg(windows)]
pub use watch::{
    SoftViews, kernel_writing, soft_view_guards, title_memory_allocated, title_memory_freed, title_memory_made_real,
    title_memory_by_range, title_memory_notes_gathered, title_memory_reading, title_memory_reading_of, title_memory_reading_of_now,
    title_memory_remapped, title_memory_remapping, title_memory_remapping_of, title_memory_splitting, title_memory_unmapping,
    title_memory_written, title_placeholder_reserved, use_lazy_views, use_soft_views,
    stream_written as stream_memory_written, writing as kernel_will_write, Remapping,
};

#[doc(hidden)]
pub use watch::set_range_lock;
#[cfg(windows)]
pub use watch::gameonly;

#[cfg(test)]
mod world_tests {
    #[test]
    fn a_frame_of_500_draws_is_the_world() {
        assert!(!super::world_reached(0, 499));
        assert!(super::world_reached(0, 500));
        assert!(super::world_reached(10_000, 10_600));
        // A counter that went back (never expected) is not a world frame.
        assert!(!super::world_reached(10_000, 20));
    }
}
