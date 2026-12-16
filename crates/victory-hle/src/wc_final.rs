//! Hooks that listen to the title's write windows on its write-combined heap,
//! for the final ranges of `victory_gpu::finals` (`VICTORY_WC_FINAL=1`).
//!
//! Three functions of the title are detoured, and the creation of a buffer
//! object is heard through `crate::pieces`, which detours it for both. Each
//! runs as it is:
//! - `tex_lock(lock) -> byte`: a lock that may write ends what is final over
//!   its range before the title has the pointer, and is noted open;
//! - `tex_unlock(lock)`: the end of a write window; the last of the write
//!   locks open over a buffer of the heap makes its locked part final;
//! - `gbuf_release_parts(parts)`: a buffer's memory goes back to the heap:
//!   its final ranges end;
//! - `gbuf_create_resource(buffer, init)`: a creation that allocated the
//!   buffer's memory makes it final when it copied initial data in, and ends
//!   what was final there otherwise.
//!
//! What these functions are, the layouts they read, that the heap's buffers
//! are written only inside these windows, and where they are in this build
//! were found by the VODKA project and the larp project it grew from
//! (GPL-3.0-or-later). The code here is written anew.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use victory_gpu::finals;

/// The retail 1.0.2.1 executable's BLAKE3.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// A title function to detour.
struct Function {
    /// Its offset in the image.
    rva: usize,
    /// Its first whole instructions, five bytes or more. None is a relative
    /// branch or a branch's target.
    entry: &'static [u8],
}

/// `tex_lock(lock) -> byte`: three pushes.
const LOCK: Function = Function { rva: 0x512_1690, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55] };
/// `tex_unlock(lock)`: the lock kept in r8, the load of its unmap resource.
const UNLOCK: Function = Function { rva: 0x4E8_ABE0, entry: &[0x49, 0x89, 0xC8, 0x48, 0x8B, 0x49, 0x10] };
/// `gbuf_release_parts(parts)`: a push and the frame's allocation.
const RELEASE: Function = Function { rva: 0x4FA_FE10, entry: &[0x56, 0x48, 0x83, 0xEC, 0x20] };

const ROW_LOCK: usize = 0;
const ROW_UNLOCK: usize = 1;
const ROW_RELEASE: usize = 2;

/// What to call for each function as it was.
static ORIGINALS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// The function of `row` as it was.
///
/// # Safety
/// `F` is its type.
unsafe fn original<F: Copy>(row: usize) -> F {
    let at = ORIGINALS[row].load(Ordering::Acquire);
    // SAFETY: stored before its detour could run; a function pointer is an
    // address.
    unsafe { std::mem::transmute_copy(&at) }
}

/// A buffer object's fields (`rage_gpu_buffer`): count at +8 (dword),
/// stride in the low 12 bits of +0xC, bind at +0xE, mem_flags at +0x10,
/// memory at +0x18.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Resource {
    mem_flags: u16,
    bind: u16,
    memory: usize,
    len: usize,
}

impl Resource {
    /// `mem_flags & 0x1F80` is 0x980 for a texture.
    fn texture(&self) -> bool {
        self.mem_flags & 0x1F80 == 0x980
    }

    /// Memory the creation allocated (bit 2) from the write-combined heap
    /// (cpu_kind, bits 0-1, 0 or 1).
    fn owned_in_heap(&self) -> bool {
        self.mem_flags & 4 != 0 && self.mem_flags & 3 <= 1
    }

    /// Shaders write it (unordered access), or copies land in it: the card's
    /// bytes are its own there, and nothing of it is made final.
    fn gpu_written(&self) -> bool {
        self.bind & 0x80 != 0 || self.bind & 0x104 == 0x104 || self.bind & 0x108 == 0x108
    }

    /// Whether a range of it may be final: a buffer of the heap, not a
    /// texture, that only the CPU writes.
    fn may_be_final(&self) -> bool {
        self.memory != 0 && self.len != 0 && self.owned_in_heap() && !self.texture() && !self.gpu_written()
    }
}

/// # Safety
/// `at` is a buffer object, readable for 0x20 bytes.
unsafe fn resource_at(at: *const u8) -> Resource {
    // SAFETY: the caller's promise.
    unsafe {
        let count = at.add(8).cast::<u32>().read_unaligned() as usize;
        let stride = (at.add(0xC).cast::<u16>().read_unaligned() & 0xFFF) as usize;
        Resource {
            mem_flags: at.add(0x10).cast::<u16>().read_unaligned(),
            bind: at.add(0xE).cast::<u16>().read_unaligned(),
            memory: at.add(0x18).cast::<u64>().read_unaligned() as usize,
            len: count.saturating_mul(stride),
        }
    }
}

/// A lock (`rage_tex_lock`): the pointer at +0, the size at +0x18 (dword),
/// the resource at +0x30, the mode at +0x3C (1 read, 2 write, 3 read-write,
/// 4 discard, 5 no-overwrite).
#[derive(Clone, Copy, Debug)]
struct Lock {
    ptr: usize,
    size: usize,
    mode: u8,
    resource: Option<Resource>,
}

/// # Safety
/// `lock` is a lock the title passed, alive for the call, and its resource,
/// if not null, a live buffer object.
unsafe fn lock_at(lock: *const u8) -> Lock {
    // SAFETY: the caller's promise.
    unsafe {
        let resource = lock.add(0x30).cast::<u64>().read_unaligned() as *const u8;
        Lock {
            ptr: lock.cast::<u64>().read_unaligned() as usize,
            size: lock.add(0x18).cast::<u32>().read_unaligned() as usize,
            mode: lock.add(0x3C).read(),
            resource: (!resource.is_null()).then(|| resource_at(resource)),
        }
    }
}

/// Write locks seen open, by their pointer: their end and how many are open.
static OPEN: Mutex<BTreeMap<usize, (usize, u32)>> = Mutex::new(BTreeMap::new());

fn open() -> std::sync::MutexGuard<'static, BTreeMap<usize, (usize, u32)>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// A lock that succeeded: one that may write ends what is final over its
/// range and is noted open.
fn locked(lock: Lock) {
    if lock.ptr == 0 || lock.size == 0 || lock.mode == 1 {
        return;
    }
    let Some(end) = lock.ptr.checked_add(lock.size) else { return };
    finals::end(lock.ptr, end);
    finals::event(finals::LOCK);
    let mut open = open();
    let entry = open.entry(lock.ptr).or_insert((end, 0));
    entry.0 = entry.0.max(end);
    entry.1 += 1;
}

/// What an unlock does, from the lock as it is and whether it was seen open
/// (`Some(true)`: the last of those open over its pointer): the range made
/// final, if any.
fn final_at_unlock(lock: &Lock, seen: Option<bool>) -> Option<(usize, usize, usize)> {
    let resource = lock.resource?;
    if seen != Some(true) || lock.mode != 2 || !resource.may_be_final() {
        return None;
    }
    let start = lock.ptr.max(resource.memory);
    let end = lock.ptr.saturating_add(lock.size).min(resource.memory.saturating_add(resource.len));
    (start < end).then_some((start, end, resource.memory))
}

/// The end of a write window, before the title's unlock runs.
fn unlocking(lock: Lock) {
    if lock.ptr == 0 || lock.size == 0 || lock.mode == 1 {
        return;
    }
    let seen = {
        let mut open = open();
        match open.get_mut(&lock.ptr) {
            None => None,
            Some(entry) => {
                entry.1 = entry.1.saturating_sub(1);
                let last = entry.1 == 0;
                if last {
                    open.remove(&lock.ptr);
                }
                Some(last)
            }
        }
    };
    match final_at_unlock(&lock, seen) {
        Some((start, end, origin)) => {
            finals::make(start, end, origin);
            finals::event(finals::UNLOCK_FINAL);
        }
        None => finals::event(finals::UNLOCK_PLAIN),
    }
}

/// `gbuf_create_resource` made `buffer` and allocated its memory (told by
/// `crate::pieces`); `data`: it copied initial data in.
///
/// # Safety
/// `buffer` is the buffer object the title passed, alive for the call.
pub(crate) unsafe fn created(buffer: *const u8, data: bool) {
    if !finals::on() {
        return;
    }
    // SAFETY: the caller's promise.
    let r = unsafe { resource_at(buffer) };
    if r.memory == 0 || r.len == 0 || !r.owned_in_heap() {
        return;
    }
    let end = r.memory.saturating_add(r.len);
    if data && r.may_be_final() {
        finals::make(r.memory, end, r.memory);
    } else {
        finals::end(r.memory, end);
    }
}

/// In place of `tex_lock(lock) -> byte`: the function, then a lock that
/// succeeded.
extern "system" fn lock_detour(lock: *const u8) -> u64 {
    // SAFETY: the function as it was, one argument; `rax` passed back.
    let original: extern "system" fn(*const u8) -> u64 = unsafe { original(ROW_LOCK) };
    let result = original(lock);
    if result & 0xFF != 0 && finals::on() && !lock.is_null() {
        // SAFETY: the lock the title passed and its resource, alive for this call.
        locked(unsafe { lock_at(lock) });
    }
    result
}

/// In place of `tex_unlock(lock)`: told, then the function.
extern "system" fn unlock_detour(lock: *const u8) -> u64 {
    // SAFETY: as above.
    let original: extern "system" fn(*const u8) -> u64 = unsafe { original(ROW_UNLOCK) };
    if finals::on() && !lock.is_null() {
        // SAFETY: as above (called even when the lock failed: the caller
        // zeroed it).
        unlocking(unsafe { lock_at(lock) });
    }
    original(lock)
}

/// In place of `gbuf_release_parts(parts)`: told, then the function gives
/// the memory back.
extern "system" fn release_detour(parts: *const u8) -> u64 {
    // SAFETY: as above.
    let original: extern "system" fn(*const u8) -> u64 = unsafe { original(ROW_RELEASE) };
    if finals::on() && !parts.is_null() {
        // SAFETY: the parts record the title passed: the memory at +0x18
        // (the buffer's own, else 0), cpu_kind at +0x10.
        let (memory, cpu_kind) = unsafe { (parts.add(0x18).cast::<u64>().read_unaligned() as usize, parts.add(0x10).read()) };
        if memory != 0 && cpu_kind <= 1 {
            finals::end_origin(memory);
            finals::event(finals::RELEASE);
        }
    }
    original(parts)
}

/// The image's base, once placed.
static BASE: OnceLock<usize> = OnceLock::new();

/// With `VICTORY_WC_FINAL=1`, in the retail 1.0.2.1 image at `base` (BLAKE3
/// `hash_hex`), after `crate::pieces::install` (which detours the creation
/// for both): places the hooks and tells `victory_gpu::finals` when all are
/// in. A function whose first bytes differ is not hooked, nor those after
/// it, and nothing is made final.
///
/// # Safety
/// The image at `base` is mapped and bound, and no title thread runs yet.
pub unsafe fn install(base: usize, hash_hex: &str) {
    if !finals::wanted() {
        return;
    }
    if !hash_hex.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("write-combined heap: no table for this build ({hash_hex}); nothing is made final");
        return;
    }
    if !crate::pieces::create_hooked() {
        tracing::warn!("write-combined heap: the creation of buffers is not heard; nothing is made final");
        return;
    }
    let _ = BASE.set(base);
    // The release and the lock ahead of the unlock: an unlock heard without
    // them could leave a range final after its memory went.
    let detours: [(&str, &Function, usize, usize); 3] = [
        ("a buffer's release", &RELEASE, release_detour as *const () as usize, ROW_RELEASE),
        ("a lock", &LOCK, lock_detour as *const () as usize, ROW_LOCK),
        ("an unlock", &UNLOCK, unlock_detour as *const () as usize, ROW_UNLOCK),
    ];
    for (name, f, hook, row) in detours {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        if let Err(e) = unsafe { victory_loader::detour(base + f.rva, f.entry, &[], hook, &ORIGINALS[row]) } {
            tracing::warn!("write-combined heap: {name} at title+{:#x} not hooked: {e}; nothing is made final", f.rva);
            return;
        }
    }
    finals::hooked();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entries_displace_five_bytes_or_more() {
        for f in [&LOCK, &UNLOCK, &RELEASE] {
            assert!((5..=19).contains(&f.entry.len()), "{:#x}", f.rva);
        }
    }

    fn buffer(mem_flags: u16, bind: u16) -> Resource {
        Resource { mem_flags, bind, memory: 0x1000, len: 0x400 }
    }

    #[test]
    fn only_cpu_written_heap_buffers_may_be_final() {
        assert!(buffer(0b100, 0x2).may_be_final());
        assert!(buffer(0b101, 0x2).may_be_final());
        // Not allocated by the creation, or another heap.
        assert!(!buffer(0b000, 0x2).may_be_final());
        assert!(!buffer(0b110, 0x2).may_be_final());
        // Shaders or copies write it.
        assert!(!buffer(0b100, 0x82).may_be_final());
        assert!(!buffer(0b100, 0x104).may_be_final());
        // A texture.
        assert!(!buffer(0x980 | 0b100, 0x2).may_be_final());
    }

    #[test]
    fn only_the_last_write_unlock_makes_its_part_final() {
        let lock = |mode| Lock { ptr: 0x0F00, size: 0x300, mode, resource: Some(buffer(0b100, 0x2)) };
        // Cut to the buffer: [0x1000, 0x1200).
        assert_eq!(final_at_unlock(&lock(2), Some(true)), Some((0x1000, 0x1200, 0x1000)));
        assert_eq!(final_at_unlock(&lock(2), Some(false)), None);
        assert_eq!(final_at_unlock(&lock(2), None), None);
        assert_eq!(final_at_unlock(&lock(5), Some(true)), None);
        assert_eq!(final_at_unlock(&Lock { resource: None, ..lock(2) }, Some(true)), None);
    }

    #[test]
    fn a_lock_and_a_buffer_are_read_as_the_title_lays_them_out() {
        let mut object = [0u8; 0x20];
        object[8..12].copy_from_slice(&64u32.to_le_bytes());
        object[0xC..0xE].copy_from_slice(&0x5010u16.to_le_bytes());
        object[0xE..0x10].copy_from_slice(&0x2u16.to_le_bytes());
        object[0x10..0x12].copy_from_slice(&0x5u16.to_le_bytes());
        object[0x18..0x20].copy_from_slice(&0x7_0000_1000u64.to_le_bytes());
        let mut lock = [0u8; 0x40];
        lock[0..8].copy_from_slice(&0x7_0000_1010u64.to_le_bytes());
        lock[0x18..0x1C].copy_from_slice(&0x20u32.to_le_bytes());
        lock[0x30..0x38].copy_from_slice(&(object.as_ptr() as u64).to_le_bytes());
        lock[0x3C] = 2;
        // SAFETY: both arrays are as long as what is read.
        let l = unsafe { lock_at(lock.as_ptr()) };
        assert_eq!((l.ptr, l.size, l.mode), (0x7_0000_1010, 0x20, 2));
        assert_eq!(l.resource, Some(Resource { mem_flags: 5, bind: 2, memory: 0x7_0000_1000, len: 64 * 16 }));
    }
}
