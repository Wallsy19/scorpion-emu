//! NVIDIA's own driver interface (NVAPI: `nvapi64.dll`, installed with the driver; its header is
//! MIT, github.com/NVIDIA/nvapi): card memory the CPU maps on Windows 10, where Direct3D 12 has no
//! GPU upload heaps (`D3D12_HEAP_TYPE_GPU_UPLOAD` needs Windows 11).
//!
//! `NvAPI_D3D12_QueryCpuVisibleVidmem` says how much there is: the card's BAR1, 256 MB without a
//! resizable BAR, much of it the driver's own. `NvAPI_D3D12_CreateCommittedResource` with
//! `NV_D3D12_RESOURCE_FLAG_CPUVISIBLE_VIDMEM` makes an upload buffer there; the flag is a hint the
//! driver honours for upload buffers alone, so shaders read such buffers and never write them.
//! Both since driver 465, Windows 10 and later.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{GUID, Interface};

/// The ids `nvapi_QueryInterface` takes (nvapi_interface.h).
const INITIALIZE: u32 = 0x0150_e828;
const QUERY_CPU_VISIBLE_VIDMEM: u32 = 0x2632_2bc3;
const CREATE_COMMITTED_RESOURCE: u32 = 0x027e_98ae;

/// `NV_RESOURCE_PARAMS_V1`.
#[repr(C)]
struct ResourceParams {
    /// `MAKE_NVAPI_VERSION`: the structure's size, and version 1 in the high half.
    version: u32,
    flags: u32,
}

const RESOURCE_PARAMS_VER_1: u32 = size_of::<ResourceParams>() as u32 | 1 << 16;
const RESOURCE_FLAG_CPUVISIBLE_VIDMEM: u32 = 2;

/// Room left in card memory the CPU maps when a buffer is made there: the driver's own use of
/// BAR1 grows, and a buffer it cannot place there ends up in the PC's memory after all.
const MARGIN: u64 = 16 << 20;

type QueryInterface = unsafe extern "C" fn(u32) -> *mut c_void;
type Initialize = unsafe extern "C" fn() -> i32;
type QueryVidmem = unsafe extern "C" fn(*mut c_void, *mut u64, *mut u64) -> i32;
type CreateCommitted = unsafe extern "C" fn(
    *mut c_void,
    *const D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_FLAGS,
    *const D3D12_RESOURCE_DESC,
    D3D12_RESOURCE_STATES,
    *const D3D12_CLEAR_VALUE,
    *const ResourceParams,
    *const GUID,
    *mut *mut c_void,
    *mut bool,
) -> i32;

struct Nvapi {
    query: QueryVidmem,
    create: CreateCommitted,
}

/// NVAPI, loaded and started once; `None` without an NVIDIA driver, or with one older than 465.
fn nvapi() -> Option<&'static Nvapi> {
    static NVAPI: OnceLock<Option<Nvapi>> = OnceLock::new();
    NVAPI
        .get_or_init(|| {
            use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
            use windows::core::{s, w};
            // SAFETY: the driver's DLL from System32 and its one exported entry point; every
            // function comes from it by its documented id, checked for null, and has the
            // header's signature.
            unsafe {
                let module = LoadLibraryExW(w!("nvapi64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
                let query_interface: QueryInterface =
                    std::mem::transmute(GetProcAddress(module, s!("nvapi_QueryInterface"))?);
                let function = |id: u32| {
                    let f = query_interface(id);
                    (!f.is_null()).then_some(f)
                };
                let initialize: Initialize = std::mem::transmute(function(INITIALIZE)?);
                let status = initialize();
                if status != 0 {
                    tracing::info!(status, "NVAPI did not start");
                    return None;
                }
                Some(Nvapi {
                    query: std::mem::transmute::<*mut c_void, QueryVidmem>(function(QUERY_CPU_VISIBLE_VIDMEM)?),
                    create: std::mem::transmute::<*mut c_void, CreateCommitted>(function(CREATE_COMMITTED_RESOURCE)?),
                })
            }
        })
        .as_ref()
}

/// Bytes of card memory the CPU maps, total and free, as NVAPI reports them.
pub(crate) fn cpu_visible(device: &ID3D12Device) -> Option<(u64, u64)> {
    let api = nvapi()?;
    let (mut total, mut free) = (0u64, 0u64);
    // SAFETY: a live device and two values to write.
    let status = unsafe { (api.query)(device.as_raw(), &mut total, &mut free) };
    (status == 0).then_some((total, free))
}

/// `VICTORY_NVAPI_VIDMEM=1`: the upload buffers `Host::mapped_card_buffer` is asked for (shaders
/// read them only: the submissions' sends with `VICTORY_SEND_BAR=1`) go to card memory the CPU
/// maps through NVAPI where Direct3D 12 has no GPU upload heaps (Windows 10). Off by default:
/// not measured yet, and without a resizable BAR there is little room.
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_NVAPI_VIDMEM").is_some_and(|v| v == "1"))
}

/// Logged once when the device is made: what NVAPI offers.
pub(crate) fn log(device: &ID3D12Device) {
    match cpu_visible(device) {
        Some((total, free)) => tracing::info!(
            total_mb = total >> 20,
            free_mb = free >> 20,
            used = enabled(),
            "card memory the CPU maps through NVAPI (Windows 10 too; VICTORY_NVAPI_VIDMEM=1 puts upload buffers there)"
        ),
        None => tracing::info!("card memory the CPU maps through NVAPI: not offered (no NVIDIA driver, or one older than 465)"),
    }
}

/// An upload buffer of `size` bytes in card memory the CPU maps, mapped for writing; `None` when
/// NVAPI is not there, has no room for it and [`MARGIN`], or refuses.
pub(crate) fn upload_buffer(device: &ID3D12Device, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
    let api = nvapi()?;
    let (_, free) = cpu_visible(device)?;
    if free < size.saturating_add(MARGIN) {
        return None;
    }
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_UPLOAD,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let params = ResourceParams {
        version: RESOURCE_PARAMS_VER_1,
        flags: RESOURCE_FLAG_CPUVISIBLE_VIDMEM,
    };
    let mut raw = std::ptr::null_mut();
    let mut supported = false;
    // SAFETY: a live device; every structure outlives the call, which writes `raw`.
    let status = unsafe {
        (api.create)(
            device.as_raw(),
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            std::ptr::null(),
            &params,
            &ID3D12Resource::IID,
            &mut raw,
            &mut supported,
        )
    };
    if status != 0 || raw.is_null() {
        tracing::warn!(status, size, "NVAPI made no buffer in card memory the CPU maps");
        return None;
    }
    // SAFETY: NVAPI handed over a reference to the new resource.
    let buffer = unsafe { ID3D12Resource::from_raw(raw) };
    let mut data = std::ptr::null_mut();
    // SAFETY: an upload buffer, mapped whole.
    if let Err(e) = unsafe { buffer.Map(0, None, Some(&mut data)) } {
        tracing::warn!(error = %e, size, "an NVAPI buffer in card memory the CPU maps did not map");
        return None;
    }
    note_first(device, size, free);
    Some((buffer, data.cast()))
}

/// The first few buffers: whether the free room went down by them, that is, whether the driver
/// took the hint (it puts an upload buffer in the PC's memory when it does not).
fn note_first(device: &ID3D12Device, size: u64, free_before: u64) {
    static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 4 {
        return;
    }
    let free_after = cpu_visible(device).map_or(0, |(_, free)| free);
    tracing::info!(
        size,
        free_before_mb = free_before >> 20,
        free_after_mb = free_after >> 20,
        on_card = free_after < free_before,
        "an upload buffer through NVAPI"
    );
}

#[cfg(test)]
mod tests {
    /// On an NVIDIA card: NVAPI answers, and an upload buffer it makes is written by the CPU
    /// (skipped elsewhere).
    #[test]
    fn nvapi_reports_card_memory_the_cpu_maps() {
        let Some(host) = crate::host::host() else {
            eprintln!("no host GPU: skipped");
            return;
        };
        let Some((total, free)) = super::cpu_visible(&host.device) else {
            eprintln!("no NVAPI here: skipped");
            return;
        };
        eprintln!("NVAPI: card memory the CPU maps {} MB, {} MB free", total >> 20, free >> 20);
        assert!(total >= free);
        if let Some((buffer, data)) = super::upload_buffer(&host.device, 8 << 20) {
            // SAFETY: a mapped buffer of 8 MB.
            unsafe { data.write_bytes(0x5a, 8 << 20) };
            let after = super::cpu_visible(&host.device).map_or(0, |(_, free)| free);
            eprintln!("an 8 MB upload buffer through NVAPI: {} MB free after it", after >> 20);
            drop(buffer);
        }
    }
}
