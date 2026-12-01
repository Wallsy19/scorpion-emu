//! Opt-in chosen-amount variant of the title's cash cheat. The original VM
//! function is copied into its own program's writable zero tail and its one
//! verified amount operand is changed. No game bytes are kept in this crate.

use std::sync::{Mutex, atomic::{AtomicUsize, Ordering}};
use std::time::{Duration, Instant};

use crate::scriptvm::Encoding;

const PROGRAM_ID: u32 = 0xC360_7FD5;
/// c3607fd5 fn 0x403f0(this) reads this+0x258 (the cheat object's flag word the gate uses)
/// and the engine calls it in ordinary play (2026-11-30 20:30 run); 0x9812e, the first
/// choice, was never called.
const CAPTURE_OFFSET: i32 = 0x403F0;
const SOURCE_OFFSET: usize = 0x40FF1;
const SOURCE_END: usize = 0x412AD;
const AMOUNT_OPERAND: usize = 0xF;
const ORIGINAL_AMOUNT: u32 = 0x3D090;
static ENABLED: AtomicUsize = AtomicUsize::new(0);
static PLACEMENT_PROGRAM: AtomicUsize = AtomicUsize::new(0);
static CAPTURE_LOGGED: AtomicUsize = AtomicUsize::new(0);
static RECEIVER: AtomicUsize = AtomicUsize::new(0);
static CHEAT_PROGRAM: AtomicUsize = AtomicUsize::new(0);
static CALLS_LEFT: AtomicUsize = AtomicUsize::new(0);
static PLACEMENT: Mutex<Option<(usize, i32, Vec<u8>)>> = Mutex::new(None);
static ASK_LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Which c3607fd5 functions the engine calls, with argument cell 0 and whether that cell
/// looks like the cheat object (`valid_receiver`): 0x9812e was not called in ordinary play
/// (2026-11-30 20:25 run), so this finds an entry that is. Logged every 5 s, 10 times.
fn note_offset(offset: i32, args_ptr: usize) {
    static SEEN: Mutex<(Vec<(i32, u64, u64, bool)>, Option<Instant>, u32)> = Mutex::new((Vec::new(), None, 0));
    let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if g.2 >= 10 { return; }
    let cell0 = read(args_ptr, 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])));
    match g.0.iter_mut().find(|e| e.0 == offset) {
        Some(e) => e.1 += 1,
        None => if g.0.len() < 48 { let ok = valid_receiver(cell0 as usize); g.0.push((offset, 1, cell0, ok)); },
    }
    if g.1.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
        g.1 = Some(Instant::now()); g.2 += 1;
        let list = g.0.iter().map(|(o, n, c, ok)| format!("{o:#x} x{n} cell0={c:#x}{}", if *ok { " receiver-shaped" } else { "" })).collect::<Vec<_>>().join(", ");
        tracing::info!(report = g.2, offsets = %list, "money: c3607fd5 functions the engine calls");
    }
}

fn read(at: usize, n: usize) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    let mut bytes = vec![0u8; n];
    let mut got = 0usize;
    // SAFETY: this reads the current process; invalid pointers return failure.
    (unsafe { ReadProcessMemory(-1isize as _, at as _, bytes.as_mut_ptr().cast(), n, &mut got) } != 0 && got == n).then_some(bytes)
}

fn committed_rw(at: usize, n: usize) -> bool {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery};
    // SAFETY: VirtualQuery fills the record for an arbitrary address.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { VirtualQuery(at as _, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 { return false; }
    info.State == MEM_COMMIT && info.Protect & 0xff == PAGE_READWRITE && at >= info.BaseAddress as usize
        && at.checked_add(n).is_some_and(|end| end <= (info.BaseAddress as usize).saturating_add(info.RegionSize))
}

fn region_end(at: usize) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery};
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: VirtualQuery fills the record for an arbitrary address.
    if unsafe { VirtualQuery(at as _, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 { return None; }
    (info.State == MEM_COMMIT && info.Protect & 0xff == PAGE_READWRITE).then(|| (info.BaseAddress as usize).saturating_add(info.RegionSize))
}

fn patch_operand(enc: &Encoding, code: &mut [u8], amount: u32) -> bool {
    let Some(bytes) = code.get_mut(AMOUNT_OPERAND..AMOUNT_OPERAND + 4) else { return false; };
    let before = enc.operand(bytes);
    if before.as_slice() != ORIGINAL_AMOUNT.to_le_bytes() { return false; }
    bytes.copy_from_slice(&enc.store_operand(&amount.to_le_bytes()));
    enc.operand(bytes).as_slice() == amount.to_le_bytes()
}

fn parse_ask(text: &str) -> Option<u32> {
    let mut lines = text.lines();
    let line = lines.next()?;
    if lines.next().is_some() || line.is_empty() || !line.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let amount: u32 = line.parse().ok()?;
    (1..=10_000_000).contains(&amount).then_some(amount)
}

fn valid_receiver(this: usize) -> bool {
    if this < 0x10000 { return false; }
    let owner = read(this.saturating_add(0x240), 8)
        .map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])) as usize)
        .unwrap_or(0);
    owner >= 0x10000 && read(owner, 8).is_some() && read(this.saturating_add(0x258), 4).is_some()
}

fn take_ask() -> Option<u32> {
    let mut last = ASK_LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) { return None; }
    *last = Some(Instant::now());
    drop(last);
    let Some(path) = std::env::var_os("VICTORY_HOME").map(std::path::PathBuf::from).map(|p| p.join("money-ask.txt")) else {
        tracing::info!("money: VICTORY_HOME is unset; no ask file checked"); return None;
    };
    let text = match std::fs::read_to_string(&path) { Ok(text) => text, Err(_) => return None };
    let _ = std::fs::remove_file(path);
    match parse_ask(&text) {
        Some(amount) => { tracing::info!(amount, "money: accepted chosen amount ask"); Some(amount) }
        None => { tracing::warn!("money: rejected ask; expected one decimal amount from 1 through 10000000"); None }
    }
}

fn locate(program: usize, base: usize) -> Option<(usize, i32, Vec<u8>)> {
    if read(program + 0x10, 4)? != PROGRAM_ID.to_le_bytes() { tracing::warn!("money: program id changed; refusing placement"); return None; }
    let code = usize::try_from(u64::from_le_bytes(read(program + 0xE8, 8)?.try_into().ok()?)).ok()?;
    let size = u32::from_le_bytes(read(program + 0xF8, 4)?.try_into().ok()?) as usize;
    if code < 0x10000 || size < SOURCE_END || size > 64 * 1024 * 1024 { tracing::warn!("money: invalid program code range"); return None; }
    let source = read(code.checked_add(SOURCE_OFFSET)?, SOURCE_END - SOURCE_OFFSET)?;
    let enc = unsafe { Encoding::read(base) }?;
    let operand = enc.operand(source.get(AMOUNT_OPERAND..AMOUNT_OPERAND + 4)?);
    if operand.as_slice() != ORIGINAL_AMOUNT.to_le_bytes() { tracing::warn!("money: source amount operand did not decode to 0x0003d090"); return None; }
    let end = region_end(code.checked_add(size - 1)?)?;
    if end < code || end - code > 64 * 1024 * 1024 { tracing::warn!("money: program view exceeds scan limit"); return None; }
    let view = read(code, end - code)?;
    let last = view.iter().rposition(|&byte| byte != 0)?;
    let start = code.checked_add(last + 1)?.checked_add(4096)?.checked_add(15)? & !15;
    if start.checked_add(source.len())? > end || !committed_rw(start, source.len()) || read(start, source.len())?.iter().any(|&b| b != 0) {
        tracing::warn!("money: no committed writable zero tail with enough room"); return None;
    }
    let offset = i32::try_from(start.checked_sub(code)?).ok()?;
    tracing::info!(code = format_args!("{code:#x}"), at = format_args!("{start:#x}"), offset, bytes = source.len(), "money: clone placement validated");
    // SAFETY: destination is wholly committed RW, zero, and within the program's view.
    unsafe { std::ptr::copy_nonoverlapping(source.as_ptr(), start as *mut u8, source.len()); }
    if read(start, source.len())? != source { tracing::warn!("money: cloned bytes did not verify"); return None; }
    tracing::info!("money: source function cloned and verified");
    Some((start, offset, source))
}

pub fn initialize(_base: usize) {
    ENABLED.store(1, Ordering::Relaxed);
    tracing::info!("money: enabled; waiting to learn c3607fd5 and capture its cheat object");
}

pub(crate) fn enabled() -> bool { ENABLED.load(Ordering::Relaxed) != 0 }

pub(crate) fn observe(base: usize, thread: usize, fnref: usize, program: usize, nest: u32, call_rva: usize, guarded: bool, args_ptr: usize) {
    // Called at every script_call entry: learn the cheat program and its object when an
    // engine call goes into it, and take an ask at any idle entry (calls into c3607fd5
    // are rare, so waiting for one would hold the ask indefinitely).
    let is_cheat_program = read(program + 0x10, 4).as_deref() == Some(PROGRAM_ID.to_le_bytes().as_slice());
    if is_cheat_program { CHEAT_PROGRAM.store(program, Ordering::Relaxed); }
    let offset = if is_cheat_program { fnref.checked_add(0).and_then(|p| read(p, 4)).map(|b| i32::from_le_bytes(b.try_into().unwrap_or([0; 4]))) } else { None };
    if let Some(off) = offset { note_offset(off, args_ptr); }
    if offset == Some(CAPTURE_OFFSET) {
        let this = read(args_ptr, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])) as usize).unwrap_or(0);
        if valid_receiver(this) {
            RECEIVER.store(this, Ordering::Relaxed);
            if CAPTURE_LOGGED.compare_exchange(0, 1, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
                tracing::info!("money: captured valid cheat object from c3607fd5:0x403f0");
            }
        } else {
            static WARNED: AtomicUsize = AtomicUsize::new(0);
            if WARNED.fetch_add(1, Ordering::Relaxed) < 5 { tracing::warn!("money: c3607fd5:0x403f0 receiver failed validation"); }
        }
    }
    if nest != 0 || guarded { return; }
    let program = CHEAT_PROGRAM.load(Ordering::Relaxed);
    if program == 0 { return; }
    if let Some(asked) = take_ask() {
        let calls = asked.div_ceil(ORIGINAL_AMOUNT).min(40);
        CALLS_LEFT.store(calls as usize, Ordering::Relaxed);
        tracing::info!(asked, calls, "money: will call the $250,000 function this many times");
    }
    if CALLS_LEFT.load(Ordering::Relaxed) == 0 { return; }
    let amount = ORIGINAL_AMOUNT;

    let this = RECEIVER.load(Ordering::Relaxed);
    if !valid_receiver(this) { tracing::warn!("money: no currently valid captured receiver; refusing call"); return; }
    // No copy: the cheat program's code view has no free room (1 byte after its last byte,
    // 2026-11-30 20:44), and the copy's object types only resolve inside that program. So the
    // title's own $250,000 function is called as it is, once per idle entry, until the asked
    // amount is covered (each call adds up to 250,000, capped by the game per container).
    let _ = (&PLACEMENT, &PLACEMENT_PROGRAM);
    let offset: i32 = SOURCE_OFFSET as i32;
    if read(program + 0x10, 4).as_deref() != Some(PROGRAM_ID.to_le_bytes().as_slice()) { tracing::warn!("money: program id changed; refusing call"); return; }
    let args = [this as u64, 1u64];
    let mut results = [0u64; 2];
    let fnref = [offset as u32 as u64, program as u64];
    let Some(before) = read(thread + 0x10, 1).map(|b| b[0]) else { tracing::warn!("money: thread state unreadable; refusing call"); return; };
    let call: unsafe extern "C" fn(usize, *const u8, u32, *const u64, *mut u64, u32) = unsafe { std::mem::transmute(base + call_rva) };
    crate::scriptvm::with_script_call_guard(|| {
        // SAFETY: hook uses the verified image entry and validated synchronous buffers.
        crate::scriptvm::under_heap_2(base, "money", || unsafe { call(thread, fnref.as_ptr().cast(), 2, args.as_ptr(), results.as_mut_ptr(), 0); });
    });
    // SAFETY: restore the state byte observed immediately before the VM call.
    unsafe { ((thread + 0x10) as *mut u8).write_volatile(before); }
    let left = CALLS_LEFT.fetch_sub(1, Ordering::Relaxed).saturating_sub(1);
    tracing::info!(amount, left, "money: $250,000 call done");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoding() -> Encoding { Encoding { word_mul: 0x3315, byte_mul: 0x6D, byte_xor: [0x5A, 0x11, 0x0F, 0xC3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x99] } }

    #[test]
    fn ask_parser_enforces_decimal_bounds_and_single_line() {
        assert_eq!(parse_ask("1\n"), Some(1));
        assert_eq!(parse_ask("10000000"), Some(10_000_000));
        for text in ["0", "10000001", "-1", "+1", "1.0", " 1", "1\n2", ""] { assert_eq!(parse_ask(text), None, "{text:?}"); }
    }

    #[test]
    fn operand_patch_round_trips() {
        let enc = encoding();
        let mut code = vec![0; 32];
        code[AMOUNT_OPERAND..AMOUNT_OPERAND + 4].copy_from_slice(&enc.store_operand(&ORIGINAL_AMOUNT.to_le_bytes()));
        assert!(patch_operand(&enc, &mut code, 987654));
        assert_eq!(enc.operand(&code[AMOUNT_OPERAND..AMOUNT_OPERAND + 4]), 987654u32.to_le_bytes());
        assert!(!patch_operand(&enc, &mut code, 1));
    }
}
