//! The title's script VM, seen from outside: groundwork for calling a
//! script function of our own (vehicle spawning needs one: its creation
//! native is async and only works from script code).
//!
//! What is known (2026-11-30, from the executable; addresses at the
//! preferred base): the script manager update (0x1429DFAF0) runs the
//! scripts once a frame, outside the VM. The current script thread is in
//! the title's TLS block at +0x1478. `script_call` (0x143DE1F10, the
//! thread's virtual slot 17) takes (thread, fnref = {i32 offset, u64
//! program at +8}, argc, args, results, retc), copies the arguments to the
//! thread's stack top (+0x90), pushes a call frame and runs the VM. The
//! script heap follows `[thread+8]+0x348` (copied to TLS +0xF38).
//!
//! Script code is stored encoded: an opcode is the stored u16 times a
//! multiplier, an operand byte is (stored ^ key[i]) times another, i the
//! byte's place in the operand. The constants are in the executable
//! (read here from the mapped image: `Encoding::read`).
//!
//! This first step only looks: with `VICTORY_SCRIPT_VM_LOG=1` it hooks the
//! update, logs the current thread six times five seconds apart, and finds
//! program 0x48391B87 (its ped-creation wrapper is the model for ours) and
//! logs its header and the wrapper's stored bytes. Nothing is written.
//!
//! `script_call` itself is also a safe point for a bounded pure-function
//! probe: observed engine entries usually have thread nest +0x60 equal to
//! zero (idle), and the function saves/restores stack top +0x90 and title TLS
//! +0x1478 around a re-entrant VM call. The opt-in probe uses only a program
//! pointer learned from an observed fnref and verifies its id immediately
//! before calling.
//!
//! shortcut: one build's addresses; another build's bytes differ and the
//! hook refuses.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::cell::Cell;
use std::time::Instant;

use victory_loader::callhook::{self, Regs};

const PREFERRED: usize = 0x1_4000_0000;
const UPDATE: usize = 0x029D_FAF0;
const UPDATE_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xEC, 0x50];
/// `script_call`: `push r15; push r14; push r12`.
const SCRIPT_CALL: usize = 0x03DE_1F10;
const SCRIPT_CALL_PROLOGUE: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54];
/// The observed `script_call` return address in the engine's shared vtable wrapper.
const SCRIPT_CALL_WRAPPER_RET: usize = 0x0005_188F;
/// In this build the wrapper's frame is 0x48 bytes; from the entry hook's saved
/// `Regs` (whose `ret` is at stack offset 0), its caller's return address is +0x90.
const SCRIPT_CALL_OUTER_RET_FROM_REGS: usize = 0x90;
/// The program whose ped wrapper ours copies, and where that wrapper is.
const WRAPPER_PROGRAM: u32 = 0x4839_1B87;
/// The wrapper program's pointer, once seen in an fnref (the vehicle spawner places its code there).
static VEHICLE_PROGRAM: AtomicUsize = AtomicUsize::new(0);
const PED_WRAPPER: usize = 0x18247;
const PED_WRAPPER_LEN: usize = 35;

static BASE: AtomicUsize = AtomicUsize::new(0);
static SCRIPT_CALLS_ENABLED: AtomicUsize = AtomicUsize::new(0);
static SCRIPT_CALLS: AtomicUsize = AtomicUsize::new(0);
/// When the hook went in, and how long the probe waits after it (`VICTORY_SCRIPT_CALLS_DELAY`,
/// seconds, default 300): the first run called during loading, 38 s in, and the title's crash
/// reporter started 1.3 s later (2026-11-30 19:46), so the probe now waits for a loaded game.
static SCRIPT_CALLS_START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static SCRIPT_CALLS_DELAY_S: AtomicUsize = AtomicUsize::new(300);
/// Seconds after the start of the last probe call; calls are spread at least 10 s apart.
static SCRIPT_CALLS_LAST_S: AtomicUsize = AtomicUsize::new(0);
static CHEAT_PROGRAM: AtomicUsize = AtomicUsize::new(0);
thread_local! { static SCRIPT_CALL_GUARD: Cell<bool> = const { Cell::new(false) }; }
const CHEAT_PROGRAM_ID: u32 = 0xC360_7FD5;
const CHEAT_FUNCTION: i32 = 0x43B04;
const CHEAT_INPUT: u64 = 0x1CB7_B105;
const CHEAT_EXPECTED: u64 = 0x3ADB_11E6;
static LOGGED: AtomicUsize = AtomicUsize::new(0);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);
/// The vtable wrapper and its caller (both image-relative), and how often since the last report.
static CALLERS: Mutex<Vec<(usize, usize, u64)>> = Mutex::new(Vec::new());
static CALLER_REPORTS: AtomicUsize = AtomicUsize::new(0);
static CALLER_LAST: Mutex<Option<Instant>> = Mutex::new(None);
static CONTEXT_REPORTS: AtomicUsize = AtomicUsize::new(0);
/// Programs seen at `script_call`; bounded so diagnostics cannot grow with title data.
static PROGRAMS: Mutex<[Option<(u32, usize, u64, u64)>; 64]> = Mutex::new([None; 64]);
static SPECIAL_PROGRAMS: Mutex<[bool; 3]> = Mutex::new([false; 3]);
const SPECIAL_PROGRAM_IDS: [u32; 3] = [0xC360_7FD5, 0x4839_1B87, 0x08D1_7348];

/// How script code is stored (see the module).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encoding {
    pub word_mul: u16,
    pub byte_mul: u8,
    pub byte_xor: [u8; 16],
}

/// The multiplicative inverse of an odd `a` modulo 2^bits (Newton).
fn inverse(a: u32, bits: u32) -> u32 {
    let mut x = a;
    for _ in 0..5 {
        x = x.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(x)));
    }
    x & ((1u64 << bits) - 1) as u32
}

impl Encoding {
    /// Reads the constants from the mapped image at `base` (the sites the
    /// interpreter decodes with; see SixNG's notes): `imul r, r, imm32` at
    /// 0x3DE2601, `vpbroadcastw` from `[rip+d]` at 0x3DE257D, `vpxor` from
    /// `[rip+d]` at 0x3DE25A0 (key bytes 0..8) and 0x3DE4354 (8..16).
    ///
    /// # Safety
    /// `base` is the mapped title image of this build.
    pub unsafe fn read(base: usize) -> Option<Encoding> {
        let at = |rva: usize, n: usize| -> Vec<u8> {
            // SAFETY: inside the mapped image (the caller's promise).
            unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec()
        };
        let rip = |rva: usize, len: usize| -> usize {
            let d = at(rva + len - 4, 4);
            (base + rva + len).wrapping_add(i32::from_le_bytes([d[0], d[1], d[2], d[3]]) as isize as usize)
        };
        let imul = at(0x3DE_2601, 6);
        if imul[..2] != [0x69, 0xC7] {
            return None;
        }
        let word = u32::from_le_bytes([imul[2], imul[3], imul[4], imul[5]]);
        if at(0x3DE_257D, 5) != [0xC4, 0xE2, 0x79, 0x79, 0x35] {
            return None;
        }
        // SAFETY: a constant of the image's data.
        let byte = unsafe { *(rip(0x3DE_257D, 9) as *const u8) };
        let mut byte_xor = [0u8; 16];
        for (half, site) in [(0, 0x3DE_25A0), (8, 0x3DE_4354)] {
            if at(site, 4) != [0xC5, 0xF9, 0xEF, 0x05] {
                return None;
            }
            // SAFETY: a 16-byte constant of the image's data.
            let v = unsafe { std::slice::from_raw_parts(rip(site, 8) as *const u8, 16) };
            byte_xor[half..half + 8].copy_from_slice(&v[..8]);
        }
        (word % 2 == 1 && word <= 0xFFFF && byte % 2 == 1).then_some(Encoding { word_mul: word as u16, byte_mul: byte, byte_xor })
    }

    pub fn opcode(&self, stored: u16) -> u16 {
        stored.wrapping_mul(self.word_mul)
    }

    pub fn store_opcode(&self, opcode: u16) -> u16 {
        opcode.wrapping_mul(inverse(u32::from(self.word_mul), 16) as u16)
    }

    pub fn operand(&self, stored: &[u8]) -> Vec<u8> {
        stored.iter().zip(self.byte_xor).map(|(b, k)| (b ^ k).wrapping_mul(self.byte_mul)).collect()
    }

    pub fn store_operand(&self, plain: &[u8]) -> Vec<u8> {
        let inv = inverse(u32::from(self.byte_mul), 8) as u8;
        plain.iter().zip(self.byte_xor).map(|(b, k)| b.wrapping_mul(inv) ^ k).collect()
    }

    /// Store a small instruction sequence using this program's operand key.
    /// Each operand is already in the VM's decoded, little-endian form.
    fn store_instructions(&self, instructions: &[(u16, &[u8])]) -> Vec<u8> {
        let mut code = Vec::new();
        for &(opcode, operand) in instructions {
            code.extend_from_slice(&self.store_opcode(opcode).to_le_bytes());
            code.extend_from_slice(&self.store_operand(operand));
        }
        code
    }

    /// The vehicle wrapper derived from 0e8e47d1's vehicle-creation call.
    /// `stage` (VICTORY_SCRIPT_VEHICLE_STAGE, default 3) cuts the wrapper short to find which
    /// step a crash comes from: 1 = enter and return 0 (our own code runs at all), 2 = also make
    /// the token and return it, 3 = the whole creation call. The 20:30 run (stage 3) ended the
    /// process inside the call with no record.
    pub(crate) fn vehicle_wrapper_stage(&self, stage: u8) -> Vec<u8> {
        match stage {
            1 => self.store_instructions(&[(0x83, &[0xC0]), (0x21, &[]), (0x91, &[])]),
            2 => self.store_instructions(&[(0x83, &[0xC0]), (0x16F, &[0, 0x3C]), (0x8A, &[3, 60]), (0x91, &[])]),
            _ => self.vehicle_wrapper(),
        }
    }

    pub(crate) fn vehicle_wrapper(&self) -> Vec<u8> {
        self.store_instructions(&[
            (0x83, &[0xC0]),                         // enter args=12, locals=0
            (0x07, &[0, 12]),                        // ldarg.n 0 count=12
            (0x16F, &[0, 0x3C]),                     // newobj.eng 0x3c: listing bytes `003c` (type in the second byte, as calleng `033c` = method 3, type 60)
            (0x8A, &[3, 60]),                        // calleng type=60 method=3
            (0x2F, &0x0000_B0FDu32.to_le_bytes()),   // const.f32 0xb0fd
            (0x8B, &[0x60, 0x02, 0xA8, 0x04, 14, 1]), // native 0x4a80260 args=14 results=1
            (0x91, &[]),                             // ret.1
        ])
    }
}

fn read_mem(at: usize, n: usize) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    let mut buf = vec![0u8; n];
    let mut got = 0usize;
    // SAFETY: our own process (the pseudo-handle -1); a fault is an error, not a crash.
    let ok = unsafe { ReadProcessMemory(-1isize as _, at as _, buf.as_mut_ptr().cast(), n, &mut got) };
    (ok != 0 && got == n).then_some(buf)
}

/// Loaded headers of `program` (id at +0x10, version 0x6f at +0x18), in
/// the title's memory below 1 TiB.
fn find_program(program: u32) -> Vec<usize> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery};
    let mut out = Vec::new();
    let mut addr = 0x10000usize;
    // SAFETY: plain data, filled by VirtualQuery.
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let want = program.to_le_bytes();
    // SAFETY: VirtualQuery writes at most the struct.
    while addr < 1 << 40 && unsafe { VirtualQuery(addr as _, &mut m, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } != 0 {
        let (base, size) = (m.BaseAddress as usize, m.RegionSize);
        // Readable, committed, no guard / no-access: 0x02 0x04 0x20 0x40.
        if m.State == MEM_COMMIT && m.Protect & 0x66 != 0 && m.Protect & 0x101 == 0 {
            let mut off = 0;
            while off < size {
                let n = (size - off).min(1 << 24);
                if let Some(b) = read_mem(base + off, n) {
                    let mut i = 0x10;
                    while i + 0x10 < b.len() {
                        if b[i..i + 4] == want && b[i + 8..i + 10] == [0x6F, 0] {
                            out.push(base + off + i - 0x10);
                        }
                        i += 8;
                    }
                }
                off += n;
            }
        }
        addr = base + size;
    }
    out
}

fn u64_at(a: usize) -> u64 {
    read_mem(a, 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
}

fn look() {
    let block = victory_loader::tls::title_tls_block();
    let thread = if block == 0 { 0 } else { u64_at(block + 0x1478) as usize };
    let field = |o: usize| if thread == 0 { 0 } else { u64_at(thread + o) };
    let owner = field(8) as usize;
    tracing::info!(
        tls_block = format_args!("{block:#x}"),
        thread = format_args!("{thread:#x}"),
        vtable = format_args!("{:#x}", field(0)),
        owner = format_args!("{owner:#x}"),
        heap = if owner == 0 { 0 } else { u64_at(owner + 0x348) & 0xFFFF_FFFF },
        state = field(0x10) & 0xFF,
        frames = format_args!("{:#x}..{:#x} cap {:#x}", field(0x48), field(0x50), field(0x58)),
        stack_top = format_args!("{:#x}", field(0x90)),
        nest = field(0x60) & 0xFFFF_FFFF,
        "script VM: the update's current thread"
    );
}

fn look_for_wrapper(base: usize) {
    // SAFETY: the mapped image of this build (install checked the update's bytes).
    let Some(enc) = (unsafe { Encoding::read(base) }) else {
        tracing::warn!("script VM: the operand encoding is not where this build keeps it");
        return;
    };
    tracing::info!(word_mul = format_args!("{:#x}", enc.word_mul), byte_mul = format_args!("{:#x}", enc.byte_mul), "script VM: encoding read");
    let t = Instant::now();
    let heads = find_program(WRAPPER_PROGRAM);
    for h in &heads {
        let code = u64_at(h + 0xE8) as usize;
        let size = read_mem(h + 0xF8, 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4])));
        let wrapper = read_mem(code + PED_WRAPPER, PED_WRAPPER_LEN).unwrap_or_default();
        let first = wrapper.get(..2).map(|w| enc.opcode(u16::from_le_bytes([w[0], w[1]])));
        tracing::info!(
            header = format_args!("{h:#x}"),
            code = format_args!("{code:#x}"),
            code_size = format_args!("{size:#x}"),
            wrapper = %wrapper.iter().map(|b| format!("{b:02x}")).collect::<String>(),
            first_opcode = ?first.map(|o| format!("{o:#x}")),
            "script VM: program 0x48391b87 and its ped wrapper (stored bytes)"
        );
    }
    tracing::info!(found = heads.len(), ms = t.elapsed().as_millis() as u64, "script VM: program search done");
}

unsafe extern "C" fn ticked(_regs: *mut Regs) {
    let n = LOGGED.load(Ordering::Relaxed);
    if n >= 6 {
        return;
    }
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed().as_secs() < 5) {
            return;
        }
        *last = Some(Instant::now());
    }
    LOGGED.store(n + 1, Ordering::Relaxed);
    let _ = std::panic::catch_unwind(look);
    if n == 2 {
        // Once, off the title's thread: the search reads all of its memory.
        let base = BASE.load(Ordering::Relaxed);
        let _ = std::thread::Builder::new().name("victory-script-look".into()).spawn(move || look_for_wrapper(base));
    }
}

/// A switch that reads the script calls is on (`VICTORY_SCRIPT_VM_LOG`, `_CALLS`, `_MONEY`):
/// without one the hook only serves the menu's vehicle spawner ([`serve_vehicles`]).
static WATCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// All the hook does in an ordinary run: remembers where the vehicle wrapper's program is (the
/// engine calls into it once, at load) and lets the spawner look for an ask, twice a second.
///
/// # Safety
/// `regs` is the title's saved registers at `script_call`'s entry.
unsafe fn serve_vehicles(regs: *mut Regs) {
    // SAFETY: the caller's promise.
    let (fnref, thread) = unsafe { ((*regs).rdx as usize, (*regs).rcx as usize) };
    let Some(program) = fnref.checked_add(8).and_then(|at| read_mem(at, 8)) else { return };
    let program = u64::from_le_bytes(program.try_into().unwrap_or([0; 8])) as usize;
    let mut vehicles = VEHICLE_PROGRAM.load(Ordering::Relaxed);
    if program != vehicles && program.checked_add(0x10).and_then(|at| read_mem(at, 4)).is_some_and(|id| id == WRAPPER_PROGRAM.to_le_bytes()) {
        VEHICLE_PROGRAM.store(program, Ordering::Relaxed);
        vehicles = program;
    }
    if vehicles == 0 || !crate::vehspawn::due() {
        return;
    }
    let Some(nest) = thread.checked_add(0x60).and_then(|at| read_mem(at, 4)) else { return };
    let nest = u32::from_le_bytes(nest.try_into().unwrap_or([0; 4]));
    crate::vehspawn::idle(BASE.load(Ordering::Relaxed), thread, vehicles, nest, SCRIPT_CALL, SCRIPT_CALL_GUARD.with(Cell::get));
}

/// `script_call` was entered: count its wrapper and the wrapper's caller; every 5 s (ten times)
/// log the busiest pairs. The immediate return address is a shared vtable wrapper, so it cannot
/// identify which engine code asked to run each script function.
unsafe extern "C" fn script_called(regs: *mut Regs) {
    if !WATCH.load(Ordering::Relaxed) {
        // SAFETY: `callhook`'s saved registers.
        return unsafe { serve_vehicles(regs) };
    }
    // Nothing left to do once the reports are written and the probe has run (or is off):
    // return before any read, so the hook costs one load a call for the rest of the run.
    let calls_left = SCRIPT_CALLS_ENABLED.load(Ordering::Relaxed) != 0 && SCRIPT_CALLS.load(Ordering::Relaxed) < 3;
    if CALLER_REPORTS.load(Ordering::Relaxed) >= 10 && !calls_left && !crate::moneycall::enabled() && !crate::vehspawn::enabled() {
        return;
    }
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: `callhook`'s saved registers.
    let ret = unsafe { (*regs).ret } as usize;
    let rva = ret.wrapping_sub(base);
    let outer = if rva == SCRIPT_CALL_WRAPPER_RET {
        // SAFETY: for this exact wrapper, verified in the 2026-11-30 executable, its prologue
        // saves rsi/rbx and subtracts 0x38; at script_call entry the wrapper caller's return
        // address is 0x90 bytes above the saved Regs block. ReadProcessMemory turns an invalid
        // stack address into None rather than faulting this title thread.
        let at = unsafe { (regs.cast::<u8>()).add(SCRIPT_CALL_OUTER_RET_FROM_REGS) } as usize;
        read_mem(at, 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])) as usize)
    } else {
        0
    };
    let outer_rva = outer.checked_sub(base).filter(|&r| r < 0x1000_0000).unwrap_or(0);
    // `rdx` is the fnref pointer, and `rcx` is the VM thread. Keep every
    // observation behind ReadProcessMemory so a bad title pointer is harmless.
    // SAFETY: the hook's saved registers are supplied by callhook.
    let (fnref, rcx_thread) = unsafe { ((*regs).rdx as usize, (*regs).rcx as usize) };
    let program = fnref.checked_add(8).and_then(|at| read_mem(at, 8))
        .map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])) as usize);
    let observed = program.and_then(|program| {
        let id = program.checked_add(0x10).and_then(|at| read_mem(at, 4))
            .map(|b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4])))?;
        let nest = rcx_thread.checked_add(0x60).and_then(|at| read_mem(at, 4))
            .map(|b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4])))?;
        Some((id, program, nest))
    });
    if let Some((id, program, nest)) = observed {
        // The engine calls into these two programs rarely (48391b87 once at load in the
        // 2026-11-30 20:14 run), so their pointers are remembered when seen and the vehicle
        // and money paths run at any idle entry with them.
        if id == WRAPPER_PROGRAM {
            VEHICLE_PROGRAM.store(program, Ordering::Relaxed);
        }
        if crate::moneycall::enabled() {
            crate::moneycall::observe(base, rcx_thread, fnref, program, nest, SCRIPT_CALL, SCRIPT_CALL_GUARD.with(Cell::get), unsafe { (*regs).r9 as usize });
        }
        let vehicle_program = VEHICLE_PROGRAM.load(Ordering::Relaxed);
        if vehicle_program != 0 {
            crate::vehspawn::idle(base, rcx_thread, vehicle_program, nest, SCRIPT_CALL, SCRIPT_CALL_GUARD.with(Cell::get));
        }
        if id == CHEAT_PROGRAM_ID {
            CHEAT_PROGRAM.store(program, Ordering::Relaxed);
        }
        let enabled = SCRIPT_CALLS_ENABLED.load(Ordering::Relaxed) != 0;
        let guarded = SCRIPT_CALL_GUARD.with(Cell::get);
        let since = SCRIPT_CALLS_START.get().map_or(0, |t| t.elapsed().as_secs() as usize);
        let done = SCRIPT_CALLS.load(Ordering::Relaxed);
        let due = since >= SCRIPT_CALLS_DELAY_S.load(Ordering::Relaxed)
            && (done == 0 || since >= SCRIPT_CALLS_LAST_S.load(Ordering::Relaxed) + 10);
        if enabled && !guarded && nest == 0 && done < 3 && due {
            let target_program = CHEAT_PROGRAM.load(Ordering::Relaxed);
            let target_id = target_program.checked_add(0x10).and_then(|at| read_mem(at, 4))
                .map(|b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4])));
            let thread = rcx_thread;
            let before_nest = thread.checked_add(0x60).and_then(|at| read_mem(at, 4))
                .map(|b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4])));
            let before_stack = thread.checked_add(0x90).and_then(|at| read_mem(at, 8))
                .map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])));
            if target_program != 0 && target_id == Some(CHEAT_PROGRAM_ID)
                && before_nest == Some(0) && before_stack.is_some()
            {
                let call = base + SCRIPT_CALL;
                let args = [0u64, CHEAT_INPUT];
                let mut results = [0u64; 2];
                let before_stack = before_stack.unwrap_or(0);
                // The state byte (+0x10) and frame pointer (+0x48) were not compared by the
                // first run; script_call sets the state to 2 on its way out.
                let before_state = read_mem(thread + 0x10, 1).map(|b| b[0]);
                let before_frames = read_mem(thread + 0x48, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])));
                SCRIPT_CALLS.fetch_add(1, Ordering::Relaxed);
                SCRIPT_CALLS_LAST_S.store(since, Ordering::Relaxed);
                SCRIPT_CALL_GUARD.with(|guard| {
                    guard.set(true);
                    // SAFETY: the image entry and six-argument Win64 ABI are
                    // fixed for this build; the guard bypasses our re-entry.
                    let call_fn: unsafe extern "C" fn(usize, *const u8, u32, *const u64, *mut u64, u32) = unsafe { std::mem::transmute(call) };
                    let fnref = [CHEAT_FUNCTION as u32 as u64, target_program as u64];
                    // SAFETY: buffers live across the synchronous title VM call.
                    unsafe { call_fn(thread, fnref.as_ptr().cast(), 2, args.as_ptr(), results.as_mut_ptr(), 1) };
                    guard.set(false);
                });
                let after_nest = thread.checked_add(0x60).and_then(|at| read_mem(at, 4))
                    .map(|b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4])));
                let after_stack = thread.checked_add(0x90).and_then(|at| read_mem(at, 8))
                    .map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])));
                let after_state = read_mem(thread + 0x10, 1).map(|b| b[0]);
                let after_frames = read_mem(thread + 0x48, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])));
                let mut state_restored = false;
                if let (Some(was), Some(now)) = (before_state, after_state)
                    && was != now
                {
                    // SAFETY: the thread object's state byte, just read through read_mem, so
                    // mapped; put back as it was before our call so the engine sees no change.
                    unsafe { ((thread + 0x10) as *mut u8).write_volatile(was) };
                    state_restored = true;
                }
                tracing::info!(
                    since_start_s = since,
                    state_before = ?before_state,
                    state_after = ?after_state,
                    state_restored,
                    frames_before = ?before_frames.map(|f| format!("{f:#x}")),
                    frames_after = ?after_frames.map(|f| format!("{f:#x}")),
                    "script call test: thread fields around the call"
                );
                let result = results[0];
                tracing::info!(ok = result == CHEAT_EXPECTED && after_nest == before_nest && after_stack == Some(before_stack) && after_frames == before_frames, result = format_args!("{result:#010x}"), expected = format_args!("{CHEAT_EXPECTED:#010x}"), nest_before = ?before_nest, nest_after = ?after_nest, stack_top_before = ?before_stack, stack_top_after = ?after_stack, "script call test: c3607fd5 0x43b04(0x1cb7b105) = {result:#010x} (expected 0x3adb11e6)");
            }
        }
        let mut seen_special = None;
        {
            let mut special = SPECIAL_PROGRAMS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(index) = SPECIAL_PROGRAM_IDS.iter().position(|&known| known == id) {
                if !special[index] {
                    special[index] = true;
                    seen_special = Some(id);
                }
            }
        }
        if let Some(id) = seen_special {
            tracing::info!(id = format_args!("{id:#010x}"), program = format_args!("{program:#x}"), "script VM: watched program first seen");
        }
        let mut programs = PROGRAMS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = programs.iter_mut().flatten().find(|entry| entry.0 == id && entry.1 == program) {
            entry.2 += 1;
            if nest == 0 { entry.3 += 1; }
        } else if let Some(slot) = programs.iter_mut().find(|entry| entry.is_none()) {
            *slot = Some((id, program, 1, u64::from(nest == 0)));
        }
    }
    // Capture a bounded snapshot from the actual script_call entry. The
    // script-manager hook has not ticked on every observed build, so this is
    // the reliable place to observe title TLS and the VM thread while finding
    // a caller that runs outside the VM.
    if CALLER_REPORTS.load(Ordering::Relaxed) < 10 && CONTEXT_REPORTS.fetch_add(1, Ordering::Relaxed) < 12 {
        let tls = victory_loader::tls::title_tls_block();
        let thread = read_mem(tls.saturating_add(0x1478), 8)
            .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])) as usize);
        let owner = read_mem(thread.saturating_add(0x8), 8)
            .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])) as usize);
        let state = read_mem(thread.saturating_add(0x10), 1).map_or(0, |b| b[0]);
        let frames = read_mem(thread.saturating_add(0x48), 8)
            .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])));
        let bound = read_mem(thread.saturating_add(0x58), 8)
            .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])));
        let stack_top = read_mem(thread.saturating_add(0x90), 8)
            .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])));
        let nest = rcx_thread.checked_add(0x60).and_then(|at| read_mem(at, 4))
            .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4])));
        tracing::info!(
            report = CONTEXT_REPORTS.load(Ordering::Relaxed),
            caller = format_args!("{:#x}", if outer_rva == 0 { rva + PREFERRED } else { outer_rva + PREFERRED }),
            tls = format_args!("{tls:#x}"),
            tls_thread = format_args!("{thread:#x}"),
            rcx_thread = format_args!("{rcx_thread:#x}"),
            owner = format_args!("{owner:#x}"), state,
            frames = format_args!("{frames:#x}"),
            bound = format_args!("{bound:#x}"),
            stack_top = format_args!("{stack_top:#x}"),
            nest,
            "script VM: script_call context snapshot"
        );
    }
    if CALLER_REPORTS.load(Ordering::Relaxed) >= 10 { return; }
    {
        let mut c = CALLERS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = c.iter_mut().find(|e| e.0 == rva && e.1 == outer_rva) {
            e.2 += 1;
        } else if c.len() < 256 {
            c.push((rva, outer_rva, 1));
        }
    }
    let mut last = CALLER_LAST.lock().unwrap_or_else(|e| e.into_inner());
    match *last {
        None => *last = Some(Instant::now()),
        Some(t) if t.elapsed().as_secs() >= 5 => {
            *last = Some(Instant::now());
            let mut c = std::mem::take(&mut *CALLERS.lock().unwrap_or_else(|e| e.into_inner()));
            c.sort_by(|a, b| b.2.cmp(&a.2));
            let top: Vec<String> = c
                .iter()
                .take(8)
                .map(|(r, outer, n)| {
                    if *outer == 0 {
                        format!("wrapper={:#x} outer=? x{n}", PREFERRED + r)
                    } else {
                        format!("wrapper={:#x} outer={:#x} x{n}", PREFERRED + r, PREFERRED + outer)
                    }
                })
                .collect();
            let n = CALLER_REPORTS.fetch_add(1, Ordering::Relaxed) + 1;
            tracing::info!(report = n, caller_pairs = c.len(), top = %top.join(", "), "script VM: outer callers of script_call in the last 5 s");
            let mut programs = PROGRAMS.lock().unwrap_or_else(|e| e.into_inner());
            let mut ordered: Vec<_> = programs.iter_mut().filter_map(Option::take).collect();
            ordered.sort_by(|a, b| b.2.cmp(&a.2));
            if n <= 10 {
                let summary = ordered.iter().map(|(id, pointer, count, idle)|
                    format!("{id:#010x}@{pointer:#x} x{count} nest0={idle}")
                ).collect::<Vec<_>>().join(", ");
                tracing::info!(report = n, programs = ordered.len(), top = %summary, "script VM: programs called by the engine");
            }
        }
        _ => {}
    }
}

/// Runs `f` under script heap 2, as the engine does with its own enter/leave pair
/// (0x140644B10(saved, index) / 0x140644920(saved); facts from scripthook-vi's notes for this
/// build). Pooled script objects (the creation tasks, the cash transaction) have regions only in
/// heaps 1 and 2; allocating under another heap faults. Heap 2 is the one creation completed
/// under for them. The thread's current heap index is title TLS +0x1458 (4 = none); it is logged
/// before and after. The field read before this (owner +0x348) is a script instance id.
pub(crate) fn under_heap_2(base: usize, what: &str, f: impl FnOnce()) {
    const ENTER: usize = 0x0064_4B10;
    const LEAVE: usize = 0x0064_4920;
    let tls = victory_loader::tls::title_tls_block();
    let heap_now = |t: usize| if t == 0 { None } else { read_mem(t + 0x1458, 4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4]))) };
    let before = heap_now(tls);
    // A generous zeroed save area: the engine's scope record is small; 0x80 bytes covers it.
    let mut saved = [0u64; 16];
    // SAFETY: fixed entry points of this build, called on the title thread that is about to run
    // script code; `saved` outlives the enter/leave pair.
    let enter: unsafe extern "C" fn(*mut u64, u32) = unsafe { std::mem::transmute(base + ENTER) };
    let leave: unsafe extern "C" fn(*mut u64) = unsafe { std::mem::transmute(base + LEAVE) };
    unsafe { enter(saved.as_mut_ptr(), 2) };
    let inside = heap_now(tls);
    f();
    unsafe { leave(saved.as_mut_ptr()) };
    let after = heap_now(tls);
    tracing::info!(what, heap_before = ?before, heap_inside = ?inside, heap_after = ?after, "script heap: ran under heap 2");
}

pub(crate) fn with_script_call_guard(f: impl FnOnce()) {
    SCRIPT_CALL_GUARD.with(|guard| {
        guard.set(true);
        f();
        guard.set(false);
    });
}

/// Installs the script hook: for the menu's vehicle spawner (`VICTORY_SCRIPT_VEHICLE=0` turns it
/// off), and for the script switches when one is on.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    let logging = std::env::var("VICTORY_SCRIPT_VM_LOG").as_deref() == Ok("1");
    let calls = std::env::var("VICTORY_SCRIPT_CALLS").as_deref() == Ok("1");
    let vehicle = std::env::var("VICTORY_SCRIPT_VEHICLE").as_deref() != Ok("0");
    let money = std::env::var("VICTORY_SCRIPT_MONEY").as_deref() == Ok("1");
    if !logging && !calls && !vehicle && !money {
        return;
    }
    WATCH.store(logging || calls || money, Ordering::Relaxed);
    BASE.store(base, Ordering::Relaxed);
    SCRIPT_CALLS_ENABLED.store(usize::from(calls), Ordering::Relaxed);
    if calls {
        let delay = std::env::var("VICTORY_SCRIPT_CALLS_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
        SCRIPT_CALLS_DELAY_S.store(delay, Ordering::Relaxed);
        let _ = SCRIPT_CALLS_START.set(Instant::now());
        tracing::info!(delay_s = delay, "script call test: armed, waits this long after start");
    }
    if logging {
        // SAFETY: the caller's promise; `hook_entry` checks the prologue.
        match unsafe { callhook::hook_entry(base + UPDATE, &UPDATE_PROLOGUE, ticked) } {
            Ok(()) => tracing::info!(at = format_args!("{:#x}", PREFERRED + UPDATE), "script VM: looking (VICTORY_SCRIPT_VM_LOG=1)"),
            Err(e) => tracing::warn!(error = %e, "script VM: the update differs (another build?)"),
        }
    }
    if vehicle { crate::vehspawn::initialize(base); }
    if money { crate::moneycall::initialize(base); }
    // Shared, as the menu's other hook is: a mod may be on it first.
    // SAFETY: as above.
    match unsafe { callhook::hook_entry_shared(base + SCRIPT_CALL, &SCRIPT_CALL_PROLOGUE, script_called) } {
        Ok(next) => tracing::info!(at = format_args!("{:#x}", PREFERRED + SCRIPT_CALL), shared = next.is_some(), "script VM: hooked script_call"),
        Err(e) => tracing::warn!(error = %e, "script VM: script_call differs (another build?); the menu's vehicles are off"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_what_it_reads_back() {
        let enc = Encoding { word_mul: 0x3315, byte_mul: 0x6D, byte_xor: [0x5A, 0x11, 0x0F, 0xC3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x99] };
        for op in [0u16, 0x8b, 0x18e, 0xffff] {
            assert_eq!(enc.opcode(enc.store_opcode(op)), op);
        }
        let plain = [0x60, 0x02, 0xA8, 0x04, 0x7F];
        assert_eq!(enc.operand(&enc.store_operand(&plain)), plain);
    }

    #[test]
    fn vehspawn_wrapper_round_trips() {
        let enc = Encoding { word_mul: 0x3315, byte_mul: 0x6D, byte_xor: [0x5A, 0x11, 0x0F, 0xC3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x99] };
        let instructions: &[(u16, &[u8])] = &[
            (0x83, &[0xC0]), (0x07, &[0, 12]), (0x16F, &[0, 0x3C]),
            (0x8A, &[3, 60]), (0x2F, &[0xFD, 0xB0, 0, 0]),
            (0x8B, &[0x60, 0x02, 0xA8, 0x04, 14, 1]), (0x91, &[]),
        ];
        let code = enc.vehicle_wrapper();
        let mut offset = 0;
        for &(opcode, operand) in instructions {
            let stored = u16::from_le_bytes([code[offset], code[offset + 1]]);
            assert_eq!(enc.opcode(stored), opcode);
            let stored_operand = &code[offset + 2..offset + 2 + operand.len()];
            assert_eq!(enc.operand(stored_operand), operand);
            offset += 2 + operand.len();
        }
        assert_eq!(offset, code.len());
    }

    #[test]
    fn vehspawn_listing_instruction_encoding_decodes_to_the_listed_text() {
        let enc = Encoding { word_mul: 0x3315, byte_mul: 0x6D, byte_xor: [0x5A, 0x11, 0x0F, 0xC3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x99] };
        // The listing's `enter args=4 locals=0` instruction has decoded operand 0x40.
        let code = enc.store_instructions(&[(0x83, &[0x40])]);
        let stored_opcode = u16::from_le_bytes([code[0], code[1]]);
        assert_eq!(enc.opcode(stored_opcode), 0x83);
        assert_eq!(enc.operand(&code[2..]), [0x40]);
        assert_eq!(code, enc.store_instructions(&[(0x83, &[0x40])]));
    }
}
