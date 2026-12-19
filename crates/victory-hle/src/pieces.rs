//! Hooks that listen to the title's streamed memory, for the exact copies of
//! its geometry on the card (`victory_gpu::pieces`, `VICTORY_PIECES=1`), and
//! for what of it the title's code alone reads (`victory_gpu::gameonly`,
//! `VICTORY_GAME_ONLY=1`).
//!
//! Four functions of the title are detoured. Each runs as it is; what it was
//! given, or left in the object it filled, is passed on:
//! - the making of a buffer object: its memory, its bytes and its bind;
//! - the end of a resource's placement, which walks the resource's physical
//!   chunks: their bytes are final;
//! - the release of one chunk, and of a resource's chunks: told before the
//!   function runs, so before the range can be handed out again.
//!
//! What these functions are, the layouts they read and where they are in this
//! build were found by the VODKA project and the larp project it grew from
//! (GPL-3.0-or-later). The code here is written anew.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use victory_gpu::gameonly;
use victory_gpu::pieces::{self, Windows};

/// The retail 1.0.2.1 executable's BLAKE3.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// A title function to detour.
struct Function {
    /// Its offset in the image.
    rva: usize,
    /// Its first whole instructions, five bytes or more. None is a relative
    /// branch or a branch's target.
    entry: &'static [u8],
    /// Offsets in `entry` of the 32-bit displacements of RIP-relative
    /// operands.
    rip_relative: &'static [usize],
}

struct Table {
    /// `create(buffer, init) -> bool` (a byte).
    create: Function,
    /// `chunk_release(address, bytes, is_physical)`.
    release: Function,
    /// `map_release(manager, map)`.
    release_map: Function,
    /// `placed(map)`: every store's place function ends with it.
    place: Function,
    /// The pager's globals: the base of the window the title's code uses, the
    /// windows' bytes, the base of the window the GPU uses.
    windows: [usize; 3],
}

const TABLE_1021: Table = Table {
    create: Function {
        rva: 0x006_DC20,
        // Three pushes.
        entry: &[0x41, 0x57, 0x41, 0x56, 0x56],
        rip_relative: &[],
    },
    release: Function {
        rva: 0x4F8_EB60,
        // The frame's allocation.
        entry: &[0x48, 0x81, 0xEC, 0x98, 0x00, 0x00, 0x00],
        rip_relative: &[],
    },
    release_map: Function {
        rva: 0x4F8_EA40,
        // Five pushes.
        entry: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53],
        rip_relative: &[],
    },
    place: Function {
        rva: 0x50F_75C0,
        // The load of the first window's base.
        entry: &[0x48, 0x8B, 0x05, 0xF9, 0x64, 0xD2, 0x04],
        rip_relative: &[3],
    },
    windows: [0x9E1_DAC0, 0x9E1_DAC8, 0x9E1_DAD0],
};

/// The image's base.
static BASE: OnceLock<usize> = OnceLock::new();

const CREATE: usize = 0;
const RELEASE: usize = 1;
const RELEASE_MAP: usize = 2;
const PLACE: usize = 3;

/// What to call for each function as it was.
static ORIGINALS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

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

/// The pager's windows as they are now; `None` before the title has made them.
fn windows() -> Option<Windows> {
    let base = BASE.get()?;
    let [cpu, size, gpu] = TABLE_1021.windows.map(|rva| {
        // SAFETY: a global of the title's mapped image, eight bytes.
        unsafe { ((base + rva) as *const u64).read_volatile() }
    });
    (cpu != 0 && size != 0 && gpu != 0).then_some(Windows { cpu, size, gpu })
}

/// A buffer object of the title's, as far as this reads it.
#[derive(Debug, PartialEq, Eq)]
struct Buffer {
    memory: u64,
    bytes: u64,
    bind: u16,
}

/// Reads a buffer object: elements at +8, an element's bytes in the low 12
/// bits of +0xC, the bind at +0xE, the memory at +0x18.
///
/// # Safety
/// `buffer` is readable for 32 bytes.
unsafe fn buffer_at(buffer: *const u8) -> Buffer {
    // SAFETY: the caller's promise.
    unsafe {
        let count = buffer.add(8).cast::<u32>().read_unaligned();
        let stride = buffer.add(0xC).cast::<u16>().read_unaligned() & 0xFFF;
        Buffer {
            memory: buffer.add(0x18).cast::<u64>().read_unaligned(),
            bytes: u64::from(count.wrapping_mul(u32::from(stride))),
            bind: buffer.add(0xE).cast::<u16>().read_unaligned(),
        }
    }
}

/// The chunks of a resource map (address, bytes, whether a physical one): the
/// counts of its virtual and physical chunks are its first two bytes, chunks
/// of 24 bytes `{source, address, bytes}` begin at +16, the physical ones
/// last.
///
/// # Safety
/// `map` is a resource map, alive while the answer is used.
unsafe fn chunks(map: *const u8) -> impl Iterator<Item = (u64, u64, bool)> {
    // SAFETY: the caller's promise: the header and the chunks it counts.
    let (first, count) = unsafe { (usize::from(map.read()), usize::from(map.add(1).read())) };
    (0..first + count).map(move |i| unsafe {
        let chunk = map.add(16 + 24 * i).cast::<u64>();
        (chunk.add(1).read_unaligned(), chunk.add(2).read_unaligned(), i >= first)
    })
}

/// The physical ones of [`chunks`].
///
/// # Safety
/// As there.
unsafe fn physical_chunks(map: *const u8) -> impl Iterator<Item = (u64, u64)> {
    // SAFETY: the caller's.
    unsafe { chunks(map) }.filter(|chunk| chunk.2).map(|(at, bytes, _)| (at, bytes))
}

/// In place of the making of a buffer object: the function, then what it made.
/// Also heard for the final ranges of the write-combined heap (`crate::wc_final`).
extern "system" fn created(buffer: *const u8, init: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(*const u8, usize) -> u64 = unsafe { original(CREATE) };
    // Read before the call (`rage_buffer_init_data`: +0 a source, +0x10
    // memory to make the buffer at): whether the creation allocates the
    // buffer's memory, and copies bytes in.
    let (allocates, data) = if init == 0 {
        (true, false)
    } else {
        // SAFETY: the initial data the title passed, alive for this call.
        unsafe { (((init + 0x10) as *const u64).read_unaligned() == 0, (init as *const u64).read_unaligned() != 0) }
    };
    let result = original(buffer, init);
    if result & 0xFF != 0 {
        if (pieces::on() || gameonly::heard())
            && let Some(windows) = windows()
        {
            // SAFETY: the object the title passed, alive for this call.
            let made = unsafe { buffer_at(buffer) };
            if pieces::on() {
                pieces::made(windows, made.memory, made.bytes, made.bind);
            }
            if gameonly::heard() {
                gameonly::made(windows, made.memory, made.bytes);
            }
        }
        if allocates {
            // SAFETY: as above.
            unsafe { crate::wc_final::created(buffer, data) };
        }
    }
    result
}

/// Whether the creation of buffer objects is detoured (for either user).
static CREATE_IN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether `install` detoured the creation of buffer objects.
pub(crate) fn create_hooked() -> bool {
    CREATE_IN.load(Ordering::Acquire)
}

/// In place of the end of a placement: the function, then the chunks.
extern "system" fn placing(map: *const u8) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(*const u8) -> u64 = unsafe { original(PLACE) };
    let result = original(map);
    if (pieces::on() || gameonly::heard())
        && !map.is_null()
        && let Some(windows) = windows()
    {
        if pieces::on() {
            // SAFETY: the map the title passed, alive for this call.
            pieces::placed(windows, unsafe { physical_chunks(map) });
        }
        if gameonly::heard() {
            // SAFETY: as above.
            gameonly::placed(windows, unsafe { chunks(map) });
        }
    }
    result
}

/// In place of one chunk's release: told, then the function.
extern "system" fn releasing(address: u64, bytes: u64, is_physical: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64, u64, u64) -> u64 = unsafe { original(RELEASE) };
    // (A byte, in the low byte of its register.)
    let physical = is_physical & 0xFF != 0;
    if (physical && pieces::on() || gameonly::heard())
        && let Some(windows) = windows()
    {
        if physical && pieces::on() {
            pieces::released(windows, address, bytes);
        }
        if gameonly::heard() {
            gameonly::released(windows, address, bytes);
        }
    }
    original(address, bytes, is_physical)
}

/// In place of the release of a resource's chunks: all its physical chunks are
/// told, then the function. (It gives the larger ones back through the one
/// above, which then says so again; the small ones and a map with a page count
/// it does not.)
extern "system" fn releasing_map(manager: usize, map: *const u8) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, *const u8) -> u64 = unsafe { original(RELEASE_MAP) };
    if (pieces::on() || gameonly::heard())
        && !map.is_null()
        && let Some(windows) = windows()
    {
        // SAFETY: the map the title passed, alive for this call.
        for (address, bytes, physical) in unsafe { chunks(map) } {
            if address != 0 && physical && pieces::on() {
                pieces::released(windows, address, bytes);
            }
            if address != 0 && gameonly::heard() {
                gameonly::released(windows, address, bytes);
            }
        }
    }
    original(manager, map)
}

/// With `VICTORY_PIECES=1` or `VICTORY_GAME_ONLY=1`, in the retail 1.0.2.1
/// image at `base` (BLAKE3 `hash_hex`): places the hooks, and tells
/// `victory_gpu::pieces` and `victory_gpu::gameonly` when all are in. A function whose first bytes differ is not hooked, nor those after it,
/// and nothing is copied: draws read as without the switch.
///
/// # Safety
/// The image at `base` is mapped and bound, and no title thread runs yet.
pub unsafe fn install(base: usize, hash_hex: &str) {
    // The creation is detoured for the write-combined heap's final ranges
    // too (`crate::wc_final`), with or without the geometry.
    let geometry = pieces::wanted() || gameonly::wanted();
    if !geometry && !victory_gpu::finals::wanted() {
        return;
    }
    if !hash_hex.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("streamed geometry: no table for this build ({hash_hex}); not placed");
        return;
    }
    let _ = BASE.set(base);
    let t = &TABLE_1021;
    // The releases ahead of the placement: one heard without them would leave
    // ranges final after their release.
    let detours: [(&str, &Function, usize, usize); 4] = [
        ("a chunk's release", &t.release, releasing as *const () as usize, RELEASE),
        ("a resource's release", &t.release_map, releasing_map as *const () as usize, RELEASE_MAP),
        ("a buffer made", &t.create, created as *const () as usize, CREATE),
        ("a resource placed", &t.place, placing as *const () as usize, PLACE),
    ];
    for (name, f, hook, row) in detours {
        if !geometry && row != CREATE {
            continue;
        }
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        if let Err(e) = unsafe { victory_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &ORIGINALS[row]) } {
            tracing::warn!("streamed geometry: {name} at title+{:#x} not hooked: {e}; no piece is made", f.rva);
            return;
        }
        if row == CREATE {
            CREATE_IN.store(true, Ordering::Release);
        }
    }
    if geometry {
        if pieces::wanted() {
            pieces::hooked();
        }
        gameonly::hooked();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_displaces_five_bytes_or_more() {
        let t = &TABLE_1021;
        for f in [&t.create, &t.release, &t.release_map, &t.place] {
            assert!((5..=19).contains(&f.entry.len()), "{:#x}", f.rva);
            assert!(f.rip_relative.iter().all(|&at| at + 4 <= f.entry.len()), "{:#x}", f.rva);
        }
    }

    /// The placement's first instruction loads the first window's base.
    #[test]
    fn the_placement_reads_the_first_window() {
        let f = &TABLE_1021.place;
        let at = f.rip_relative[0];
        let field = i32::from_le_bytes(f.entry[at..at + 4].try_into().unwrap());
        assert_eq!((f.rva + at + 4).wrapping_add_signed(field as isize), TABLE_1021.windows[0]);
    }

    #[test]
    fn a_buffer_object_is_read_as_the_title_lays_it_out() {
        let mut object = [0u8; 0x40];
        object[8..12].copy_from_slice(&1000u32.to_le_bytes());
        // (What lies above the stride's 12 bits is not the stride.)
        object[0xC..0xE].copy_from_slice(&0x5020u16.to_le_bytes());
        object[0xE..0x10].copy_from_slice(&0x89u16.to_le_bytes());
        object[0x18..0x20].copy_from_slice(&0x7_9107_0000u64.to_le_bytes());
        // SAFETY: the array is longer than what is read.
        let read = unsafe { buffer_at(object.as_ptr()) };
        assert_eq!(read, Buffer { memory: 0x7_9107_0000, bytes: 32_000, bind: 0x89 });
    }

    #[test]
    fn only_a_maps_physical_chunks_are_told() {
        let mut map = vec![0u8; 16 + 24 * 3];
        (map[0], map[1]) = (1, 2);
        for i in 0..3u64 {
            let at = 16 + 24 * i as usize;
            map[at + 8..at + 16].copy_from_slice(&(0x1000 * (i + 1)).to_le_bytes());
            map[at + 16..at + 24].copy_from_slice(&(0x100 + i).to_le_bytes());
        }
        // SAFETY: the map counts three chunks and holds three.
        let physical: Vec<_> = unsafe { physical_chunks(map.as_ptr()) }.collect();
        assert_eq!(physical, [(0x2000, 0x101), (0x3000, 0x102)]);
        // SAFETY: as above.
        let all: Vec<_> = unsafe { chunks(map.as_ptr()) }.collect();
        assert_eq!(all, [(0x1000, 0x100, false), (0x2000, 0x101, true), (0x3000, 0x102, true)]);
    }
}
