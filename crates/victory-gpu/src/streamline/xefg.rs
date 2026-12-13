//! Intel XeSS frame generation (`VICTORY_XESS_FG=2`, the multiplier; 3 and 4
//! are asked of the card, which off Intel Arc gives 2 at most), in place of
//! FSR 3 frame generation's swap chain. Off unless set.
//!
//! - Intel's `libxess_fg.dll` and its latency library `libxell.dll` (XeSS SDK
//!   3.0, signed by Intel) are loaded from `VICTORY_XESS_DIR` (default: an
//!   `xess` folder beside our exe), their signatures checked first.
//! - Intel's swap chain is a proxy made in place of ours ([`swap_chain`]): it
//!   generates and paces the frames itself at each present. Each frame is
//!   tagged on the list that copies it into the back buffer ([`before_present`])
//!   with the same inputs FSR 3 frame generation gets (the depth and motion
//!   vectors of the last upscaling, `super::fresh_inputs`) and the colour
//!   without the interface, so the interface is kept out of generated frames.
//! - It needs the upscalings noted, as FSR 3 does: `VICTORY_FSR_FRAMEGEN=1`
//!   with AMD's files in, of which only the noting is used while this
//!   presents. Intel's swap chain makes nothing while its latency library is
//!   off, so that is on: it waits on the presenting thread before each frame
//!   (the wait is in the log line).
//!
//! Anything missing (the folder, a signature, an export, the swap chain) leaves
//! FSR 3 frame generation or the plain present as it was, with a warning.
//!
//! From VODKA's `xefg.rs`, itself from the jaxe project (both
//! GPL-3.0-or-later), written anew for this tree.

use std::ffi::{CStr, c_char, c_void};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{GUID, Interface};

use super::{Library, plan};

type Handle = *mut c_void;
type LogFn = unsafe extern "C" fn(*const c_char, u32, *mut c_void);

const SUCCESS: i32 = 0;
// xefg_swapchain.h, xefg_swapchain_d3d12.h and xell.h of the XeSS SDK 3.0.
const INIT_INVERTED_DEPTH: u32 = 1 << 0;
const INIT_HIGH_RES_MV: u32 = 1 << 2;
const INIT_JITTERED_MV: u32 = 1 << 4;
const RES_HUDLESS_COLOR: u32 = 0;
const RES_DEPTH: u32 = 1;
const RES_MOTION_VECTOR: u32 = 2;
const VALID_ONLY_NOW: u32 = 1;
const UI_MODE_BACKBUFFER_HUDLESS: u32 = 4;
const LOG_WARNING: u32 = 2;
const XELL_SIMULATION_START: u32 = 0;
const XELL_SIMULATION_END: u32 = 1;
const XELL_RENDERSUBMIT_START: u32 = 2;
const XELL_RENDERSUBMIT_END: u32 = 3;
const XELL_PRESENT_START: u32 = 4;
const XELL_PRESENT_END: u32 = 5;

#[repr(C)]
struct InitParams {
    application_swap_chain: *mut c_void,
    init_flags: u32,
    max_interpolated_frames: u32,
    creation_node_mask: u32,
    visible_node_mask: u32,
    temp_buffer_heap: *mut c_void,
    buffer_heap_offset: u64,
    temp_texture_heap: *mut c_void,
    texture_heap_offset: u64,
    pipeline_library: *mut c_void,
    ui_mode: u32,
}

#[repr(C)]
struct ResourceData {
    kind: u32,
    validity: u32,
    base: [u32; 2],
    size: [u32; 2],
    resource: *mut c_void,
    incoming_state: i32,
}

#[repr(C)]
struct FrameConstants {
    view: [f32; 16],
    projection: [f32; 16],
    jitter: [f32; 2],
    motion_scale: [f32; 2],
    reset_history: u32,
    frame_render_time: f32,
}

#[repr(C)]
#[derive(Default)]
struct PresentStatus {
    frames_presented: u32,
    frame_gen_result: i32,
    is_frame_gen_enabled: u32,
}

#[repr(C)]
#[derive(Default)]
struct Properties {
    required_descriptor_count: u32,
    temp_buffer_heap_size: u64,
    temp_texture_heap_size: u64,
    constant_buffer_size: u64,
    max_supported_interpolations: u32,
}

#[repr(C)]
#[derive(Default)]
struct Version {
    major: u16,
    minor: u16,
    patch: u16,
    reserved: u16,
}

#[repr(C)]
struct SleepParams {
    minimum_interval_us: u32,
    bits: u32,
}

const _: () = {
    assert!(size_of::<InitParams>() == 72);
    assert!(size_of::<ResourceData>() == 40);
    assert!(size_of::<FrameConstants>() == 152);
    assert!(size_of::<Properties>() == 40);
    assert!(size_of::<PresentStatus>() == 12);
};

struct Api {
    _fg: Library,
    _xell: Library,
    version: String,
    create: unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32,
    set_logging: unsafe extern "C" fn(Handle, u32, LogFn, *mut c_void) -> i32,
    set_latency: unsafe extern "C" fn(Handle, Handle) -> i32,
    init_from_desc: unsafe extern "C" fn(Handle, HWND, *const DXGI_SWAP_CHAIN_DESC1, *const c_void, *mut c_void, *mut c_void, *const InitParams) -> i32,
    swap_chain_ptr: unsafe extern "C" fn(Handle, *const GUID, *mut *mut c_void) -> i32,
    properties: unsafe extern "C" fn(Handle, *mut Properties) -> i32,
    set_interpolated: unsafe extern "C" fn(Handle, u32) -> i32,
    set_enabled: unsafe extern "C" fn(Handle, u32) -> i32,
    tag_resource: unsafe extern "C" fn(Handle, *mut c_void, u32, *const ResourceData) -> i32,
    tag_constants: unsafe extern "C" fn(Handle, u32, *const FrameConstants) -> i32,
    set_present_id: unsafe extern "C" fn(Handle, u32) -> i32,
    last_status: unsafe extern "C" fn(Handle, *mut PresentStatus) -> i32,
    xell_create: unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32,
    xell_sleep_mode: unsafe extern "C" fn(Handle, *const SleepParams) -> i32,
    xell_sleep: unsafe extern "C" fn(Handle, u32) -> i32,
    xell_marker: unsafe extern "C" fn(Handle, u32, u32) -> i32,
}

// SAFETY: plain function pointers and modules that stay loaded.
unsafe impl Send for Api {}
// SAFETY: as above.
unsafe impl Sync for Api {}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

/// The multiplier asked for (`VICTORY_XESS_FG`, 2 to 4; anything else: off).
fn asked() -> u32 {
    static ASKED: OnceLock<u32> = OnceLock::new();
    *ASKED.get_or_init(|| {
        std::env::var("VICTORY_XESS_FG")
            .ok()
            .and_then(|v| v.trim().trim_end_matches(['x', 'X']).parse().ok())
            .filter(|n| (2..=4).contains(n))
            .unwrap_or(0)
    })
}

/// `VICTORY_XESS_DIR`, or an `xess` folder beside our exe.
fn dir() -> PathBuf {
    match std::env::var_os("VICTORY_XESS_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|d| d.join("xess")))
            .unwrap_or_else(|| PathBuf::from("xess")),
    }
}

fn load() -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let dir = dir();
    let open = |name: &str| -> Result<Library, String> {
        let path = dir.join(name);
        if !path.is_file() {
            return Err(format!("{} is missing", path.display()));
        }
        super::verify_signature(&path)?;
        let file = super::wide(&path);
        // Its own folder and System32 only, never the current folder.
        // SAFETY: a NUL-terminated full path.
        let module = unsafe {
            LoadLibraryExW(file.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)
        };
        if module.is_null() {
            return Err(format!("{name} did not load ({})", std::io::Error::last_os_error()));
        }
        Ok(Library(module))
    };
    let xell = open("libxell.dll")?;
    let fg = open("libxess_fg.dll")?;
    let find = |module, name: &CStr| -> Result<*const c_void, String> {
        // SAFETY: a loaded module and a NUL-terminated name.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }
            .map(|f| f as *const c_void)
            .ok_or_else(|| format!("no {}", name.to_string_lossy()))
    };
    macro_rules! get {
        ($module:expr, $name:literal) => {
            // SAFETY: the SDK's export of that name has the field's signature.
            unsafe { std::mem::transmute::<*const c_void, _>(find($module, $name)?) }
        };
    }
    let get_version: unsafe extern "C" fn(*mut Version) -> i32 = get!(fg.0, c"xefgSwapChainGetVersion");
    let mut v = Version::default();
    // SAFETY: room for the answer.
    let version = if unsafe { get_version(&mut v) } == SUCCESS { format!("{}.{}.{}", v.major, v.minor, v.patch) } else { "?".to_owned() };
    Ok(Api {
        version,
        create: get!(fg.0, c"xefgSwapChainD3D12CreateContext"),
        set_logging: get!(fg.0, c"xefgSwapChainSetLoggingCallback"),
        set_latency: get!(fg.0, c"xefgSwapChainSetLatencyReduction"),
        init_from_desc: get!(fg.0, c"xefgSwapChainD3D12InitFromSwapChainDesc"),
        swap_chain_ptr: get!(fg.0, c"xefgSwapChainD3D12GetSwapChainPtr"),
        properties: get!(fg.0, c"xefgSwapChainGetProperties"),
        set_interpolated: get!(fg.0, c"xefgSwapChainSetNumInterpolatedFrames"),
        set_enabled: get!(fg.0, c"xefgSwapChainSetEnabled"),
        tag_resource: get!(fg.0, c"xefgSwapChainD3D12TagFrameResource"),
        tag_constants: get!(fg.0, c"xefgSwapChainTagFrameConstants"),
        set_present_id: get!(fg.0, c"xefgSwapChainSetPresentId"),
        last_status: get!(fg.0, c"xefgSwapChainGetLastPresentStatus"),
        xell_create: get!(xell.0, c"xellD3D12CreateContext"),
        xell_sleep_mode: get!(xell.0, c"xellSetSleepMode"),
        xell_sleep: get!(xell.0, c"xellSleep"),
        xell_marker: get!(xell.0, c"xellAddMarkerData"),
        _fg: fg,
        _xell: xell,
    })
}

fn api() -> Option<&'static Api> {
    match API.get_or_init(load) {
        Ok(api) => Some(api),
        Err(why) => {
            once!(warn, why, folder = %dir().display(), "XeSS frame generation: not loaded; FSR 3 frame generation or the plain present instead");
            None
        }
    }
}

unsafe extern "C" fn log(message: *const c_char, level: u32, _: *mut c_void) {
    if message.is_null() {
        return;
    }
    // SAFETY: the SDK passes a terminated message for the call.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    if level >= 3 {
        tracing::warn!(%text, "XeSS frame generation says");
    } else {
        tracing::info!(%text, "XeSS frame generation says");
    }
}

/// Intel's swap chain presents (made with ours).
static PRESENTS: AtomicBool = AtomicBool::new(false);
/// Pictures shown for each of the title's while it generates (0: not).
static SHOWN_EACH: AtomicU32 = AtomicU32::new(0);

/// What is kept from present to present.
struct Running {
    fg: Handle,
    xell: Handle,
    /// The present id both carry.
    id: u32,
    flags: u32,
    enabled: bool,
    /// The frame id last given to XeLL's wait.
    slept: Option<u32>,
    /// The depth and motion vectors of the last frames tagged: Intel's swap
    /// chain records its reads of them into the present's list, which may run
    /// after the textures' other holders have let them go.
    held: std::collections::VecDeque<[ID3D12Resource; 2]>,
    meter: Meter,
}

// SAFETY: Intel's contexts, used under the lock by one thread at a time.
unsafe impl Send for Running {}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn running() -> std::sync::MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

/// The log line every 5 s: presents, pictures shown, XeLL's waits, and the
/// presents generation was paused for.
struct Meter {
    start: std::time::Instant,
    presents: u32,
    shown: u64,
    untagged: u32,
    pauses: u32,
    failed: u32,
    sleep_ms: f64,
    sleep_longest_ms: f32,
}

impl Meter {
    fn new() -> Meter {
        Meter { start: std::time::Instant::now(), presents: 0, shown: 0, untagged: 0, pauses: 0, failed: 0, sleep_ms: 0.0, sleep_longest_ms: 0.0 }
    }

    fn presented(&mut self, shown: u32) {
        self.presents += 1;
        self.shown += u64::from(shown.max(1));
        let secs = self.start.elapsed().as_secs_f64();
        if secs >= 5.0 {
            tracing::info!(
                "XeSS frame generation (VICTORY_XESS_FG): {:.1} presents a second, {:.1} pictures shown; {} presents without inputs, {} pauses, {} generations failed; XeLL waited {:.1} ms a present, the longest {:.1} ms",
                f64::from(self.presents) / secs,
                self.shown as f64 / secs,
                self.untagged,
                self.pauses,
                self.failed,
                self.sleep_ms / f64::from(self.presents.max(1)),
                self.sleep_longest_ms,
            );
            *self = Meter::new();
        }
    }
}

/// Whether Intel's swap chain presents in this run.
pub(crate) fn presents() -> bool {
    PRESENTS.load(Acquire)
}

/// Pictures shown for each one rendered while it generates.
pub(crate) fn shown_per_frame() -> Option<u32> {
    let each = SHOWN_EACH.load(Relaxed);
    (presents() && each > 1).then_some(each)
}

/// Intel's proxy swap chain for `hwnd`, made in place of ours, when
/// `VICTORY_XESS_FG` asks for it and the upscalings are noted; `None` leaves
/// the swap chain to the caller (logged when asked for).
pub(crate) fn swap_chain(
    factory: &IDXGIFactory2,
    device: &ID3D12Device,
    queue: &ID3D12CommandQueue,
    hwnd: HWND,
    desc: &DXGI_SWAP_CHAIN_DESC1,
) -> Option<IDXGISwapChain3> {
    if asked() == 0 {
        return None;
    }
    if !super::fsr::noting() {
        tracing::warn!("XeSS frame generation: the upscalings are not noted (VICTORY_FSR_FRAMEGEN=1 with AMD's files, and no DLSS Frame Generation); it stays off");
        return None;
    }
    let api = api()?;
    let mut xell = null_mut();
    // SAFETY: the host device and room for the handle.
    if unsafe { (api.xell_create)(device.as_raw(), &mut xell) } != SUCCESS || xell.is_null() {
        tracing::warn!("XeSS frame generation: its latency library could not be made; it stays off");
        return None;
    }
    // Latency reduction on (bit 0): Intel's swap chain generates nothing
    // without it. Each frame id is first given to XeLL's wait ([`sleep`]).
    // SAFETY: a made XeLL context.
    unsafe { (api.xell_sleep_mode)(xell, &SleepParams { minimum_interval_us: 0, bits: 1 }) };
    let mut fg = null_mut();
    // SAFETY: as above.
    if unsafe { (api.create)(device.as_raw(), &mut fg) } != SUCCESS || fg.is_null() {
        tracing::warn!("XeSS frame generation: not supported on this device; it stays off");
        return None;
    }
    // The title's: depth inverted, motion vectors at the render size, without
    // jitter (FSR 3's context of the same frames has only its inverted depth).
    // A frame of another kind is presented without generation.
    let flags = INIT_INVERTED_DEPTH;
    let params = InitParams {
        application_swap_chain: null_mut(),
        init_flags: flags,
        // The most the card gives (a number past it is refused off Intel
        // cards); the multiplier is set below within it.
        max_interpolated_frames: u32::MAX,
        creation_node_mask: 0,
        visible_node_mask: 0,
        temp_buffer_heap: null_mut(),
        buffer_heap_offset: 0,
        temp_texture_heap: null_mut(),
        texture_heap_offset: 0,
        pipeline_library: null_mut(),
        ui_mode: UI_MODE_BACKBUFFER_HUDLESS,
    };
    let mut chain = null_mut();
    // SAFETY: live handles; the description, factory and queue outlive the call.
    let code = unsafe {
        (api.set_logging)(fg, LOG_WARNING, log, null_mut());
        (api.set_latency)(fg, xell);
        let code = (api.init_from_desc)(fg, hwnd, desc, null(), queue.as_raw(), factory.as_raw(), &params);
        if code == SUCCESS { (api.swap_chain_ptr)(fg, &IDXGISwapChain4::IID, &mut chain) } else { code }
    };
    if code != SUCCESS || chain.is_null() {
        tracing::warn!(code, "XeSS frame generation: its swap chain could not be made; it stays off");
        return None;
    }
    // SAFETY: the SDK hands out an IDXGISwapChain4 with a reference for us.
    let swap_chain = match unsafe { IDXGISwapChain4::from_raw(chain) }.cast::<IDXGISwapChain3>() {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "XeSS frame generation: its swap chain has no IDXGISwapChain3; it stays off");
            return None;
        }
    };
    let mut props = Properties::default();
    // SAFETY: a made context and room for the answer.
    unsafe { (api.properties)(fg, &mut props) };
    let most = props.max_supported_interpolations.max(1);
    let interpolated = (asked() - 1).min(most);
    // SAFETY: as above.
    unsafe { (api.set_interpolated)(fg, interpolated) };
    // Alt+Enter's exclusive full screen would stop the proxy, as FidelityFX's.
    // SAFETY: a live factory and our window.
    unsafe {
        let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
    }
    tracing::info!(
        version = api.version,
        asked = asked(),
        most = most + 1,
        multiplier = interpolated + 1,
        width = desc.Width,
        height = desc.Height,
        format = desc.Format.0,
        "XeSS frame generation: our swap chain is Intel's (3x and 4x need an Intel Arc card)"
    );
    *running() = Some(Running { fg, xell, id: 0, flags, enabled: false, slept: None, held: Default::default(), meter: Meter::new() });
    SHOWN_EACH.store(0, Relaxed);
    PRESENTS.store(true, Release);
    Some(swap_chain)
}

const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// The flags of Intel's context the title's upscaler's flags call for.
fn flags_of(camera: &plan::Camera) -> u32 {
    (if camera.flags & plan::FFX_DEPTH_INVERTED != 0 { INIT_INVERTED_DEPTH } else { 0 })
        | (if camera.flags & plan::FFX_MOTION_VECTORS_JITTER_CANCELLATION != 0 { INIT_JITTERED_MV } else { 0 })
        | (if camera.flags & plan::FFX_DISPLAY_RESOLUTION_MOTION_VECTORS != 0 { INIT_HIGH_RES_MV } else { 0 })
}

/// Into `list` (the one that copies the frame into the back buffer of `size`,
/// last before our Present): the frame's depth, motion vectors, colour
/// without the interface and constants, tagged for Intel's swap chain.
/// `base` is the texture presented and its state; `two_planes`: the interface
/// is a plane of its own over it, so `base` is the colour without it.
/// Without a fresh upscaling (or with frame generation asked off) the present
/// is shown without generation.
pub(crate) fn before_present(list: &ID3D12GraphicsCommandList, size: [u32; 2], base: (&ID3D12Resource, u32), two_planes: bool) {
    if !presents() {
        return;
    }
    let Some(api) = api() else { return };
    let mut guard = running();
    let Some(r) = guard.as_mut() else { return };
    let id = r.id;
    sleep(api, r);
    // SAFETY: a live XeLL context; markers of the frame's id.
    unsafe {
        for marker in [XELL_SIMULATION_START, XELL_SIMULATION_END, XELL_RENDERSUBMIT_START] {
            (api.xell_marker)(r.xell, id, marker);
        }
    }
    let wanted = super::framegen_wanted() != 0 && (crate::queue::line_on() || super::CHECKING.load(Relaxed));
    let Some(inputs) = super::fresh_inputs().filter(|_| wanted) else {
        r.meter.untagged += 1;
        set_enabled(api, r, false);
        return;
    };
    let want = flags_of(&inputs.camera);
    if want != r.flags {
        once!(warn, made = r.flags, frame = want, "XeSS frame generation: the frame's depth or motion vectors are of another kind than its swap chain was made for; presented without generation (said once)");
        set_enabled(api, r, false);
        return;
    }
    // The colour without the interface, of the back buffer's size only.
    let hudless: Option<(ID3D12Resource, u32)> = if two_planes {
        Some((base.0.clone(), base.1))
    } else if super::hudless_wanted() {
        super::hudless_for(base.0).map(|copy| (copy, D3D12_RESOURCE_STATE_COPY_DEST.0 as u32))
    } else {
        None
    };
    let hudless = hudless.filter(|(t, _)| {
        // SAFETY: a live texture.
        let desc = unsafe { t.GetDesc() };
        [desc.Width as u32, desc.Height] == size
    });
    let Some((hudless, hudless_state)) = hudless else {
        once!(warn, "XeSS frame generation: no colour without the interface of the back buffer's size; presented without generation (said once)");
        r.meter.untagged += 1;
        set_enabled(api, r, false);
        return;
    };
    let camera = inputs.camera;
    // SAFETY: live textures.
    let (depth_desc, motion_desc) = unsafe { (inputs.depth.0.GetDesc(), inputs.motion.0.GetDesc()) };
    let tag = |kind: u32, res: &ID3D12Resource, size: [u32; 2], state: u32| ResourceData {
        kind,
        validity: VALID_ONLY_NOW,
        base: [0, 0],
        size,
        resource: res.as_raw(),
        incoming_state: state as i32,
    };
    let constants = FrameConstants {
        view: IDENTITY,
        projection: IDENTITY,
        jitter: camera.jitter,
        motion_scale: camera.motion_scale,
        reset_history: u32::from(camera.reset || !r.enabled),
        frame_render_time: inputs.frame_ms,
    };
    let raw = list.as_raw();
    // SAFETY: a live context and an open list; the textures are held below
    // until the list has run.
    let code = unsafe {
        let mut code = (api.tag_resource)(r.fg, raw, id, &tag(RES_DEPTH, &inputs.depth.0, [depth_desc.Width as u32, depth_desc.Height], inputs.depth.1));
        if code == SUCCESS {
            code = (api.tag_resource)(r.fg, raw, id, &tag(RES_MOTION_VECTOR, &inputs.motion.0, [motion_desc.Width as u32, motion_desc.Height], inputs.motion.1));
        }
        if code == SUCCESS {
            code = (api.tag_resource)(r.fg, raw, id, &tag(RES_HUDLESS_COLOR, &hudless, size, hudless_state));
        }
        if code == SUCCESS {
            code = (api.tag_constants)(r.fg, id, &constants);
        }
        code
    };
    // Some may have been recorded into the list before a failure: held either way.
    r.held.push_back([inputs.depth.0.clone(), inputs.motion.0.clone()]);
    while r.held.len() > 8 {
        r.held.pop_front();
    }
    if code != SUCCESS {
        once!(warn, code, "XeSS frame generation: a frame could not be tagged; presented without generation (said once)");
        set_enabled(api, r, false);
        return;
    }
    once!(
        info,
        render = ?camera.render,
        depth_size = ?[depth_desc.Width as u32, depth_desc.Height],
        motion_size = ?[motion_desc.Width as u32, motion_desc.Height],
        depth_state = format_args!("{:#x}", inputs.depth.1),
        motion_state = format_args!("{:#x}", inputs.motion.1),
        hudless_state = format_args!("{hudless_state:#x}"),
        two_planes,
        jitter = ?camera.jitter,
        mvec_scale = ?camera.motion_scale,
        "XeSS frame generation: first frame tagged"
    );
    set_enabled(api, r, true);
}

/// XeLL's wait before the frame of `r.id`, once per id.
fn sleep(api: &Api, r: &mut Running) {
    if r.slept != Some(r.id) {
        let started = std::time::Instant::now();
        // SAFETY: a live XeLL context.
        unsafe { (api.xell_sleep)(r.xell, r.id) };
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        r.meter.sleep_ms += f64::from(ms);
        r.meter.sleep_longest_ms = r.meter.sleep_longest_ms.max(ms);
        r.slept = Some(r.id);
    }
}

fn set_enabled(api: &Api, r: &mut Running, on: bool) {
    if r.enabled != on {
        // SAFETY: a live context.
        unsafe { (api.set_enabled)(r.fg, u32::from(on)) };
        r.enabled = on;
        tracing::debug!(on, id = r.id, "XeSS frame generation switched");
        if !on {
            r.meter.pauses += 1;
            SHOWN_EACH.store(0, Relaxed);
        }
    }
}

/// Right before our Present: the frame's id handed to Intel's swap chain.
pub(crate) fn present_begins() {
    let guard = running();
    let Some(r) = guard.as_ref() else { return };
    let Some(api) = api() else { return };
    // SAFETY: live contexts.
    unsafe {
        (api.xell_marker)(r.xell, r.id, XELL_RENDERSUBMIT_END);
        (api.set_present_id)(r.fg, r.id);
        (api.xell_marker)(r.xell, r.id, XELL_PRESENT_START);
    }
}

/// Right after our Present: what it showed, and XeLL's wait for the next frame.
pub(crate) fn present_ends() {
    let mut guard = running();
    let Some(r) = guard.as_mut() else { return };
    let Some(api) = api() else { return };
    let mut status = PresentStatus::default();
    // SAFETY: live contexts and room for the answer.
    unsafe {
        (api.xell_marker)(r.xell, r.id, XELL_PRESENT_END);
        (api.last_status)(r.fg, &mut status);
    }
    r.id = r.id.wrapping_add(1);
    r.meter.presented(status.frames_presented);
    sleep(api, r);
    if r.enabled && status.frame_gen_result < 0 {
        r.meter.failed += 1;
        once!(warn, result = status.frame_gen_result, "XeSS frame generation: generating failed; paused until the next tagged frame (said once)");
        set_enabled(api, r, false);
        return;
    }
    if status.frames_presented > 1 {
        if SHOWN_EACH.swap(status.frames_presented, Relaxed) == 0 {
            once!(info, shown = status.frames_presented, "XeSS frame generation: generating");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_s_upscaler_flags_give_intel_s() {
        let mut camera = plan::Camera {
            jitter: [0.0; 2],
            motion_scale: [1.0; 2],
            render: [960, 540],
            output: [1920, 1080],
            near: 8855.0,
            far: 0.15,
            fov_y: 0.87,
            reset: false,
            flags: plan::FFX_DEPTH_INVERTED,
        };
        assert_eq!(flags_of(&camera), INIT_INVERTED_DEPTH);
        camera.flags = plan::FFX_DEPTH_INVERTED | plan::FFX_MOTION_VECTORS_JITTER_CANCELLATION | plan::FFX_DISPLAY_RESOLUTION_MOTION_VECTORS;
        assert_eq!(flags_of(&camera), INIT_INVERTED_DEPTH | INIT_JITTERED_MV | INIT_HIGH_RES_MV);
    }
}
