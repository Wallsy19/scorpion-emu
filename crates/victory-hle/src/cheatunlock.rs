//! The title's own cheat codes, unlocked.
//!
//! Every cheat effect is done by the title's cheat script; a code typed on
//! the phone only does nothing when its unlock is missing. The script's
//! activation routine maps the cheat to an unlock id and asks one native
//! "is this unlocked?" (two arguments: the id and 0); a no returns
//! silently. Found 2026-11-30 by reading the script: the "unavailable" and
//! "already on" bitsets come before it and are left alone.
//!
//! The native (RVA 0x44cb870) is `push rsi; push rdi; sub rsp, 0x28`, then
//! a lock, the lookup, `*results = (u64) al`, and a tail jump to the
//! unlock. We hook its entry and, for an id on the list only, take its
//! return and write 1 over the result: nothing is written to the title's
//! state, so saves never see it (the title's own "cheats activated"
//! notice still turns saving off while a cheat is on).
//!
//! The ids are the title's data, so they are not in this repository: they
//! are read from `VICTORY_HOME\cheat-unlocks.txt` (one hex id a line, `#`
//! comments), made from the script dump by the re-scripts. No file, or
//! `VICTORY_CHEATS_UNLOCKED=0`: no hook. With the hook in, the mod menu's
//! "Unlock All Cheats" row turns the answer off and on
//! (`victory_gpu::CHEATS_UNLOCKED`, on to start).
//!
//! shortcut: one build's address and prologue; another build's bytes
//! differ and the hook refuses, changing nothing.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use victory_loader::callhook::{self, Regs};

const PREFERRED: usize = 0x1_4000_0000;
const IS_UNLOCKED: usize = 0x044c_b870;
const PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x28];

static IDS: OnceLock<Vec<u32>> = OnceLock::new();
static AFTER: AtomicUsize = AtomicUsize::new(0);
/// Calls logged so far (the first `LOGGED` are, to see whether a code reaches the check at all).
static SEEN: AtomicUsize = AtomicUsize::new(0);
const LOGGED: usize = 64;

thread_local! {
    /// (real return, native context) of each answered call in flight.
    static CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// The ids of a `cheat-unlocks.txt`.
fn parse(text: &str) -> Vec<u32> {
    let mut ids: Vec<u32> = text
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .filter_map(|l| u32::from_str_radix(l.trim_start_matches("0x"), 16).ok())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

unsafe extern "C" fn entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &mut *regs };
    if !victory_gpu::CHEATS_UNLOCKED.load(Ordering::Relaxed) {
        return;
    }
    let ctx = regs.rcx;
    if ctx < 0x1_0000 {
        return;
    }
    // SAFETY: the native's context (args, results, count), which the
    // native itself reads next.
    let (args, count) = unsafe { (*(ctx as *const u64), *((ctx + 0x10) as *const i32)) };
    if count != 2 || args < 0x1_0000 {
        return;
    }
    // SAFETY: two argument slots, as the count says.
    let id = unsafe { *(args as *const u32) };
    let ours = IDS.get().is_some_and(|ids| ids.binary_search(&id).is_ok());
    if SEEN.fetch_add(1, Ordering::Relaxed) < LOGGED {
        tracing::info!(id = format_args!("{id:#010x}"), answered = ours, "cheat unlock: the title asks");
    }
    if ours {
        CALLS.with(|c| c.borrow_mut().push((regs.ret, ctx)));
        regs.ret = AFTER.load(Ordering::Relaxed) as u64;
    }
}

unsafe extern "C" fn returned(_rax: u64, slot: *mut u64) {
    let Some((ret, ctx)) = CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: `after_code`'s return-address slot, and the context the
    // native just wrote its result through.
    unsafe {
        *slot = ret;
        let results = *((ctx + 8) as *const u64);
        if results >= 0x1_0000 {
            *(results as *mut u64) = 1;
        }
    }
}

/// Installs the hook when the id file is there.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    if std::env::var("VICTORY_CHEATS_UNLOCKED").is_ok_and(|v| v == "0") {
        tracing::info!("cheat unlock off (VICTORY_CHEATS_UNLOCKED=0)");
        return;
    }
    let Some(file) = std::env::var_os("VICTORY_HOME").map(|h| std::path::PathBuf::from(h).join("cheat-unlocks.txt")) else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(&file) else {
        tracing::info!(file = %file.display(), "no cheat unlock list: cheats stay as the save has them");
        return;
    };
    let ids = parse(&text);
    if ids.is_empty() {
        return;
    }
    let stub = match callhook::after_stub(returned) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "cheat unlock not installed");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    let n = ids.len();
    let _ = IDS.set(ids);
    // SAFETY: the caller's promise; `hook_entry` checks the prologue.
    match unsafe { callhook::hook_entry(base + IS_UNLOCKED, &PROLOGUE, entered) } {
        Ok(()) => tracing::info!(ids = n, at = format_args!("{:#x}", PREFERRED + IS_UNLOCKED), "cheat codes unlocked"),
        Err(e) => tracing::warn!(error = %e, "cheat unlock skipped: the unlock check differs (another build?)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hex_ids_and_skips_comments() {
        assert_eq!(parse("# list\n0x10\n  ff # x\n\nzz\n10\n"), vec![0x10, 0xff]);
    }
}
