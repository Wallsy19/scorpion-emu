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
//! are only the extra ones. `VICTORY_HOME\native-ask.txt` (read and removed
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
/// Calls logged so far; the first `LOGGED` are.
static CALLED: AtomicUsize = AtomicUsize::new(0);
const LOGGED: usize = 200;

thread_local! {
    /// (real return, native context) of each taken call in flight.
    static CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// Bit 63 of an asked RVA: the native takes no player.
const NO_PLAYER: usize = 1 << 63;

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
    if !victory_gpu::native_asks::ANY.load(Ordering::Relaxed) {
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
unsafe fn call(base: usize, rva: usize, args: &[u64]) -> u64 {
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
    results[0]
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
        let (rva, with_player) = (asked & !NO_PLAYER, asked & NO_PLAYER == 0);
        if rva >= size || extra.len() > 14 {
            tracing::warn!(rva = format_args!("{rva:#x}"), "native call refused: outside the image or too many slots");
            continue;
        }
        let mut args = if with_player { vec![player[0], player[1]] } else { Vec::new() };
        args.extend(&extra);
        // SAFETY: an address in the image the menu names as a native, on the
        // script thread between two natives. shortcut: the menu is trusted to
        // name natives and give them what they take.
        let r = unsafe { call(base, rva, &args) };
        // Every call from the file is logged; a repeat's only while under `LOGGED`.
        if CALLED.fetch_add(1, Ordering::Relaxed) < LOGGED {
            tracing::info!(
                native = format_args!("{:#x}", PREFERRED + rva),
                ?extra,
                result = format_args!("{r:#x}"),
                "native called for the mod menu"
            );
        }
    }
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
}
