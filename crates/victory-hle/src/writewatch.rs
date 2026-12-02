//! A hardware write watch on one address of the running title, for finding
//! the code that writes a value (first use: the HUD's cash binding, to walk
//! back to where the real cash is kept).
//!
//! `VICTORY_HOME\write-watch.txt` (polled with `native-ask.txt`, twice a
//! second, removed once read): `<hex address>` starts watching 8 bytes there
//! (the address must be 8-aligned), `stop` ends it. A helper thread sets
//! debug register 0 on every thread of the process (threads made later are
//! not covered). Each write raises a single-step trap after the writing
//! instruction; the handler copies the registers and 24 stack slots into a
//! fixed table (no locks, no allocation) and the poll logs them, at most
//! `KEPT` hits a watch. Addresses inside the title image are logged at its
//! preferred base (0x140000000), as the disassembly and the NativeDB use.
//!
//! Diagnostics only: nothing is armed unless the file asks for it.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

const KEPT: usize = 64;
/// rip, rsp, rax, rbx, rcx, rdx, rsi, rdi, rbp, r8..r15, then the stack.
const REGS: usize = 17;
const STACK: usize = 24;
const CELLS: usize = REGS + STACK;

static TABLE: [[AtomicU64; CELLS]; KEPT] = [const { [const { AtomicU64::new(0) }; CELLS] }; KEPT];
static READY: [AtomicBool; KEPT] = [const { AtomicBool::new(false) }; KEPT];
static NEXT: AtomicUsize = AtomicUsize::new(0);
static LOGGED: AtomicUsize = AtomicUsize::new(0);
static HITS: AtomicU64 = AtomicU64::new(0);
static WATCHED: AtomicU64 = AtomicU64::new(0);
static HANDLER: AtomicBool = AtomicBool::new(false);

/// Called twice a second from the natives hook: takes the file, logs new hits.
pub(crate) fn poll(base: usize, size: usize) {
    drain(base, size);
    let Some(path) = std::env::var_os("VICTORY_HOME").map(|h| std::path::PathBuf::from(h).join("write-watch.txt")) else { return };
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    let _ = std::fs::remove_file(&path);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("");
    if line == "stop" {
        tracing::info!(hits = HITS.load(Ordering::Relaxed), "write watch: stopped");
        arm(0);
        return;
    }
    match u64::from_str_radix(line.trim_start_matches("0x"), 16) {
        Ok(addr) if addr != 0 && addr % 8 == 0 => {
            NEXT.store(0, Ordering::SeqCst);
            LOGGED.store(0, Ordering::SeqCst);
            HITS.store(0, Ordering::SeqCst);
            for r in &READY {
                r.store(false, Ordering::SeqCst);
            }
            tracing::info!(addr = format_args!("{addr:#x}"), "write watch: armed on 8 bytes");
            arm(addr);
        }
        _ => tracing::warn!(line, "write-watch.txt: give an 8-aligned hex address, or stop"),
    }
}

fn at_preferred(v: u64, base: usize, size: usize) -> u64 {
    let (b, s) = (base as u64, size as u64);
    if b != 0 && v >= b && v < b + s { v - b + 0x1_4000_0000 } else { v }
}

fn drain(base: usize, size: usize) {
    let upto = NEXT.load(Ordering::Acquire).min(KEPT);
    let mut i = LOGGED.load(Ordering::Relaxed);
    while i < upto && READY[i].load(Ordering::Acquire) {
        let c: Vec<u64> = TABLE[i].iter().map(|a| a.load(Ordering::Relaxed)).collect();
        let p = |v: u64| at_preferred(v, base, size);
        let in_image: Vec<String> = c[REGS..]
            .iter()
            .enumerate()
            .filter(|&(_, &v)| base != 0 && (v as usize) >= base && (v as usize) < base + size)
            .map(|(k, &v)| format!("+{:#x}={:#x}", k * 8, p(v)))
            .collect();
        tracing::info!(
            hit = i,
            rip = format_args!("{:#x}", p(c[0])),
            rsp = format_args!("{:#x}", c[1]),
            regs = format_args!(
                "rax={:#x} rbx={:#x} rcx={:#x} rdx={:#x} rsi={:#x} rdi={:#x} rbp={:#x} r8={:#x} r9={:#x} r10={:#x} r11={:#x} r12={:#x} r13={:#x} r14={:#x} r15={:#x}",
                p(c[2]), p(c[3]), p(c[4]), p(c[5]), p(c[6]), p(c[7]), p(c[8]), p(c[9]), p(c[10]), p(c[11]), p(c[12]), p(c[13]), p(c[14]), p(c[15]), p(c[16])
            ),
            stack_in_image = %in_image.join(" "),
            stack = ?c[REGS..].iter().map(|&v| format!("{:#x}", p(v))).collect::<Vec<_>>(),
            "write watch: a write"
        );
        i += 1;
    }
    LOGGED.store(i, Ordering::Relaxed);
}

#[cfg(windows)]
fn arm(addr: u64) {
    use windows_sys::Win32::System::Diagnostics::Debug::AddVectoredExceptionHandler;
    if addr != 0 && !HANDLER.swap(true, Ordering::SeqCst) {
        // SAFETY: a process-wide handler that only reads the exception record and context it is given.
        unsafe { AddVectoredExceptionHandler(1, Some(on_trap)) };
    }
    WATCHED.store(addr, Ordering::SeqCst);
    // Another thread sets the registers, so every title thread (this one too) can be suspended.
    let _ = std::thread::Builder::new().name("victory write watch".into()).spawn(move || {
        let n = set_all(addr);
        tracing::info!(threads = n, addr = format_args!("{addr:#x}"), "write watch: debug registers set");
    });
}

#[cfg(not(windows))]
fn arm(_: u64) {}

#[cfg(windows)]
#[repr(C, align(16))]
struct Aligned(windows_sys::Win32::System::Diagnostics::Debug::CONTEXT);

#[cfg(windows)]
fn set_all(addr: u64) -> usize {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT_DEBUG_REGISTERS_AMD64, GetThreadContext, SetThreadContext};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT,
        THREAD_QUERY_INFORMATION, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
    };
    // L0 on, RW0 = 01 (writes), LEN0 = 10 (8 bytes).
    let dr7: u64 = if addr == 0 { 0 } else { 1 | (0b01 << 16) | (0b10 << 18) };
    let mut done = 0;
    // SAFETY: our own process's threads; each is suspended around the context change and resumed,
    // handles are closed; the context is 16-aligned as the API requires.
    unsafe {
        let (own, me) = (GetCurrentProcessId(), GetCurrentThreadId());
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return 0;
        }
        let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(snapshot, &mut entry) != 0;
        while more {
            if entry.th32OwnerProcessID == own && entry.th32ThreadID != me {
                let access = THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME | THREAD_QUERY_INFORMATION;
                let thread = OpenThread(access, 0, entry.th32ThreadID);
                if !thread.is_null() {
                    if SuspendThread(thread) != u32::MAX {
                        let mut ctx: Aligned = std::mem::zeroed();
                        ctx.0.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
                        if GetThreadContext(thread, &mut ctx.0) != 0 {
                            ctx.0.Dr0 = addr;
                            ctx.0.Dr7 = (ctx.0.Dr7 & !0x000f_0003) | dr7;
                            ctx.0.Dr6 = 0;
                            done += usize::from(SetThreadContext(thread, &ctx.0) != 0);
                        }
                        ResumeThread(thread);
                    }
                    CloseHandle(thread);
                }
            }
            more = Thread32Next(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    done
}

#[cfg(windows)]
unsafe extern "system" fn on_trap(info: *mut windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    use windows_sys::Win32::Foundation::EXCEPTION_SINGLE_STEP;
    use windows_sys::Win32::System::Diagnostics::Debug::{EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH};
    // SAFETY: the pointers the system hands a vectored handler are valid for its duration.
    let (record, ctx) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
    if record.ExceptionCode != EXCEPTION_SINGLE_STEP || ctx.Dr6 & 1 == 0 || WATCHED.load(Ordering::Relaxed) == 0 {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    ctx.Dr6 = 0;
    HITS.fetch_add(1, Ordering::Relaxed);
    let i = NEXT.fetch_add(1, Ordering::AcqRel);
    if i < KEPT {
        let regs = [
            ctx.Rip, ctx.Rsp, ctx.Rax, ctx.Rbx, ctx.Rcx, ctx.Rdx, ctx.Rsi, ctx.Rdi, ctx.Rbp, ctx.R8, ctx.R9, ctx.R10, ctx.R11,
            ctx.R12, ctx.R13, ctx.R14, ctx.R15,
        ];
        for (slot, v) in TABLE[i].iter().zip(regs) {
            slot.store(v, Ordering::Relaxed);
        }
        let sp = ctx.Rsp as *const u64;
        for k in 0..STACK {
            // SAFETY: the trapping thread's own stack, just above its stack pointer (committed: it was just in use).
            let v = unsafe { sp.add(k).read_volatile() };
            TABLE[i][REGS + k].store(v, Ordering::Relaxed);
        }
        READY[i].store(true, Ordering::Release);
    }
    EXCEPTION_CONTINUE_EXECUTION
}
