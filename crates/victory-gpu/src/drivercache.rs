//! Lets the NVIDIA driver's shader cache go from memory when the PC runs low.
//!
//! The driver maps its cache files (`...\NVIDIA\DXCache\*.nvph`, gigabytes)
//! into our process. What it reads of them stays in the process's working set
//! after the pipelines are made. The pages are a file's: taken out of the
//! working set they wait in Windows' file cache while nothing else wants the
//! memory, come back with a fault when the driver reads them again, and the
//! files on disk are not touched.
//!
//! A look is taken when less than [`LOW`] of the PC's memory is free, at most
//! every [`EVERY_MS`], on an idle-priority thread. It also adds up what the
//! process has committed by kind, to show where the memory is (2026-12-15: 23 GB
//! in a city with 335 MB of 32 GB free, and frames of 1 to 9 seconds).
//!
//! `VICTORY_DRIVER_CACHE_TRIM=0`: no looks.
//!
//! The idea (the cache's views are cold and can be unlocked out of the working
//! set) is from VODKA's `drivercache.rs` (github.com/skuza-oss/vodka, GPL-3.0);
//! this is written anew.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows_sys::Win32::System::Memory::{
    MEMORY_BASIC_INFORMATION, MemoryRegionInfo, QueryVirtualMemoryInformation, VirtualQuery, VirtualUnlock,
    WIN32_MEMORY_REGION_INFORMATION,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetMappedFileNameW, K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_IDLE,
};

/// Free memory of the PC under which a look is taken.
const LOW: u64 = 4 << 30;
/// Looks are at least this far apart.
const EVERY_MS: u64 = 30_000;
/// Less than this of the cache in memory is left there.
const WORTH: u64 = 64 << 20;
/// Taken out at once: the working set's lock is held for each.
const PIECE: usize = 16 << 20;
const PAGE: usize = 4096;
/// One page in this many is asked about.
const SAMPLE: usize = 16;

/// `WIN32_MEMORY_REGION_INFORMATION`'s flags, from the lowest bit.
const PRIVATE: u32 = 1;
const DATA_FILE: u32 = 1 << 1;
const IMAGE: u32 = 1 << 2;
const PAGE_FILE: u32 = 1 << 3;

/// Whether a mapped file is the driver's shader cache, by the path the system
/// gives (`\Device\HarddiskVolume3\...\NVIDIA\DXCache\x.nvph`).
fn is_driver_cache(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.contains(r"\nvidia\") && path.contains(r"\dxcache\")
}

/// Whether a look is due: memory is low and the last one is long enough ago
/// (`last` 0: none yet).
fn due(free: Option<u64>, now: u64, last: u64) -> bool {
    free.is_some_and(|f| f < LOW) && (last == 0 || now >= last + EVERY_MS)
}

/// Called by the host's sweep, about once a second.
pub(crate) fn tick() {
    static ON: OnceLock<bool> = OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    static LOOKING: AtomicBool = AtomicBool::new(false);
    if !*ON.get_or_init(|| std::env::var_os("VICTORY_DRIVER_CACHE_TRIM").is_none_or(|v| v != "0")) {
        return;
    }
    let now = crate::host::now_ms();
    if !due(crate::host::available_physical_ram(), now, LAST.load(Ordering::Relaxed))
        || LOOKING.swap(true, Ordering::Relaxed)
    {
        return;
    }
    let work = || {
        // SAFETY: this thread's own pseudo handle.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE) };
        look();
        // From the end: a slow look is not followed by the next at once.
        LAST.store(crate::host::now_ms().max(1), Ordering::Relaxed);
        LOOKING.store(false, Ordering::Relaxed);
    };
    if std::thread::Builder::new().name("victory-driver-cache".into()).spawn(work).is_err() {
        LAST.store(now.max(1), Ordering::Relaxed);
        LOOKING.store(false, Ordering::Relaxed);
    }
}

/// What the process has committed, and of files and programs what it has mapped, in bytes.
#[derive(Default)]
struct Kinds {
    private: u64,
    /// Files mapped as data, the driver's cache among them.
    files: u64,
    images: u64,
    /// Sections of the page file: the title's memory.
    sections: u64,
    other: u64,
}

fn look() {
    let began = std::time::Instant::now();
    let free = || crate::host::available_physical_ram().unwrap_or(0) >> 20;
    let free_before = free();
    let (views, kinds) = views();
    let in_memory = || views.iter().map(|&(at, len)| resident(at, len)).sum::<u64>();
    let before = in_memory();
    let take = before >= WORTH;
    if take {
        views.iter().for_each(|&(at, len)| take_out(at, len));
    }
    let after = if take { in_memory() } else { before };
    let mb = |b: u64| b >> 20;
    tracing::info!(
        "driver shader cache (VICTORY_DRIVER_CACHE_TRIM): {} views of {} MB, {} MB of them in memory, {} MB after{}; \
         the PC had {free_before} MB free, {} MB now; the process has committed: {} MB of its own, {} MB in sections, \
         {} MB other; it has mapped {} MB of files and {} MB of programs; {} ms",
        views.len(),
        mb(views.iter().map(|v| v.1 as u64).sum()),
        mb(before),
        mb(after),
        if take { "" } else { " (left there: too little)" },
        free(),
        mb(kinds.private),
        mb(kinds.sections),
        mb(kinds.other),
        mb(kinds.files),
        mb(kinds.images),
        began.elapsed().as_millis(),
    );
}

/// The whole allocation at `at`, whatever its pages' protections; `None` where
/// nothing is, or from a system without the question.
fn allocation(at: usize) -> Option<WIN32_MEMORY_REGION_INFORMATION> {
    // SAFETY: plain data, filled in by the call.
    let mut info: WIN32_MEMORY_REGION_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a question about our own address space; `info` is ours and sized.
    let ok = unsafe {
        QueryVirtualMemoryInformation(
            GetCurrentProcess(),
            at as _,
            MemoryRegionInfo,
            std::ptr::from_mut(&mut info).cast(),
            std::mem::size_of_val(&info),
            std::ptr::null_mut(),
        )
    } != 0;
    (ok && info.RegionSize != 0).then_some(info)
}

fn flags(info: &WIN32_MEMORY_REGION_INFORMATION) -> u32 {
    // SAFETY: both sides of the union are the same 32 bits.
    unsafe { info.Anonymous.Flags }
}

fn mapped_name(at: usize) -> Option<String> {
    let mut name = [0u16; 1024];
    // SAFETY: our own process, and at most `name.len()` units written.
    let n = unsafe { K32GetMappedFileNameW(GetCurrentProcess(), at as _, name.as_mut_ptr(), name.len() as u32) } as usize;
    (n > 0 && n < name.len()).then(|| String::from_utf16_lossy(&name[..n]))
}

/// The cache's views (address and length), and what is committed by kind. Goes
/// from allocation to allocation: the title's memory alone is tens of
/// thousands of regions.
fn views() -> (Vec<(usize, usize)>, Kinds) {
    let (mut found, mut kinds) = (Vec::new(), Kinds::default());
    let mut at = 0x1_0000usize;
    loop {
        // SAFETY: plain data, filled in by the call.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a question about any address; past the last one it answers 0.
        if unsafe { VirtualQuery(at as _, &mut m, std::mem::size_of_val(&m)) } == 0 {
            break;
        }
        let region_end = (m.BaseAddress as usize).saturating_add(m.RegionSize);
        let whole = (!m.AllocationBase.is_null()).then(|| allocation(at)).flatten();
        let end = match whole {
            Some(info) => {
                let (base, len) = (info.AllocationBase as usize, info.RegionSize);
                let kind = flags(&info);
                let sum = match kind {
                    k if k & PRIVATE != 0 => &mut kinds.private,
                    k if k & DATA_FILE != 0 => &mut kinds.files,
                    k if k & IMAGE != 0 => &mut kinds.images,
                    k if k & PAGE_FILE != 0 => &mut kinds.sections,
                    _ => &mut kinds.other,
                };
                // A file's pages are never committed (the file backs them): its whole view.
                *sum += if kind & (DATA_FILE | IMAGE) != 0 { len } else { info.CommitSize } as u64;
                if kind & DATA_FILE != 0 && mapped_name(base).is_some_and(|n| is_driver_cache(&n)) {
                    found.push((base, len));
                }
                region_end.max(base.saturating_add(len))
            }
            None => region_end,
        };
        if end <= at {
            break;
        }
        at = end;
    }
    (found, kinds)
}

/// Bytes of the view in the working set, by one page in [`SAMPLE`].
fn resident(at: usize, len: usize) -> u64 {
    let mut there = 0u64;
    let pages: Vec<usize> = (0..len / PAGE).step_by(SAMPLE).map(|p| at + p * PAGE).collect();
    for some in pages.chunks(4096) {
        let mut ask: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = some
            .iter()
            .map(|&page| {
                // SAFETY: plain data.
                let mut a: PSAPI_WORKING_SET_EX_INFORMATION = unsafe { std::mem::zeroed() };
                a.VirtualAddress = page as _;
                a
            })
            .collect();
        // SAFETY: our own process and an array of the size given; an address
        // with nothing at it is answered as not there.
        let ok = unsafe {
            K32QueryWorkingSetEx(GetCurrentProcess(), ask.as_mut_ptr().cast(), std::mem::size_of_val(&ask[..]) as u32)
        };
        if ok != 0 {
            // SAFETY: both sides of the union are the same bits; the lowest says the page is there.
            there += ask.iter().filter(|a| unsafe { a.VirtualAttributes.Flags } & 1 != 0).count() as u64;
        }
    }
    there * (SAMPLE * PAGE) as u64
}

/// Takes the view out of the working set, a piece at a time. Each piece only
/// while the view is still there: the driver may let it go meanwhile.
fn take_out(at: usize, len: usize) {
    let still = || allocation(at).is_some_and(|i| i.AllocationBase as usize == at && i.RegionSize == len && flags(&i) & DATA_FILE != 0);
    for piece in (0..len).step_by(PIECE) {
        if !still() {
            return;
        }
        // Unlocking pages that are not locked fails, as expected, and takes
        // them out of the working set (as `library::trim` does).
        // SAFETY: only says which pages may leave memory; no byte changes.
        unsafe { VirtualUnlock((at + piece) as _, PIECE.min(len - piece)) };
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drivers_cache_is_known_by_its_folder() {
        assert!(is_driver_cache(r"\Device\HarddiskVolume3\Users\x\AppData\Local\NVIDIA\DXCache\6e9e.nvph"));
        assert!(is_driver_cache(r"\Device\HarddiskVolume3\Users\x\AppData\LocalLow\NVIDIA\PerDriverVersion\DXCache\a.nvph"));
        assert!(!is_driver_cache(r"\Device\HarddiskVolume5\victory\cache\pipelines\host-pipelines.bin"));
        assert!(!is_driver_cache(r"\Device\HarddiskVolume3\Users\x\AppData\Local\AMD\DxCache\a.bin"));
    }

    #[test]
    fn a_look_is_taken_only_with_little_free_and_not_too_often() {
        assert!(!due(None, 100_000, 0));
        assert!(!due(Some(LOW), 100_000, 0));
        assert!(due(Some(LOW - 1), 5, 0));
        assert!(!due(Some(LOW - 1), 100_000 + EVERY_MS - 1, 100_000));
        assert!(due(Some(LOW - 1), 100_000 + EVERY_MS, 100_000));
    }

    /// A file mapped from a folder named as the driver's: found, counted as
    /// in memory, taken out, and its bytes as before.
    #[test]
    fn a_mapped_cache_file_leaves_memory_and_keeps_its_bytes() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile,
        };
        const LEN: usize = 24 << 20;
        let dir = std::env::temp_dir().join(format!("victory-drivercache-{}", std::process::id()));
        let cache = dir.join("NVIDIA").join("DXCache");
        std::fs::create_dir_all(&cache).unwrap();
        let path = cache.join("test.nvph");
        std::fs::write(&path, (0..LEN).map(|i| (i / PAGE) as u8 | 1).collect::<Vec<u8>>()).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        // SAFETY: a file of ours, mapped to be read.
        let (map, view) = unsafe {
            let map = CreateFileMappingW(file.as_raw_handle() as _, std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null());
            (map, MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0))
        };
        let at = view.Value as usize;
        assert_ne!(at, 0);
        // SAFETY: the view just made.
        let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, LEN) };
        let sum = || bytes.iter().step_by(PAGE).map(|&b| u64::from(b)).sum::<u64>();
        let before = sum();
        let (found, kinds) = views();
        let ours = found.iter().copied().find(|v| v.0 == at).expect("the view is found");
        assert!(ours.1 >= LEN && kinds.private > 0 && kinds.images > 0 && kinds.files >= LEN as u64);
        assert!(resident(ours.0, ours.1) >= LEN as u64 / 2);
        take_out(ours.0, ours.1);
        assert!(resident(ours.0, ours.1) <= LEN as u64 / 8);
        assert_eq!(sum(), before);
        // SAFETY: the view and handle made above; `bytes` is not used again.
        unsafe {
            UnmapViewOfFile(view);
            windows_sys::Win32::Foundation::CloseHandle(map);
        }
        drop(file);
        let _ = std::fs::remove_dir_all(dir);
    }
}
