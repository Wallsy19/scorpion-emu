//! The title's range allocator changes a slot under its own lock.
//!
//! The allocator hands out ranges as 16-bit nodes of 20 bytes in two free
//! lists. Its slot ensure (title+0xBC_0380) reads a slot's sizes before any
//! lock is taken and then calls the free and the allocation, which lock only
//! around themselves. Two workers can both pass the size test; the second
//! then writes over a node the first has linked. A free list then goes round
//! in a circle (the title hangs), or holds a link of -1, which the test for
//! a free node lets through and the merge (title+0x262_6911) turns into a
//! write far past the nodes.
//!
//! Two changes: the whole of slot ensure runs under the allocator's lock
//! (a recursive one, so the calls inside it take it again), and the free
//! node test refuses every index from the list heads up (`je` becomes
//! `jbe`), -1 among them. `VICTORY_SLOT_LOCK=0` leaves the title as it is.
//! From the larp project (its #709) and VODKA (GPL-3.0-or-later), written
//! anew for this tree.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use victory_loader::callhook;

/// The retail build these offsets are for (BLAKE3 of the executable).
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// `slot_ensure(this, size, slot)`: push rsi, rdi, rbp, rbx; sub rsp, 28h;
/// mov ebp, [r8+4]; mov rdi, r8.
const SLOT_ENSURE: usize = 0xBC_0380;
const SLOT_ENSURE_ENTRY: [u8; 15] = [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x41, 0x8B, 0x68, 0x04, 0x4C, 0x89, 0xC7];

/// The title's recursive lock: taken, and given back.
const LOCK: usize = 0x4B40;
const LOCK_ENTRY: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57];
const UNLOCK: usize = 0x4D9_DAB0;
const UNLOCK_ENTRY: [u8; 6] = [0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10];
/// The allocator's own lock object.
const LOCK_OBJECT: usize = 0x76B_8E70;

/// `cmp word [head_a], cx; je +0Ah`: whether a node is a list's head.
const HEAD_TEST: usize = 0xAD_52DB;
const HEAD_TEST_BYTES: [u8; 9] = [0x66, 0x39, 0x0D, 0x4E, 0x9D, 0x5B, 0x08, 0x74, 0x0A];
/// The same with `jbe`: the two heads are the last two nodes, so an index
/// from the first head up names no free node.
const HEAD_TEST_NEW: [u8; 9] = [0x66, 0x39, 0x0D, 0x4E, 0x9D, 0x5B, 0x08, 0x76, 0x0A];

/// The allocator's node count (u32), and its two list heads (u16).
const CAPACITY: usize = 0x908_F01C;
const HEAD_A: usize = 0x908_F030;
const HEAD_B: usize = 0x908_F032;

type Ensure = unsafe extern "system" fn(usize, u32, usize) -> usize;
type LockCall = unsafe extern "system" fn(usize);

/// The title's slot ensure as it was.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static HOOK: OnceLock<Hook> = OnceLock::new();

struct Hook {
    base: usize,
    object: usize,
    lock: LockCall,
    unlock: LockCall,
}

impl Hook {
    /// `original` with the allocator's lock held from before it reads the
    /// slot until it returns.
    ///
    /// # Safety
    /// The arguments are those of a call of the title's to `original`, and
    /// the lock calls take `self.object`.
    unsafe fn ensure(&self, original: Ensure, this: usize, size: u32, slot: usize) -> usize {
        // SAFETY: by contract.
        unsafe {
            (self.lock)(self.object);
            let out = original(this, size, slot);
            (self.unlock)(self.object);
            out
        }
    }
}

/// Whether the two heads are the allocator's last two nodes, which the new
/// head test rests on.
fn heads_last(capacity: u32, head_a: u16, head_b: u16) -> bool {
    u32::from(head_a) + 2 == capacity && u32::from(head_b) + 1 == capacity
}

unsafe extern "system" fn slot_ensure(this: usize, size: u32, slot: usize) -> usize {
    let hook = HOOK.get().expect("set before the detour is placed");
    // SAFETY: the loader stores the original before a call can come here;
    // the arguments are the title's.
    let out = unsafe {
        let original = std::mem::transmute::<usize, Ensure>(ORIGINAL.load(Ordering::Acquire));
        hook.ensure(original, this, size, slot)
    };
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        // SAFETY: the allocator's globals in the mapped image, aligned; it
        // is set up before the first slot is asked for.
        let (capacity, a, b) = unsafe {
            (
                ((hook.base + CAPACITY) as *const u32).read_volatile(),
                ((hook.base + HEAD_A) as *const u16).read_volatile(),
                ((hook.base + HEAD_B) as *const u16).read_volatile(),
            )
        };
        if heads_last(capacity, a, b) {
            tracing::info!("range allocator: slots change under its lock ({capacity} nodes)");
        } else {
            tracing::warn!(capacity, a, b, "range allocator: the list heads are not its last two nodes");
        }
    }
    out
}

/// In the retail image at `base` (BLAKE3 `hash_hex`): places both changes,
/// or neither where the code differs.
///
/// # Safety
/// The image at `base` is mapped and bound, and no title thread runs yet.
pub unsafe fn install(base: usize, hash_hex: &str) {
    if std::env::var("VICTORY_SLOT_LOCK").is_ok_and(|v| v.trim() == "0") {
        tracing::info!("range allocator: left as the title has it (VICTORY_SLOT_LOCK=0)");
        return;
    }
    if !hash_hex.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("range allocator: no offsets for this build; left as it is");
        return;
    }
    let sites: [(usize, &[u8]); 4] =
        [(SLOT_ENSURE, &SLOT_ENSURE_ENTRY), (LOCK, &LOCK_ENTRY), (UNLOCK, &UNLOCK_ENTRY), (HEAD_TEST, &HEAD_TEST_BYTES)];
    for (rva, expected) in sites {
        // SAFETY: the offsets are for this exact image (its hash), mapped at
        // `base`; a read of its code.
        let there = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) };
        if there != expected {
            tracing::warn!("range allocator: left as it is, the code at title+{rva:#x} is {there:02x?}");
            return;
        }
    }
    // SAFETY: the entries compared above, functions of this signature.
    let (lock, unlock) = unsafe {
        (std::mem::transmute::<usize, LockCall>(base + LOCK), std::mem::transmute::<usize, LockCall>(base + UNLOCK))
    };
    if HOOK.set(Hook { base, object: base + LOCK_OBJECT, lock, unlock }).is_err() {
        return;
    }
    // SAFETY: whole instructions with no relative operand that nothing
    // branches into, and no title thread runs yet.
    if let Err(e) =
        unsafe { victory_loader::detour(base + SLOT_ENSURE, &SLOT_ENSURE_ENTRY, &[], slot_ensure as *const () as usize, &ORIGINAL) }
    {
        tracing::warn!("range allocator: left as it is: {e}");
        return;
    }
    // SAFETY: as above; one condition of a short jump changes.
    if let Err(e) = unsafe { callhook::patch_bytes(base + HEAD_TEST, &HEAD_TEST_BYTES, &HEAD_TEST_NEW) } {
        tracing::warn!("range allocator: the free node test at title+{HEAD_TEST:#x} not patched: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static CALLS: Mutex<Vec<(&str, usize, u32, usize)>> = Mutex::new(Vec::new());

    extern "system" fn lock(object: usize) {
        CALLS.lock().unwrap().push(("lock", object, 0, 0));
    }
    extern "system" fn unlock(object: usize) {
        CALLS.lock().unwrap().push(("unlock", object, 0, 0));
    }
    extern "system" fn original(this: usize, size: u32, slot: usize) -> usize {
        CALLS.lock().unwrap().push(("ensure", this, size, slot));
        usize::MAX - 1
    }

    /// The lock spans the whole call, whose arguments and result pass through.
    #[test]
    fn the_lock_spans_the_title_s_call() {
        let hook = Hook { base: 0, object: 0x42, lock, unlock };
        // SAFETY: the functions above take any arguments.
        let out = unsafe { hook.ensure(original, 11, u32::MAX, 22) };
        assert_eq!(out, usize::MAX - 1);
        let calls = std::mem::take(&mut *CALLS.lock().unwrap());
        assert_eq!(calls, [("lock", 0x42, 0, 0), ("ensure", 11, u32::MAX, 22), ("unlock", 0x42, 0, 0)]);
    }

    /// Only the condition changes, and the heads must be the last nodes.
    #[test]
    fn the_head_test_changes_one_byte() {
        let changed: Vec<usize> = (0..9).filter(|&i| HEAD_TEST_BYTES[i] != HEAD_TEST_NEW[i]).collect();
        assert_eq!(changed, [7]);
        assert!(heads_last(5603, 5601, 5602));
        assert!(!heads_last(5603, 5600, 5602));
    }
}