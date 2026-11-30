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
//! shortcut: one build's addresses; another build's bytes differ and the
//! hook refuses.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use victory_loader::callhook::{self, Regs};

const PREFERRED: usize = 0x1_4000_0000;
const UPDATE: usize = 0x029D_FAF0;
const UPDATE_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xEC, 0x50];
/// The program whose ped wrapper ours copies, and where that wrapper is.
const WRAPPER_PROGRAM: u32 = 0x4839_1B87;
const PED_WRAPPER: usize = 0x18247;
const PED_WRAPPER_LEN: usize = 35;

static BASE: AtomicUsize = AtomicUsize::new(0);
static LOGGED: AtomicUsize = AtomicUsize::new(0);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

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

/// Installs the look-only hook when `VICTORY_SCRIPT_VM_LOG=1`.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    if std::env::var("VICTORY_SCRIPT_VM_LOG").as_deref() != Ok("1") {
        return;
    }
    BASE.store(base, Ordering::Relaxed);
    // SAFETY: the caller's promise; `hook_entry` checks the prologue.
    match unsafe { callhook::hook_entry(base + UPDATE, &UPDATE_PROLOGUE, ticked) } {
        Ok(()) => tracing::info!(at = format_args!("{:#x}", PREFERRED + UPDATE), "script VM: looking (VICTORY_SCRIPT_VM_LOG=1)"),
        Err(e) => tracing::warn!(error = %e, "script VM: the update differs (another build?)"),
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
}
