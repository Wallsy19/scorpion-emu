//! The title's natives, called for the mod menu on the title's own script
//! thread.
//!
//! A native is `handler(ctx)`: `ctx + 0` the arguments (8-byte slots),
//! `+ 8` the results, `+ 0x10` the argument count (an `i32`; a negative
//! one asks for the native's identity hash instead). An entity handle takes
//! two slots. The handlers read nothing else of `ctx` (seen in every one
//! disassembled, 2026-11-30), and each takes and drops its own lock.
//!
//! Where to call them from: native 0x4504480 (no arguments, two result
//! slots: the player's handle) is called by the scripts many times a frame,
//! always on their thread. Its entry is hooked; while the menu has asked for
//! something ([`victory_gpu::native_asks`]), the hook takes its return, and
//! once it has returned (its lock dropped, the handle written) we call what
//! is due with that handle as the first two slots, then go back to the
//! script. With nothing asked it costs one load a call.
//!
//! An RVA with bit 63 set names a native that takes no player: its slots
//! are only the extra ones. Bit 62 set: not a native but an action of
//! `trainer.rs` (the title's engine functions: cash, weapons, proofs). `VICTORY_HOME\native-ask.txt` (read and removed
//! twice a second while the hook is in) asks the same from a file, a line
//! each: `rva [slots...] [every=ms] [stop]`, hex RVA, decimal or 0x slots;
//! for trying natives in a running game without a rebuild.
//!
//! shortcut: one build's address and prologue; on another the hook refuses
//! and the menu's native rows do nothing.

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

use victory_loader::callhook::{self, Regs};

const PREFERRED: usize = 0x1_4000_0000;
const PLAYER: usize = 0x0450_4480;
const PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30];

static BASE: AtomicUsize = AtomicUsize::new(0);
static SIZE: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
/// Calls logged so far, per native: the first `LOGGED` of each are (so a repeating toggle
/// cannot use up the log and hide a one-off test from `native-ask.txt`).
static CALLED: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());
const LOGGED: usize = 20;
const IS_WAYPOINT_ACTIVE: usize = 0x44c0de0;
const GET_WAYPOINT_COORDS: usize = 0x44be440;
const GET_GROUND_Z: usize = 0x3e85910;
pub(crate) const SET_ENTITY_COORDS: usize = 0x3c13760;
const GROUND_RETRIES: u8 = 30;
const GET_PED_NEARBY_PEDS: usize = 0x04BC_B640;
const SET_PED_MONEY: usize = 0x04BD_A140;
const GET_PED_MONEY: usize = 0x04BC_D440;
const PED_CASH_CAPACITY: usize = 32;

fn parse_ped_cash(value: Option<&str>) -> Option<u16> {
    value?.trim().parse::<u64>().ok().filter(|&n| n != 0).map(|n| n.min(u64::from(u16::MAX)) as u16)
}

fn ped_handles(buffer: &[u64; 66], start: usize, valid: &mut impl FnMut([u64; 2]) -> bool) -> Option<Vec<[u64; 2]>> {
    let count = usize::try_from(buffer[0]).ok()?;
    if count > PED_CASH_CAPACITY || start + count * 2 > buffer.len() { return None; }
    let handles: Vec<_> = (0..count).map(|i| [buffer[start + i * 2], buffer[start + i * 2 + 1]]).collect();
    (!handles.is_empty() && handles.iter().all(|h| h[0] != 0 && valid(*h))).then_some(handles)
}

fn nearby_peds(buffer: &[u64; 66], mut valid: impl FnMut([u64; 2]) -> bool) -> Option<(usize, Vec<[u64; 2]>)> {
    let first = ped_handles(buffer, 1, &mut valid);
    let second = ped_handles(buffer, 2, &mut valid);
    match (first, second) {
        (Some(handles), None) => Some((1, handles)),
        (None, Some(handles)) => Some((2, handles)),
        _ => None,
    }
}

fn ped_cash_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_ped_cash(std::env::var("VICTORY_PED_CASH").ok().as_deref()).is_some())
}

/// Reads `n` u64 cells at `at` in this process; None if any of it is unreadable.
fn read_cells(at: usize, n: usize) -> Option<Vec<u64>> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    let mut out = vec![0u64; n];
    let mut got = 0usize;
    // SAFETY: reads this process; an unreadable address returns failure instead of faulting.
    let ok = unsafe { ReadProcessMemory(-1isize as _, at as _, out.as_mut_ptr().cast(), n * 8, &mut got) } != 0;
    (ok && got == n * 8).then_some(out)
}

fn ped_cash(base: usize, player: [u64; 2]) {
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};
    static AMOUNT: OnceLock<Option<u16>> = OnceLock::new();
    static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    static LAST_LOG: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    static LAST_PATTERN: std::sync::Mutex<Option<[u64; 12]>> = std::sync::Mutex::new(None);
    static LAST_LAYOUT: std::sync::Mutex<Option<usize>> = std::sync::Mutex::new(None);
    static PATTERN_LOGS: AtomicUsize = AtomicUsize::new(0);
    static STOPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Some(amount) = *AMOUNT.get_or_init(|| parse_ped_cash(std::env::var("VICTORY_PED_CASH").ok().as_deref())) else { return };
    if STOPPED.load(Ordering::Relaxed) { return; }
    let now = Instant::now();
    // Writing to peds while the game is still loading crashed the title before the player
    // appeared (2026-12-01 00:00, twice); reading alone did not. Wait VICTORY_PED_CASH_DELAY
    // seconds (default 180) from the first call before doing anything.
    static FIRST: OnceLock<Instant> = OnceLock::new();
    let delay = std::env::var("VICTORY_PED_CASH_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(180u64);
    if now.duration_since(*FIRST.get_or_init(|| now)) < Duration::from_secs(delay) { return; }
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| now.duration_since(t) < Duration::from_secs(2)) { return; }
        *last = Some(now);
    }
    // As the title's scripts call it (0e8e47d1 0x76af8): the address of one cell that
    // receives an array reference, and 0 for the int (we passed -1 before and got empty
    // arrays). Cell 0 of `buffer` is that cell.
    let mut buffer = [0u64; 66];
    let args = [player[0], player[1], buffer.as_mut_ptr() as u64, 0];
    // SAFETY: verified nearby-peds signature, called on the title script thread.
    unsafe { call(base, GET_PED_NEARBY_PEDS, &args[..4]) };
    let pattern: [u64; 12] = buffer[..12].try_into().unwrap_or([0; 12]);
    let mut previous = LAST_PATTERN.lock().unwrap_or_else(|e| e.into_inner());
    if previous.is_none_or(|p| p != pattern) && PATTERN_LOGS.fetch_add(1, Ordering::Relaxed) < 10 {
        tracing::info!(raw = ?pattern, "ped cash: nearby-peds buffer sample");
        *previous = Some(pattern);
    }
    drop(previous);
    // This build writes a reference into cell 0 (a script array it allocates, freed soon
    // after; 2026-11-30 23:45 run) and leaves the rest zero. Follow it: read its start and
    // try "count, then 2-cell handles" at the offsets a script array plausibly uses.
    if buffer[0] > 0x1_0000 && buffer[1..].iter().all(|&v| v == 0) {
        let at = buffer[0] as usize;
        if let Some(raw) = read_cells(at, 2 + 2 * PED_CASH_CAPACITY + 4) {
            // Log the head, and more of it once the length half of cell 1 is non-zero (peds came back).
            let len = raw[1] & 0xFFFF_FFFF;
            static WITH_PEDS: AtomicUsize = AtomicUsize::new(0);
            if len > 0 && WITH_PEDS.fetch_add(1, Ordering::Relaxed) < 6 {
                tracing::info!(at = format_args!("{at:#x}"), len, cells = ?&raw[..raw.len().min(24)], "ped cash: array with peds (read only)");
            } else if len == 0 && PATTERN_LOGS.load(Ordering::Relaxed) < 14 {
                tracing::info!(at = format_args!("{at:#x}"), head = ?&raw[..10], "ped cash: the array the native returned");
            }
        }
        // Layout seen 2026-11-30 23:56 with a ped near: cell 1 = length (low half) | capacity
        // (high half), cell 2 = element size 16, elements (2-cell ped handles) from cell 5.
        if let Some(raw) = read_cells(at, 5 + 2 * PED_CASH_CAPACITY) {
            let len = (raw[1] & 0xFFFF_FFFF) as usize;
            if raw[2] != 16 || len > PED_CASH_CAPACITY { return; }
            // Diagnosis (writes crashed 2 s later, 2026-12-01 00:05): log the player's handle
            // next to the elements to compare shapes, and set ONE ped only, without reading back.
            static SHOWN: AtomicUsize = AtomicUsize::new(0);
            if SHOWN.fetch_add(1, Ordering::Relaxed) < 3 {
                let elems: Vec<String> = (0..len.min(4)).map(|i| format!("[{:#018x}, {:#018x}]", raw[5 + 2 * i], raw[6 + 2 * i])).collect();
                tracing::info!(player = format_args!("[{:#018x}, {:#018x}]", player[0], player[1]), elements = %elems.join(" "), "ped cash: handle shapes");
            }
            let mut set = 0usize;
            if len > 0 && std::env::var("VICTORY_PED_CASH_WRITE").as_deref() == Ok("1") {
                // Every nearby ped, set only: the read-back (GET_PED_MONEY) is what crashed
                // (a single set held, 2026-12-01 00:14).
                for i in 0..len {
                    let h = [raw[5 + 2 * i], raw[6 + 2 * i]];
                    if h[0] == 0 { continue; }
                    // All peds at once crashed (00:19); one ped held. Only living humans that
                    // are not players: IS_PED_HUMAN 0x4BD0A10, IS_ENTITY_DEAD 0x3C0DDB0,
                    // IS_PED_A_PLAYER 0x4BCFB50 (NativeDB, 1 result each).
                    let human = unsafe { call(base, 0x04BD_0A10, &[h[0], h[1]])[0] } as u8 != 0;
                    let dead = unsafe { call(base, 0x03C0_DDB0, &[h[0], h[1]])[0] } as u8 != 0;
                    let player_ped = unsafe { call(base, 0x04BC_FB50, &[h[0], h[1]])[0] } as u8 != 0;
                    if !human || dead || player_ped { continue; }
                    unsafe { call(base, SET_PED_MONEY, &[h[0], h[1], u64::from(amount)]) };
                    set += 1;
                }
            }
            let mut last_log = LAST_LOG.lock().unwrap_or_else(|e| e.into_inner());
            if last_log.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(10)) {
                tracing::info!(count = set, nearby = len, amount, "ped cash: set {set} of {len} nearby peds to ${amount}");
                *last_log = Some(now);
            }
        }
        return;
    }
    if buffer[0] == PED_CASH_CAPACITY as u64 && buffer[1..].iter().all(|&v| v == 0) {
        if !STOPPED.swap(true, Ordering::Relaxed) { tracing::warn!("ped cash stopped: nearby-peds native wrote nothing"); }
        return;
    }
    if buffer[0] == 0 { return; }
    // The layout is confirmed by effect, not guessed: peds with $0 are common, so a
    // "carries cash" check would reject the list. Try the known layout first, else each
    // candidate in turn: set the cash, read it back, and keep the layout whose read-back
    // matches. Natives look handles up and ignore ones that do not resolve.
    let known = *LAST_LAYOUT.lock().unwrap_or_else(|e| e.into_inner());
    let order: &[usize] = match known { Some(1) => &[1], Some(2) => &[2], _ => &[1, 2] };
    let mut chosen = None;
    for &layout in order {
        let Some(handles) = ped_handles(&buffer, layout, &mut |h| h[0] != 0) else { continue };
        let mut matched = 0usize;
        for h in &handles {
            unsafe { call(base, SET_PED_MONEY, &[h[0], h[1], u64::from(amount)]) };
            if unsafe { call(base, GET_PED_MONEY, &[h[0], h[1]])[0] } as u16 == amount { matched += 1; }
        }
        if matched > 0 { chosen = Some((layout, matched)); break; }
    }
    let Some((layout, set)) = chosen else {
        static MISSES: AtomicUsize = AtomicUsize::new(0);
        if MISSES.fetch_add(1, Ordering::Relaxed) < 5 { tracing::warn!(count = buffer[0], "ped cash: no layout's read-back matched; trying again in 2 s"); }
        return;
    };
    let mut last_layout = LAST_LAYOUT.lock().unwrap_or_else(|e| e.into_inner());
    if *last_layout != Some(layout) {
        tracing::info!(layout, "ped cash: nearby-peds layout confirmed by read-back");
        *last_layout = Some(layout);
    }
    drop(last_layout);
    let mut last_log = LAST_LOG.lock().unwrap_or_else(|e| e.into_inner());
    if last_log.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(10)) {
        tracing::info!(count = set, amount, "ped cash: set {set} peds to ${amount}");
        *last_log = Some(now);
    }
}

struct Waypoint { cells: [u64; 2], retries: u8 }
static WAYPOINT: std::sync::Mutex<Option<Waypoint>> = std::sync::Mutex::new(None);

pub(crate) fn vector_cells(x: f32, y: f32, z: f32) -> [u64; 2] {
    [u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32), u64::from(z.to_bits())]
}

pub(crate) fn vector_from_cells(cells: [u64; 2]) -> [f32; 3] {
    [f32::from_bits(cells[0] as u32), f32::from_bits((cells[0] >> 32) as u32), f32::from_bits(cells[1] as u32)]
}

fn teleport_waypoint(base: usize, player: [u64; 2]) {
    let mut seq = WAYPOINT.lock().unwrap_or_else(|e| e.into_inner());
    if seq.is_none() && victory_gpu::native_asks::take_teleport_waypoint() {
        tracing::info!(native = format_args!("{:#x}", PREFERRED + IS_WAYPOINT_ACTIVE), "waypoint step 1: checking active waypoint");
        // SAFETY: verified no-argument native handler in the mapped image, on its script thread.
        let active = unsafe { call(base, IS_WAYPOINT_ACTIVE, &[]) }[0] != 0;
        tracing::info!(active, "waypoint step 1 complete");
        if active {
            tracing::info!(native = format_args!("{:#x}", PREFERRED + GET_WAYPOINT_COORDS), "waypoint step 2: reading coordinates");
            // SAFETY: verified no-argument native handler in the mapped image, on its script thread.
            let cells = unsafe { call(base, GET_WAYPOINT_COORDS, &[]) };
            *seq = Some(Waypoint { cells: [cells[0], cells[1]], retries: 0 });
            tracing::info!(coords = ?vector_from_cells([cells[0], cells[1]]), "waypoint step 2 complete");
        } else {
            tracing::info!("waypoint teleport stopped: no active waypoint");
        }
    }
    let Some(mut waypoint) = seq.take() else { return };
    let [x, y, _] = vector_from_cells(waypoint.cells);
    let mut ground_z = 0.0f32;
    let mut normal = [0.0f32; 3];
    let probe = vector_cells(x, y, 1000.0);
    let args = [probe[0], probe[1], (&mut ground_z as *mut f32) as u64, normal.as_mut_ptr() as u64];
    tracing::info!(native = format_args!("{:#x}", PREFERRED + GET_GROUND_Z), retry = waypoint.retries, "waypoint step 3: querying ground height");
    // SAFETY: verified 2 vector slots and two writable output pointers expected by this native.
    let found = unsafe { call(base, GET_GROUND_Z, &args) }[0] != 0;
    tracing::info!(found, ground_z, normal = ?normal, "waypoint step 3 complete");
    if !found {
        waypoint.retries += 1;
        if waypoint.retries <= GROUND_RETRIES {
            *seq = Some(waypoint);
            victory_gpu::native_asks::wake();
        } else {
            tracing::warn!(attempts = waypoint.retries, "waypoint teleport stopped: ground height was not found");
        }
        return;
    }
    let dest = vector_cells(x, y, ground_z + 1.0);
    let args = [player[0], player[1], dest[0], dest[1], 0, 0, 0, 0, (-1.0f32).to_bits() as u64];
    tracing::info!(native = format_args!("{:#x}", PREFERRED + SET_ENTITY_COORDS), coords = ?vector_from_cells(dest), "waypoint step 4: setting player coordinates");
    // SAFETY: verified nine argument slots (entity, vector, four booleans, float).
    unsafe { call(base, SET_ENTITY_COORDS, &args) };
    tracing::info!("waypoint step 4 complete: player moved to waypoint");
}

fn log_this(rva: usize) -> bool {
    let mut c = CALLED.lock().unwrap_or_else(|e| e.into_inner());
    match c.iter_mut().find(|e| e.0 == rva) {
        Some(e) => {
            e.1 += 1;
            e.1 <= LOGGED
        }
        None => {
            c.push((rva, 1));
            true
        }
    }
}

thread_local! {
    /// (real return, native context) of each taken call in flight.
    static CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// Bit 63 of an asked RVA: the native takes no player.
const NO_PLAYER: usize = 1 << 63;
/// Bit 61 of an asked RVA: the native takes the vehicle the player is using in the player's
/// place (its two-slot handle from `GET_VEHICLE_PED_IS_USING`); not called on foot.
const VEHICLE: usize = 1 << 61;
/// `GET_VEHICLE_PED_IS_USING(ped, b1)`, two result slots (NativeDB for this build: corroborated).
pub(crate) const GET_VEHICLE_PED_IS_USING: usize = 0x4bf_5050;

/// The asks of a `native-ask.txt` line: (rva, slots, every ms) or a stop.
fn parse_line(line: &str) -> Option<(usize, Vec<u64>, Option<u32>)> {
    let mut words = line.split_whitespace();
    let num = |w: &str| match w.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => w.parse::<i64>().ok().map(|v| v as u64),
    };
    let rva = usize::from_str_radix(words.next()?.trim_start_matches("0x"), 16).ok()?;
    let (mut extra, mut every) = (Vec::new(), Some(0));
    for w in words {
        if w == "stop" {
            every = None;
        } else if let Some(ms) = w.strip_prefix("every=") {
            every = Some(ms.parse().ok()?);
        } else {
            extra.push(num(w)?);
        }
    }
    Some((rva, extra, every))
}

/// Takes `native-ask.txt` if it is there (at most twice a second).
fn ask_file() {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed().as_millis() < 500) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    crate::writewatch::poll(BASE.load(Ordering::Relaxed), SIZE.load(Ordering::Relaxed));
    let Some(path) = std::env::var_os("VICTORY_HOME").map(|h| std::path::PathBuf::from(h).join("native-ask.txt")) else { return };
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    let _ = std::fs::remove_file(&path);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        match parse_line(line) {
            Some((rva, _, None)) => victory_gpu::native_asks::stop(rva),
            Some((rva, extra, Some(every))) => {
                tracing::info!(line, "native asked from the file");
                victory_gpu::native_asks::ask(rva, extra, every);
            }
            None => tracing::warn!(line, "native-ask.txt: a line not understood"),
        }
    }
}

unsafe extern "C" fn entered(regs: *mut Regs) {
    ask_file();
    // Ped cash runs in the same after-return step, so it keeps the hook busy on its own
    // (the first run only worked once a menu toggle was on).
    if !victory_gpu::native_asks::ANY.load(Ordering::Relaxed) && !ped_cash_on() {
        return;
    }
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &mut *regs };
    if regs.rcx < 0x1_0000 {
        return;
    }
    CALLS.with(|c| c.borrow_mut().push((regs.ret, regs.rcx)));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

/// Calls native `rva` with `args`; its first result slot.
///
/// # Safety
/// `rva` is a native's handler in the mapped image, and `args` what it takes.
pub(crate) unsafe fn call(base: usize, rva: usize, args: &[u64]) -> [u64; 8] {
    let mut slots = [0u64; 16];
    slots[..args.len()].copy_from_slice(args);
    let mut results = [0u64; 8];
    let mut ctx = [0u64; 8];
    ctx[0] = slots.as_mut_ptr() as u64;
    ctx[1] = results.as_mut_ptr() as u64;
    ctx[2] = args.len() as u64;
    // SAFETY: the caller's promise; a handler is `extern "C" fn(ctx)` (rcx).
    let handler: unsafe extern "C" fn(*mut u64) = unsafe { std::mem::transmute::<usize, _>(base + rva) };
    // SAFETY: as above; `ctx` lives across the call.
    unsafe { handler(ctx.as_mut_ptr()) };
    results
}

unsafe extern "C" fn returned(_rax: u64, slot: *mut u64) {
    let Some((ret, ctx)) = CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: `after_code`'s return-address slot; the native just wrote the
    // player's two-slot handle through `ctx + 8`.
    let player = unsafe {
        *slot = ret;
        let results = *((ctx + 8) as *const u64);
        if results < 0x1_0000 {
            return;
        }
        *(results as *const [u64; 2])
    };
    let (base, size) = (BASE.load(Ordering::Relaxed), SIZE.load(Ordering::Relaxed));
    for (asked, extra) in victory_gpu::native_asks::due() {
        if asked & crate::trainer::ENGINE != 0 {
            // SAFETY: the script thread between two natives; `trainer::run` checks the image.
            unsafe { crate::trainer::run(base, size, player, asked & !(crate::trainer::ENGINE | NO_PLAYER), &extra) };
            continue;
        }
        let (rva, with_player) = (asked & !(NO_PLAYER | VEHICLE), asked & NO_PLAYER == 0);
        if rva >= size || extra.len() > 14 {
            tracing::warn!(rva = format_args!("{rva:#x}"), "native call refused: outside the image or too many slots");
            continue;
        }
        let target = if asked & VEHICLE != 0 {
            // SAFETY: a native of the image taking the player's ped, on the script thread.
            let r = unsafe { call(base, GET_VEHICLE_PED_IS_USING, &[player[0], player[1], 0]) };
            if r[0] == 0 && r[1] == 0 {
                continue;
            }
            [r[0], r[1]]
        } else {
            player
        };
        let mut args = if with_player { vec![target[0], target[1]] } else { Vec::new() };
        args.extend(&extra);
        // SAFETY: an address in the image the menu names as a native, on the
        // script thread between two natives. shortcut: the menu is trusted to
        // name natives and give them what they take.
        let r = unsafe { call(base, rva, &args) }[0];
        if log_this(asked) {
            tracing::info!(
                native = format_args!("{:#x}", PREFERRED + rva),
                ?extra,
                result = format_args!("{r:#x}"),
                "native called for the mod menu"
            );
        }
    }
    teleport_waypoint(base, player);
    ped_cash(base, player);
}

/// Installs the hook.
///
/// # Safety
/// `base` is the mapped title image of `size` bytes and no title thread runs yet.
pub unsafe fn install(base: usize, size: usize) {
    let stub = match callhook::after_stub(returned) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "mod menu natives not installed");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    BASE.store(base, Ordering::Relaxed);
    SIZE.store(size, Ordering::Relaxed);
    // SAFETY: the caller's promise; `hook_entry` checks the prologue.
    match unsafe { callhook::hook_entry(base + PLAYER, &PROLOGUE, entered) } {
        Ok(()) => tracing::info!(at = format_args!("{:#x}", PREFERRED + PLAYER), "mod menu natives ready"),
        Err(e) => tracing::warn!(error = %e, "mod menu natives skipped: the player native differs (another build?)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ask_lines() {
        assert_eq!(parse_line("4bcd440"), Some((0x4bcd440, vec![], Some(0))));
        assert_eq!(parse_line("0x3c14370 1 every=1000"), Some((0x3c14370, vec![1], Some(1000))));
        assert_eq!(parse_line("8000000003e90b70 0x5 -1"), Some((0x8000_0000_03e9_0b70, vec![5, u64::MAX], Some(0))));
        assert_eq!(parse_line("3c14370 stop"), Some((0x3c14370, vec![], None)));
        assert_eq!(parse_line("zz"), None);
    }

    #[test]
    fn packs_and_unpacks_vector_cells() {
        let cells = vector_cells(1.25, -2.5, 1000.0);
        assert_eq!(cells, [0xc020_0000_3fa0_0000, 0x447a_0000]);
        assert_eq!(vector_from_cells(cells), [1.25, -2.5, 1000.0]);
    }

    #[test]
    fn parses_and_clamps_ped_cash() {
        assert_eq!(parse_ped_cash(None), None);
        assert_eq!(parse_ped_cash(Some("0")), None);
        assert_eq!(parse_ped_cash(Some("nope")), None);
        assert_eq!(parse_ped_cash(Some(" 42 ")), Some(42));
        assert_eq!(parse_ped_cash(Some("65535")), Some(65535));
        assert_eq!(parse_ped_cash(Some("99999")), Some(65535));
        assert_eq!(parse_ped_cash(Some("99999999999")), Some(65535));
    }

    #[test]
    fn parses_only_unambiguous_nearby_ped_layouts() {
        let mut first = [0u64; 66];
        first[0] = 1;
        first[1] = 0x1234;
        first[2] = 0x5678;
        assert_eq!(nearby_peds(&first, |h| h == [0x1234, 0x5678]), Some((1, vec![[0x1234, 0x5678]])));

        let mut second = [0u64; 66];
        second[0] = 1;
        second[2] = 0x1234;
        second[3] = 0x5678;
        assert_eq!(nearby_peds(&second, |h| h == [0x1234, 0x5678]), Some((2, vec![[0x1234, 0x5678]])));

        let mut ambiguous = [0u64; 66];
        ambiguous[0] = 1;
        ambiguous[1] = 0x1111;
        ambiguous[2] = 0x2222;
        ambiguous[3] = 0x3333;
        assert_eq!(nearby_peds(&ambiguous, |_| true), None);
    }
}
