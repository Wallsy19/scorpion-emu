//! The title's audio mix gives its stream lock back when it has no output.
//!
//! The mix every audio engine update ends with (title+0x526_7720) takes the
//! stream manager's lock (a recursive lock of the title's at the manager's
//! start) and, when the manager has no output stream (`manager+0x52C` is
//! 0), returns at once without giving it back. The manager has no stream
//! when the title's setup of the default playback device failed (the
//! endpoint enumeration, then the spatial audio client and its render
//! stream, all the host's own COM): the engine then runs in its mode
//! without an output (title+0x5A6_5430). Its first update leaves the lock
//! held by a job worker, the audio thread waits for it for ever, nothing
//! empties the effect command buffers the game thread fills each tick, and
//! the title breaks writing one (title+0x4DC_BC9D) once it is full, about
//! 15 s in. On the console the setup does not fail, so the path is not
//! taken.
//!
//! The early return is pointed at the function's own unlocking exit, whose
//! frame and epilogue are the same but for the unlock: the title then runs
//! without sound, and the log says when it enters that mode and when it
//! has an output again. From the larp project's audio mix unlock
//! (GPL-3.0-or-later), written anew for this tree.

use std::sync::atomic::{AtomicBool, Ordering};

use victory_loader::callhook::{self, Regs};

/// The retail build these offsets are for (BLAKE3 of the executable).
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// The early return's `je rel32` (after the lock and
/// `cmp dword [rdi+52Ch], 0`), going to the plain epilogue at
/// title+0x526_7CFB that skips the unlock.
const EARLY_RETURN: usize = 0x526_7747;
const EARLY_RETURN_BYTES: [u8; 6] = [0x0F, 0x84, 0xAE, 0x05, 0x00, 0x00];

/// The function's unlocking exit: `mov rcx, rdi; add rsp, 468h; pop rbx,
/// rbp, rdi, rsi, r12, r13, r14, r15; vzeroupper; jmp` to the unlock
/// (`rdi` holds the manager from before the lock on).
const UNLOCKING_EXIT: usize = 0x526_7C7F;
const UNLOCKING_EXIT_BYTES: [u8; 30] = [
    0x48, 0x89, 0xF9, 0x48, 0x81, 0xC4, 0x68, 0x04, 0x00, 0x00, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41,
    0x5F, 0xC5, 0xF8, 0x77, 0xE9, 0x13, 0x5E, 0xB3, 0xFF,
];

/// `set_no_output(engine, on)`: `on` (dl) 1 when the title gives up on an
/// output, 0 when it has one again. Its prologue: push rsi, rdi, rbx;
/// sub rsp, 20h.
const NO_OUTPUT: usize = 0x5A6_5430;
const NO_OUTPUT_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];

/// The `je rel32` from the early return to the unlocking exit; `None` if
/// the distance does not fit.
fn patched(at: usize, to: usize) -> Option<[u8; 6]> {
    let rel = i32::try_from(to as i64 - (at as i64 + 6)).ok()?;
    let mut code = [0x0F, 0x84, 0, 0, 0, 0];
    code[2..].copy_from_slice(&rel.to_le_bytes());
    Some(code)
}

/// Whether the title is in its mode without an audio output, as the last
/// call of [`no_output`] saw it.
static NO_OUTPUT_ON: AtomicBool = AtomicBool::new(false);

/// At the entry of `set_no_output(engine, on)`: says when the mode changes.
unsafe extern "C" fn no_output(regs: *mut Regs) {
    // SAFETY: the thunk passes its saved registers.
    let on = unsafe { (*regs).rdx } & 0xFF != 0;
    let was = NO_OUTPUT_ON.swap(on, Ordering::Relaxed);
    if on && !was {
        tracing::warn!(
            "audio: the title found no audio output it could use and runs without sound (it may stay silent until the playback \
             device changes or the game restarts)"
        );
    } else if !on && was {
        tracing::info!("audio: the title has an output again");
    }
}

/// In the retail image at `base` (BLAKE3 `hash_hex`): the audio mix's early
/// return gives the stream lock back, and the mode without an output is
/// said. Nothing is changed in another build, or where the bytes differ.
///
/// # Safety
/// The image at `base` is mapped and bound, and no title thread runs yet.
pub unsafe fn install(base: usize, hash_hex: &str) {
    if !hash_hex.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("audio mix lock: no offsets for this build; without a playback device the title's audio stalls and it breaks");
        return;
    }
    // SAFETY: the offsets are for this exact image (its hash), mapped at
    // `base`, and no title code runs yet; the prologue is whole
    // instructions with no relative operand.
    if let Err(e) = unsafe { callhook::hook_entry(base + NO_OUTPUT, &NO_OUTPUT_PROLOGUE, no_output) } {
        tracing::warn!("audio mix lock: the mode without an output is not watched: {e}");
    }
    // SAFETY: as above; a read of its code.
    let tail = unsafe { std::slice::from_raw_parts((base + UNLOCKING_EXIT) as *const u8, UNLOCKING_EXIT_BYTES.len()) };
    if tail != UNLOCKING_EXIT_BYTES {
        tracing::warn!("audio mix lock not patched: the unlocking exit at title+{UNLOCKING_EXIT:#x} is {tail:02x?}");
        return;
    }
    let Some(new) = patched(EARLY_RETURN, UNLOCKING_EXIT) else {
        return;
    };
    // SAFETY: as above; a `je rel32` becomes one of the same length to
    // another exit of the same function.
    match unsafe { callhook::patch_bytes(base + EARLY_RETURN, &EARLY_RETURN_BYTES, &new) } {
        Ok(()) => tracing::debug!("audio mix lock: the mix gives the stream lock back when it has no output stream"),
        Err(e) => tracing::warn!("audio mix lock at title+{EARLY_RETURN:#x} not patched: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The early return is retargeted from the plain epilogue (past the
    /// unlocking exit) to the unlocking exit, and stays a `je rel32`.
    #[test]
    fn the_early_return_goes_to_the_unlocking_exit() {
        let next = EARLY_RETURN as i64 + 6;
        let old = i64::from(i32::from_le_bytes(EARLY_RETURN_BYTES[2..].try_into().unwrap()));
        assert_eq!(next + old, 0x526_7CFB);
        assert!(next + old > UNLOCKING_EXIT as i64);
        assert_eq!(patched(EARLY_RETURN, UNLOCKING_EXIT), Some([0x0F, 0x84, 0x32, 0x05, 0x00, 0x00]));
    }
}
