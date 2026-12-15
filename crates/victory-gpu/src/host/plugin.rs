//! Scorpion EMU: a menu drawn by a DLL of its own (`scorpion-menu.dll` beside
//! victory.exe, or the file `VICTORY_MENU_PLUGIN` names), called once a frame
//! on the back buffer after our own boxes.
//!
//! Why a DLL and not a crate of the workspace: the menu is built on Dear ImGui,
//! and a new dependency changes `Cargo.lock`, which `build.rs` hashes into
//! `VICTORY_TRANSLATOR`: every translated shader would be made again (a
//! 45-minute preload on an RTX 2060, 2026-11-30) for a change that touches no
//! shader. Out here the menu keeps its own lockfile, and is rebuilt without
//! victory.exe. Without the DLL nothing changes.
//!
//! The contract (`version` 1): the DLL exports
//! `extern "C" fn scorpion_menu_frame(frame: *const Frame) -> u32`, called with
//! `list` open and `back` in the render-target state; it may record into the
//! list (its own descriptor heaps included: nothing after it in our list uses
//! the title's) and returns bit 0 set while it is open, when the title gets no
//! keyboard or mouse buttons (`crate::MOD_MENU_OPEN`). It asks for things
//! through [`Calls`] (`version` 2 added `unlock_cheats` at its end, 3
//! `native` and `native_stop`, 4 `teleport_waypoint`, 5 `natives_ready`; an older DLL never
//! reads them).

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use super::{Host, HostList, transition};

/// What the DLL is given each frame.
#[repr(C)]
pub struct Frame {
    pub version: u32,
    pub width: u32,
    pub height: u32,
    /// The back buffer's `DXGI_FORMAT`.
    pub format: u32,
    /// `ID3D12Device*`, `ID3D12GraphicsCommandList*`, `ID3D12Resource*`: borrowed for the call.
    pub device: *mut c_void,
    pub list: *mut c_void,
    pub back: *mut c_void,
    pub calls: *const Calls,
}

/// What the DLL may ask of us. Strings are UTF-8, not NUL-terminated.
#[repr(C)]
pub struct Calls {
    pub version: u32,
    /// Removed (does nothing): it entered a cheat code with the stand-in pad.
    pub cheat: extern "C" fn(*const u8, usize),
    /// Has the stand-in pad press a pad macro as it is written (`gameinput`'s format).
    pub pad_macro: extern "C" fn(*const u8, usize),
    /// A line for our log.
    pub log: extern "C" fn(*const u8, usize),
    /// Version 2: the title's cheat codes unlocked (`crate::CHEATS_UNLOCKED`,
    /// read by `victory_hle::cheatunlock`): 0 off, 1 on, anything else only
    /// asks. Answers the setting now (1 on).
    pub unlock_cheats: extern "C" fn(u32) -> u32,
    /// Version 3: calls the title's native at `rva` (in its image) on its script thread, with the
    /// player's handle as the first two slots and then `n` more at `extra`; once, or every
    /// `every_ms` until `native_stop(rva)` (`crate::native_asks`).
    pub native: extern "C" fn(u64, *const u64, usize, u32),
    pub native_stop: extern "C" fn(u64),
    /// Version 4: runs the built-in waypoint teleport sequence on the script thread.
    pub teleport_waypoint: extern "C" fn(),
    /// Version 5: 1 when natives asked for are called, 0 when the hook for them is not in.
    pub natives_ready: extern "C" fn() -> u32,
}

type FrameFn = unsafe extern "C" fn(*const Frame) -> u32;

fn text(at: *const u8, len: usize) -> String {
    if at.is_null() || len == 0 {
        return String::new();
    }
    // SAFETY: the DLL passes `len` readable bytes at `at` for the call.
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(at, len) }).into_owned()
}

/// Entering cheat codes was removed (2026-11-30): the slot stays so the table's layout holds.
extern "C" fn cheat(at: *const u8, len: usize) {
    tracing::info!(code = %text(at, len), "mod menu: entering cheat codes was removed; nothing done");
}

extern "C" fn pad_macro(at: *const u8, len: usize) {
    crate::ask_pad_macro(text(at, len));
}

extern "C" fn log(at: *const u8, len: usize) {
    tracing::info!(target: "mod_menu", "{}", text(at, len));
}

extern "C" fn unlock_cheats(set: u32) -> u32 {
    if set <= 1 {
        crate::CHEATS_UNLOCKED.store(set == 1, Ordering::Relaxed);
        tracing::info!(on = set == 1, "mod menu: cheat codes unlocked");
    }
    u32::from(crate::CHEATS_UNLOCKED.load(Ordering::Relaxed))
}

extern "C" fn native(rva: u64, extra: *const u64, n: usize, every_ms: u32) {
    let extra = if extra.is_null() || n == 0 {
        Vec::new()
    } else {
        // SAFETY: the DLL lends `n` slots at `extra` for the call.
        unsafe { std::slice::from_raw_parts(extra, n.min(14)) }.to_vec()
    };
    tracing::info!(rva = format_args!("{rva:#x}"), ?extra, every_ms, "mod menu: native asked");
    crate::native_asks::ask(rva as usize, extra, every_ms);
}

extern "C" fn native_stop(rva: u64) {
    tracing::info!(rva = format_args!("{rva:#x}"), "mod menu: native repeat stopped");
    crate::native_asks::stop(rva as usize);
}

extern "C" fn teleport_waypoint() {
    crate::native_asks::teleport_waypoint();
}

extern "C" fn natives_ready() -> u32 {
    u32::from(crate::native_asks::READY.load(Ordering::Relaxed))
}

static CALLS: Calls = Calls { version: 5, cheat, pad_macro, log, unlock_cheats, native, native_stop, teleport_waypoint, natives_ready };

/// The DLL's frame function, looked for once.
fn plugin() -> Option<FrameFn> {
    static FOUND: OnceLock<Option<FrameFn>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
        let path = match std::env::var_os("VICTORY_MENU_PLUGIN").filter(|v| !v.is_empty()) {
            Some(p) if p == "0" => return None,
            Some(p) => std::path::PathBuf::from(p),
            None => std::env::current_exe().ok()?.with_file_name("scorpion-menu.dll"),
        };
        if !path.is_file() {
            return None;
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide_nul();
        // SAFETY: a NUL-terminated absolute path; the module stays loaded for the process.
        let module = match unsafe { LoadLibraryExW(windows::core::PCWSTR(wide.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH) } {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "mod menu DLL not loaded");
                return None;
            }
        };
        // SAFETY: a loaded module and a NUL-terminated name.
        let Some(f) = (unsafe { GetProcAddress(module, windows::core::s!("scorpion_menu_frame")) }) else {
            tracing::warn!(path = %path.display(), "mod menu DLL has no scorpion_menu_frame");
            return None;
        };
        tracing::info!(path = %path.display(), "mod menu DLL loaded (F4)");
        // SAFETY: the export's documented signature (the module docs above).
        Some(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, FrameFn>(f) })
    })
}

trait WideNul {
    fn encode_wide_nul(&self) -> Vec<u16>;
}

impl WideNul for std::ffi::OsStr {
    fn encode_wide_nul(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain([0]).collect()
    }
}

/// Records the DLL's drawing onto `back` (in the copy-destination state, left so).
pub(super) fn draw(host: &Host, list: &HostList, back: &ID3D12Resource, (width, height): (u32, u32), format: DXGI_FORMAT) {
    let Some(frame_fn) = plugin() else { return };
    #[cfg(feature = "diagnostics")]
    let _ours = crate::replay::record::unrecorded();
    let list = &list.list;
    let frame = Frame {
        version: 1,
        width,
        height,
        format: format.0 as u32,
        device: host.device.as_raw(),
        list: list.as_raw(),
        back: back.as_raw(),
        calls: &CALLS,
    };
    // SAFETY: an open list and a live back buffer, borrowed by the DLL for the call; the
    // barriers bracket its render-target use.
    let open = unsafe {
        crate::barstat::rb(list, &[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
        let open = frame_fn(&frame);
        crate::barstat::rb(list, &[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
        open
    };
    crate::MOD_MENU_OPEN.store(open & 1 != 0, Ordering::Relaxed);
}
