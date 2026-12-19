//! The title's statements that a range of its graphics heap is written,
//! heard for `victory_gpu::heapfeed` (`VICTORY_HEAP_EVENTS=1`): each
//! detour turns its function's arguments into byte ranges of title memory
//! and tells the feed. What the feed does with a range is its own.
//!
//! The table holds per-build offsets only, for the retail 1.0.2.1
//! executable (BLAKE3 `b99f876b…`): where each function is, its first
//! instructions (compared before a detour is written, so another build is
//! refused and not broken), and where the title's structures hold what the
//! detours read. Offsets, the walk of the transient pages, the materials'
//! setters and the view finish's instance lists are from the larp project's
//! heap events and hook table (GPL-3.0-or-later), written anew for this
//! tree.
//!
//! The view finish's detour also keeps the frame going where the title's
//! own search would not: its probe of the frame's instance map has no end,
//! so one listed object the map does not hold keeps the job (and with it
//! the frame) turning for ever. Such entries are left out of the list the
//! job reads, and each case is said ([`without_unheld`]).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering, fence};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};

use victory_gpu::heapfeed::{self, Event};

/// The retail 1.0.2.1 executable's BLAKE3.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// A title function to detour.
#[derive(Debug, Clone, Copy)]
struct Function {
    /// Its offset in the image.
    rva: usize,
    /// Its first whole instructions, five bytes or more: what the detour's
    /// jump displaces. None is a relative branch or a branch's target.
    entry: &'static [u8],
    /// Offsets in `entry` of the 32-bit displacements of RIP-relative
    /// operands.
    rip_relative: &'static [usize],
}

/// The functions that state a range of the heap (regions R2 to R4)
/// written, and the structures they read. Each function is reached only by
/// direct calls, a function pointer or a jump to its entry, and none has an
/// inlined copy, so a detour at the entry sees every call.
struct HeapEvents {
    /// `xmem_cache_writeback_range(address, len)`: the only cache write-back
    /// form for R4; the range is final at the call. The frame heaps'
    /// write-back job calls it with [base, base + bottom cursor) of heaps
    /// 1 to 3 and the whole gpupool region.
    writeback: Function,
    /// `frameheap_flip()`: moves each frame heap to its next buffer. Runs on
    /// the update thread with the render thread idle; at its entry the
    /// ending frame's bases and cursors still stand.
    flip: Function,
    /// The graphics queue's enqueue (`batch, ...`): at its entry the pages
    /// on the freed chains of the batch's entries are final. Also the
    /// nested enqueue of a kick and of an end of phase.
    enqueue_lists: Function,
    /// The compute queues' enqueue (`queue, batch, ...`): the same chains.
    enqueue_batch: Function,
    /// A batch never executed (`queue, batch`): its freed pages go back to
    /// the free list.
    discard_batch: Function,
    /// A graphics context's mid-frame enqueue that keeps its page
    /// (`cmdbuf, &token, ctx`): closes the list, trims the cursor, then
    /// calls `enqueue_lists` on the same thread.
    kick: Function,
    /// An async compute context's enqueue that keeps its page; the batch
    /// may be enqueued later on another thread.
    kick_async: Function,
    /// `end_phase_submit(ctx)`: when the context's flag byte is set, closes
    /// its lists keeping the page and calls `enqueue_lists`.
    end_phase_submit: Function,
    /// The writers of material constants (`material, ...`), whose bytes are
    /// final at their return: the instances' creation, one parameter's
    /// block, a parameter copied from another material, a texture index,
    /// the texture-index table rebuilt.
    material_create: Function,
    material_set_param: Function,
    material_copy_param: Function,
    material_set_texture: Function,
    material_rebuild_textures: Function,
    /// The bind of a material's instances (`material, ctx, descriptor`):
    /// stamps each named handle with the frame; a handle not stamped since
    /// it was written is bound for the first time. Once per draw.
    material_bind: Function,
    /// Writes one 48-byte record of the record pool (`set`) when the set's
    /// word at `rebuild_at` is negative; returns the record's index.
    record_rebuild: Function,
    /// Writes the 92-byte draw record of an item (`item, model, ...`).
    drawpacket_build: Function,
    /// A view's finish job (`vis`): fills the per-LOD instance lists of its
    /// CPU-path entities' items (frame heap 5).
    view_finish: Function,
    view_items: ViewItems,
    frame_heaps: FrameHeapGlobals,
    transient: TransientPages,
    materials: MaterialInstances,
    record_pool: RecordPool,
    /// Offset in a drawpacket item of its draw record's address; the
    /// record's size.
    draw_record_at: usize,
    draw_record: usize,
}

/// The instance lists a view's finish job fills, as the title holds them.
struct ViewItems {
    /// Offset in `vis` of the view's id (i32).
    view_at: usize,
    /// Per view, `list_stride` apart (offset in the image): a u32 count at
    /// `count_at`, the entries' address at `entries_at`.
    lists: usize,
    list_stride: usize,
    count_at: usize,
    entries_at: usize,
    /// An entry's size and where it holds its entity; an entity is passed
    /// over when the byte at `skip_at` has `skip_bit`.
    entry: usize,
    entry_entity_at: usize,
    skip_at: usize,
    skip_bit: u8,
    /// An entity's drawpacket items: a u32 count, their addresses, at most
    /// `items_most`.
    item_count_at: usize,
    items_at: usize,
    items_most: usize,
    /// The u32 of an item that names its view (from `view_shift` up) and
    /// its sub-item (`sub_mask` at `sub_shift`).
    item_key_at: usize,
    view_shift: u32,
    sub_shift: u32,
    sub_mask: u32,
    /// An item's per-LOD lists, each of as many `list_entry`-byte entries as
    /// the u32 at `record_count_at` of its draw record says.
    lod_lists_at: usize,
    lods: usize,
    list_entry: usize,
    record_count_at: usize,
    /// The frame's instance map (offset in the image): u32 groups (a power
    /// of two), u32 entries, the groups' address at +8; a group is
    /// `map_group` bytes, 16 control bytes then 16 slots of 8 bytes whose
    /// u32 key comes first.
    map: usize,
    map_group: usize,
    /// Where an entry holds its object; the object's pool index byte; the
    /// pools' descriptors (offset in the image), each with its base at 0,
    /// its u32 stride and the address of its u32 generations.
    entry_object_at: usize,
    pool_at: usize,
    pools: usize,
    pool_stride_at: usize,
    pool_generations_at: usize,
}

/// The frame heaps as the title's globals hold them (offsets in the image).
struct FrameHeapGlobals {
    /// Per heap (0 to 5) the current buffer's base, eight bytes.
    base: usize,
    /// Per heap eight bytes: the low dword the bottom cursor.
    state: usize,
    /// Per heap `buffer_slots` buffers of eight bytes, `buffer_stride` apart.
    buffers: usize,
    buffer_stride: usize,
    buffer_slots: usize,
    /// Per heap its size and its count of buffers (u32 each).
    sizes: usize,
    counts: usize,
    /// The heaps the CPU writes bottom up and the job writes back, and the
    /// one only the card writes.
    written_back: [usize; 3],
    cards: [usize; 1],
    /// The heaps whose state's high dword is a top cursor the CPU allocates
    /// down from: `[base + high, base + size)` is the ending frame's (run
    /// 74: heap 1's top 0.3 to 1.7 MB and heap 5's top 4 to 8 KB changed
    /// with no statement; heaps 2 and 3 have it at their size).
    top_down: [usize; 4],
    /// The gpupool region's address and size (u64 each).
    gpupool: usize,
    gpupool_size: usize,
}

/// The transient pool (R2) and what the enqueues read of its pages.
struct TransientPages {
    /// Offsets in the image: the pool's base and size (u64), its page count
    /// and page size (u32).
    pool_base: usize,
    pool_size: usize,
    page_count: usize,
    page_size: usize,
    /// In a batch: its first entry. In an entry: the next and the head of
    /// its freed chain. In a page record: the next and the page's memory.
    batch_entries_at: usize,
    entry_next_at: usize,
    entry_freed_at: usize,
    page_next_at: usize,
    page_memory_at: usize,
    /// In an entry: the chain of pages first taken while it was its
    /// context's newest; in a page record the next on that chain.
    entry_taken_at: usize,
    page_next_taken_at: usize,
    /// In a context's page state: the page record, the cursor (a pointer),
    /// the bytes left (u32).
    page_at: usize,
    cursor_at: usize,
    left_at: usize,
    /// The granule of the trim before a keep-enqueue.
    trim: usize,
    /// In a graphics context: its page state, and the flag byte
    /// `end_phase_submit` acts on.
    context_cmdbuf_at: usize,
    submit_flag_at: usize,
    submit_flag: u8,
}

/// A material's constant instances. P = *material, S = *P; the handles H
/// at `handles_at` in the material (`{ptr, stamp}`): block i at H[i], the
/// texture-index table at H[n] when it has slots.
struct MaterialInstances {
    handles_at: usize,
    handle: usize,
    stamp_at: usize,
    /// In S: n (a byte), the blocks' sizes (u16 each), the parameter table.
    block_count_at: usize,
    block_sizes_at: usize,
    params_at: usize,
    param_stride: usize,
    param_block_at: usize,
    param_kind_at: usize,
    param_constant: u8,
    /// In P: the table's slots (a byte), 4 bytes each.
    table_slots_at: usize,
    table_slot: usize,
    /// In the bind descriptor: the table's root constant (`no_root_constant`:
    /// none) and view flag; the count of texture indices, the indices, the
    /// count of blocks and the block indices.
    bind_root_at: usize,
    bind_view_at: usize,
    bind_textures_at: usize,
    no_root_constant: u8,
}

/// The record pool (R3).
struct RecordPool {
    rebuild_at: usize,
    index_mask: u64,
    /// Offset in the image of the pool's descriptor; in it the records' base
    /// and their stride (u32); a record's size.
    pool: usize,
    records_at: usize,
    stride_at: usize,
    record: usize,
}

/// The retail 1.0.2.1 build's table.
static TABLE_1021: HeapEvents = HeapEvents {
    // lea rax, [rdx+rcx-1]
    writeback: Function { rva: 0x4E4_B670, entry: &[0x48, 0x8D, 0x44, 0x0A, 0xFF], rip_relative: &[] },
    // movzx eax, byte [rip+...]
    flip: Function { rva: 0x267_84B0, entry: &[0x0F, 0xB6, 0x05, 0x4D, 0x5E, 0x13, 0x05], rip_relative: &[3] },
    // push r15, r14, r13
    enqueue_lists: Function { rva: 0x2A_42D0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    enqueue_batch: Function { rva: 0x60_7530, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    discard_batch: Function { rva: 0x1F_6130, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    // push r15, r14, rsi
    kick: Function { rva: 0x5_7300, entry: &[0x41, 0x57, 0x41, 0x56, 0x56], rip_relative: &[] },
    kick_async: Function { rva: 0x9_4460, entry: &[0x41, 0x57, 0x41, 0x56, 0x56], rip_relative: &[] },
    // push rsi, rbx; sub rsp, 28h
    end_phase_submit: Function { rva: 0x6_0780, entry: &[0x56, 0x53, 0x48, 0x83, 0xEC, 0x28], rip_relative: &[] },
    material_create: Function { rva: 0x4F9_66A0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    material_set_param: Function { rva: 0x4F9_6890, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    // push r15, r14, r12
    material_copy_param: Function { rva: 0x128_08C0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], rip_relative: &[] },
    material_set_texture: Function { rva: 0x4F6_69B0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], rip_relative: &[] },
    // push rbp, r15, r14
    material_rebuild_textures: Function { rva: 0x249_A790, entry: &[0x55, 0x41, 0x57, 0x41, 0x56], rip_relative: &[] },
    material_bind: Function { rva: 0x4DA_8BD0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    // push r14, rsi, rdi, rbx
    record_rebuild: Function { rva: 0x4F3_F640, entry: &[0x41, 0x56, 0x56, 0x57, 0x53], rip_relative: &[] },
    drawpacket_build: Function { rva: 0x35A_3B80, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    view_finish: Function { rva: 0x3_1890, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    view_items: ViewItems {
        view_at: 0x184,
        lists: 0x856_3F08,
        list_stride: 16,
        count_at: 4,
        entries_at: 8,
        entry: 24,
        entry_entity_at: 8,
        skip_at: 0x33C,
        skip_bit: 4,
        item_count_at: 0x2B0,
        items_at: 0x160,
        items_most: 23,
        item_key_at: 0xA0,
        view_shift: 25,
        sub_shift: 23,
        sub_mask: 3,
        lod_lists_at: 0x28,
        lods: 4,
        list_entry: 4,
        record_count_at: 32,
        map: 0x876_FC48,
        map_group: 0x90,
        entry_object_at: 0,
        pool_at: 0x30,
        pools: 0xABB_E7C0,
        pool_stride_at: 8,
        pool_generations_at: 0x28,
    },
    frame_heaps: FrameHeapGlobals {
        base: 0x77A_E310,
        state: 0x77A_E340,
        buffers: 0x77A_E1D0,
        buffer_stride: 0x18,
        buffer_slots: 3,
        sizes: 0x77A_E260,
        counts: 0x77A_E280,
        written_back: [1, 2, 3],
        cards: [4],
        top_down: [1, 2, 3, 5],
        gpupool: 0x77A_E390,
        gpupool_size: 0x77A_E398,
    },
    transient: TransientPages {
        pool_base: 0x75D_F1B8,
        pool_size: 0x75D_F1D0,
        page_count: 0x75D_F1C8,
        page_size: 0x75D_F1CC,
        batch_entries_at: 0x58,
        entry_next_at: 0x70,
        entry_freed_at: 0x68,
        page_next_at: 0x38,
        page_memory_at: 0x10,
        entry_taken_at: 0x60,
        page_next_taken_at: 0x30,
        page_at: 0x88,
        cursor_at: 0x90,
        left_at: 0x98,
        trim: 0x80,
        context_cmdbuf_at: 0x1_2780,
        submit_flag_at: 0xC,
        submit_flag: 1,
    },
    materials: MaterialInstances {
        handles_at: 0x30,
        handle: 16,
        stamp_at: 8,
        block_count_at: 0,
        block_sizes_at: 24,
        params_at: 80,
        param_stride: 16,
        param_block_at: 8,
        param_kind_at: 12,
        param_constant: 3,
        table_slots_at: 3325,
        table_slot: 4,
        bind_root_at: 0,
        bind_view_at: 1,
        bind_textures_at: 2,
        no_root_constant: 0xFF,
    },
    record_pool: RecordPool { rebuild_at: 16, index_mask: 0x3F_FFFF, pool: 0x8F2_37C8, records_at: 16, stride_at: 32, record: 48 },
    draw_record_at: 0x60,
    draw_record: 92,
};

/// The image's base, set before the first detour is placed.
static BASE: OnceLock<usize> = OnceLock::new();

fn table() -> Option<(&'static HeapEvents, usize)> {
    BASE.get().map(|&base| (&TABLE_1021, base))
}

/// The functions as they were, one per hook, by the indices below.
static ORIGINALS: [AtomicUsize; 17] = [const { AtomicUsize::new(0) }; 17];
const WRITEBACK: usize = 0;
const FLIP: usize = 1;
const ENQUEUE_LISTS: usize = 2;
const ENQUEUE_BATCH: usize = 3;
const KICK: usize = 4;
const KICK_ASYNC: usize = 5;
const END_PHASE_SUBMIT: usize = 6;
const MATERIAL_CREATE: usize = 7;
const MATERIAL_SET_PARAM: usize = 8;
const MATERIAL_SET_TEXTURE: usize = 9;
const MATERIAL_REBUILD_TEXTURES: usize = 10;
const MATERIAL_BIND: usize = 11;
const RECORD_REBUILD: usize = 12;
const DRAWPACKET_BUILD: usize = 13;
const DISCARD_BATCH: usize = 14;
const VIEW_FINISH: usize = 15;
const MATERIAL_COPY_PARAM: usize = 16;

/// # Safety
/// Slot `row` of [`ORIGINALS`] holds the function as it was, of type `F`.
unsafe fn original<F: Copy>(row: usize) -> F {
    let at = ORIGINALS[row].load(Ordering::Acquire);
    // SAFETY: by the contract, a function pointer of type `F`.
    unsafe { std::mem::transmute_copy(&at) }
}

/// A field of a title structure.
///
/// # Safety
/// `address` is readable for a `T`.
unsafe fn load<T: Copy>(address: usize) -> T {
    // SAFETY: by the contract.
    unsafe { (address as *const T).read_unaligned() }
}

/// A title global, which other threads may store meanwhile.
///
/// # Safety
/// `address` is a global of the title's image, aligned for a `T`.
unsafe fn global<T: Copy>(address: usize) -> T {
    // SAFETY: by the contract.
    unsafe { (address as *const T).read_volatile() }
}

/// What the detours saw that the reading of the title's code says does not
/// happen, since the start: walks stopped at the pool's length, pages or
/// cursors outside the pool, marks of a page's earlier lifetime, bytes
/// below the trimmed cursor at the nested enqueue of kicks and of ends of
/// phase, transient bytes allocated inside an async kick, material binds
/// that ended while a setter ran, and those that waited for a setter of the
/// bound material.
static SEEN: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const WALK_STOPPED: usize = 0;
const OUTSIDE: usize = 1;
const STALE_MARK: usize = 2;
const KICK_BELOW_TRIM: usize = 3;
const END_PHASE_BELOW_TRIM: usize = 4;
const ASYNC_KICK_ALLOCATED: usize = 5;
const BIND_WHILE_SETTING: usize = 6;
const BIND_WAITED: usize = 7;

fn seen(what: usize, n: u64) {
    SEEN[what].fetch_add(n, Ordering::Relaxed);
}

/// The flips between two lines of [`SEEN`].
const FLIPS_PER_LINE: u64 = 300;
static FLIPS: AtomicU64 = AtomicU64::new(0);

/// A walk's bound where the title gives none.
const WALK_GUARD: usize = 1 << 16;

/// The transient pool, and per page the cursor its holder had at its last
/// kick (0: none since its last release).
struct Pool {
    base: usize,
    page: usize,
    marks: Box<[AtomicUsize]>,
}

impl Pool {
    /// The mark of the page at `memory`, if it is a page of the pool.
    fn mark(&self, memory: usize) -> Option<&AtomicUsize> {
        let offset = memory.wrapping_sub(self.base);
        if offset % self.page != 0 {
            return None;
        }
        self.marks.get(offset / self.page)
    }
}

/// How far each frame heap's write-back job went since the last flip (the
/// base it wrote back from and the end of its range), and the transient
/// pages' marks.
struct Marks {
    heaps: Mutex<[(usize, usize); 3]>,
    pool: OnceLock<Pool>,
}

static MARKS: Marks = Marks { heaps: Mutex::new([(0, 0); 3]), pool: OnceLock::new() };

impl Marks {
    fn job_wrote(&self, i: usize, base: usize, end: usize) {
        self.heaps.lock().unwrap_or_else(PoisonError::into_inner)[i] = (base, end);
    }

    /// Where the job's range of heap `i` ended, if it was of the buffer at
    /// `base`; forgotten either way.
    fn job_end(&self, i: usize, base: usize) -> Option<usize> {
        let (of, end) = std::mem::take(&mut self.heaps.lock().unwrap_or_else(PoisonError::into_inner)[i]);
        (of == base && base != 0).then_some(end)
    }

    /// The transient pool, once the title has made it.
    fn pool(&self, t: &HeapEvents, image: usize) -> Option<&Pool> {
        if let Some(pool) = self.pool.get() {
            return Some(pool);
        }
        let tp = &t.transient;
        // SAFETY: the title's globals, written once before any page is
        // handed out.
        let (base, page, count) = unsafe {
            (
                global::<usize>(image + tp.pool_base),
                global::<u32>(image + tp.page_size) as usize,
                global::<u32>(image + tp.page_count) as usize,
            )
        };
        if base == 0 || page == 0 || count == 0 {
            return None;
        }
        let marks = (0..count).map(|_| AtomicUsize::new(0)).collect();
        let _ = self.pool.set(Pool { base, page, marks });
        self.pool.get()
    }
}

/// In place of the cache write-back: the range is final; a range from the
/// current base of a heap the job writes back is the job's, and its end is
/// that heap's mark. Then the function.
extern "system" fn written_back(address: usize, len: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { original(WRITEBACK) };
    if !heapfeed::on() {
        return original(address, len);
    }
    if let Some((t, image)) = table() {
        if len > 0 {
            heapfeed::written(address, len, Event::WriteBack);
        }
        let f = &t.frame_heaps;
        for (i, &heap) in f.written_back.iter().enumerate() {
            // SAFETY: the title's global, eight bytes per heap.
            let base: usize = unsafe { global(image + f.base + size_of::<u64>() * heap) };
            if base != 0 && base == address {
                MARKS.job_wrote(i, base, address + len);
            }
        }
    }
    original(address, len)
}

/// In place of the frame heaps' flip: before the function, the bottom-up
/// ranges of heaps 1 to 3 the job did not write back, heap 4's buffers as
/// the card's own, the heap's parts, and the flip.
extern "system" fn flipping() -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn() -> u64 = unsafe { original(FLIP) };
    if !heapfeed::on() {
        return original();
    }
    if let Some((t, image)) = table() {
        // SAFETY: the table's globals of this image; the flip runs with the
        // render thread idle.
        unsafe { flip_ranges(t, image) };
        let flips = FLIPS.fetch_add(1, Ordering::Relaxed) + 1;
        if flips.is_multiple_of(FLIPS_PER_LINE) {
            print_seen();
        }
        if flips == 600 || flips.is_multiple_of(20_000) {
            // SAFETY: as above.
            unsafe { print_frame_heaps(t, image, flips) };
        }
    }
    original()
}

/// The names of the frame heaps' buffers, by heap and buffer slot.
const FRAME_HEAP_BUFFERS: [[&str; 3]; 6] = [
    ["frame heap 0, buffer 0", "frame heap 0, buffer 1", "frame heap 0, buffer 2"],
    ["frame heap 1, buffer 0", "frame heap 1, buffer 1", "frame heap 1, buffer 2"],
    ["frame heap 2, buffer 0", "frame heap 2, buffer 1", "frame heap 2, buffer 2"],
    ["frame heap 3, buffer 0", "frame heap 3, buffer 1", "frame heap 3, buffer 2"],
    ["frame heap 4, buffer 0", "frame heap 4, buffer 1", "frame heap 4, buffer 2"],
    ["frame heap 5, buffer 0", "frame heap 5, buffer 1", "frame heap 5, buffer 2"],
];

/// # Safety
/// `t` is the table of the image at `image`, whose frame heaps are laid out.
unsafe fn flip_ranges(t: &HeapEvents, image: usize) {
    let f = &t.frame_heaps;
    for (i, &heap) in f.written_back.iter().enumerate() {
        // SAFETY: eight bytes per heap each; the state's low dword is the
        // bottom cursor.
        let (base, state) =
            unsafe { (global::<usize>(image + f.base + size_of::<u64>() * heap), global::<u64>(image + f.state + size_of::<u64>() * heap)) };
        let start = MARKS.job_end(i, base).unwrap_or(base);
        let end = base + (state as u32) as usize;
        if base != 0 && end > start {
            heapfeed::written(start, end - start, Event::Flip);
        }
    }
    for &heap in &f.top_down {
        // SAFETY: eight bytes per heap for the base and the state, a u32 per
        // heap for the size.
        let (base, state, size) = unsafe {
            (
                global::<usize>(image + f.base + size_of::<u64>() * heap),
                global::<u64>(image + f.state + size_of::<u64>() * heap),
                global::<u32>(image + f.sizes + size_of::<u32>() * heap) as usize,
            )
        };
        let top = (state >> 32) as usize;
        if base != 0 && top < size {
            heapfeed::written(base + top, size - top, Event::Flip);
        }
    }
    let mut cards = Vec::with_capacity(f.cards.len() * f.buffer_slots);
    for &heap in &f.cards {
        // SAFETY: a u32 per heap each and the heap's buffer slots.
        unsafe {
            let count = (global::<u32>(image + f.counts + size_of::<u32>() * heap) as usize).min(f.buffer_slots);
            let size = global::<u32>(image + f.sizes + size_of::<u32>() * heap) as usize;
            for slot in 0..count {
                let buffer: usize = global(image + f.buffers + f.buffer_stride * heap + size_of::<u64>() * slot);
                if buffer != 0 && size != 0 {
                    cards.push((buffer, buffer + size));
                }
            }
        }
    }
    heapfeed::cards_own(&cards);
    let mut parts = Vec::with_capacity(FRAME_HEAP_BUFFERS.len() * f.buffer_slots + 2);
    for (heap, names) in FRAME_HEAP_BUFFERS.iter().enumerate().skip(1) {
        // SAFETY: as above.
        unsafe {
            let count = (global::<u32>(image + f.counts + size_of::<u32>() * heap) as usize).min(f.buffer_slots);
            let size = global::<u32>(image + f.sizes + size_of::<u32>() * heap) as usize;
            for (slot, &name) in names.iter().enumerate().take(count) {
                let buffer: usize = global(image + f.buffers + f.buffer_stride * heap + size_of::<u64>() * slot);
                if buffer != 0 && size != 0 {
                    parts.push((name, buffer, buffer + size));
                }
            }
        }
    }
    // SAFETY: the gpupool region's address and size; the transient pool's.
    unsafe {
        let (pool, bytes) = (global::<usize>(image + f.gpupool), global::<u64>(image + f.gpupool_size) as usize);
        if pool != 0 && bytes != 0 {
            parts.push(("the gpupool region", pool, pool + bytes));
        }
        let tp = &t.transient;
        let (pool, bytes) = (global::<usize>(image + tp.pool_base), global::<u64>(image + tp.pool_size) as usize);
        if pool != 0 && bytes != 0 {
            parts.push(("the transient pool", pool, pool + bytes));
        }
    }
    heapfeed::parts(&parts);
    heapfeed::flipped();
}

/// Each frame heap as its globals stand at a flip: the current base, the
/// state's two dwords, the size and the buffers.
///
/// # Safety
/// As [`flip_ranges`].
unsafe fn print_frame_heaps(t: &HeapEvents, image: usize, flips: u64) {
    use std::fmt::Write;
    let f = &t.frame_heaps;
    let mut heaps = String::new();
    for heap in 0..FRAME_HEAP_BUFFERS.len() {
        // SAFETY: eight bytes per heap for the base and the state, a u32
        // per heap for the size and the count, the heap's buffer slots.
        unsafe {
            let base: usize = global(image + f.base + size_of::<u64>() * heap);
            let state: u64 = global(image + f.state + size_of::<u64>() * heap);
            let size = global::<u32>(image + f.sizes + size_of::<u32>() * heap);
            let count = (global::<u32>(image + f.counts + size_of::<u32>() * heap) as usize).min(f.buffer_slots);
            let _ = write!(heaps, "; heap {heap}: base {base:#x}, state {:#x} {:#x}, size {size:#x}, buffers", state as u32, state >> 32);
            for slot in 0..count {
                let buffer: usize = global(image + f.buffers + f.buffer_stride * heap + size_of::<u64>() * slot);
                let _ = write!(heaps, " {buffer:#x}");
            }
        }
    }
    let r = &t.record_pool;
    // SAFETY: the title's global, the pool's descriptor read only when not 0.
    let (records, stride) = unsafe {
        let pool: usize = global(image + r.pool);
        if pool == 0 { (0, 0) } else { (load::<usize>(pool + r.records_at), load::<u32>(pool + r.stride_at)) }
    };
    tracing::info!("heap events: the frame heaps at flip {flips}{heaps}; the record pool's records at {records:#x}, {stride} bytes apart");
}

fn print_seen() {
    let n = |i: usize| SEEN[i].load(Ordering::Relaxed);
    tracing::info!(
        "heap events: since the start: page walks stopped at the pool's length {}, pages or cursors outside the pool {}, marks of a \
         page's earlier lifetime {}; bytes below the trimmed cursor at the nested enqueue: kicks {}, ends of phase {}; transient bytes \
         allocated inside an async kick {}; material binds ended while a setter ran {}, waiting for a setter of the bound material {}; \
         view finishes spared an object the instance map does not hold {}",
        n(WALK_STOPPED),
        n(OUTSIDE),
        n(STALE_MARK),
        n(KICK_BELOW_TRIM),
        n(END_PHASE_BELOW_TRIM),
        n(ASYNC_KICK_ALLOCATED),
        n(BIND_WHILE_SETTING),
        n(BIND_WAITED),
        UNHELD.load(Ordering::Relaxed),
    );
}

/// Each page on the freed chains of a batch's entries: `each(pool, memory,
/// page size)`.
///
/// # Safety
/// `batch` is a submit batch the title passed to an enqueue or a discard,
/// alive for the call; `t` is the table of the image at `image`.
unsafe fn walk_freed(t: &HeapEvents, image: usize, batch: usize, each: impl FnMut(Option<&Pool>, usize, usize)) {
    let tp = &t.transient;
    // SAFETY: by the contract.
    unsafe { walk_pages(t, image, batch, tp.entry_freed_at, tp.page_next_at, each) };
}

/// Each page on one chain of a batch's entries: the chain whose head is at
/// `head_at` of an entry and whose link is at `next_at` of a page record.
///
/// # Safety
/// As [`walk_freed`].
unsafe fn walk_pages(t: &HeapEvents, image: usize, batch: usize, head_at: usize, next_at: usize, mut each: impl FnMut(Option<&Pool>, usize, usize)) {
    let tp = &t.transient;
    let pool = MARKS.pool(t, image);
    // SAFETY: the title's global.
    let page = pool.map_or_else(|| unsafe { global::<u32>(image + tp.page_size) as usize }, |p| p.page);
    if batch == 0 || page == 0 {
        return;
    }
    let most = pool.map_or(WALK_GUARD, |p| p.marks.len());
    let (mut entries, mut pages) = (0, 0);
    // SAFETY: the batch's entries and their page chains, each ending at 0,
    // every link read only when not 0.
    unsafe {
        let mut entry: usize = load(batch + tp.batch_entries_at);
        while entry != 0 {
            entries += 1;
            if entries > WALK_GUARD {
                seen(WALK_STOPPED, 1);
                return;
            }
            let mut record: usize = load(entry + head_at);
            while record != 0 {
                pages += 1;
                if pages > most {
                    seen(WALK_STOPPED, 1);
                    return;
                }
                each(pool, load(record + tp.page_memory_at), page);
                record = load(record + next_at);
            }
            entry = load(entry + tp.entry_next_at);
        }
    }
}

/// The pages on the freed chains of a batch's entries are final.
///
/// # Safety
/// As [`walk_freed`].
unsafe fn release_freed(t: &HeapEvents, image: usize, batch: usize) {
    // SAFETY: by the contract.
    unsafe { walk_freed(t, image, batch, release_page) };
}

/// What a keep-enqueue's context holds at its nested enqueue: its kept
/// page's memory (0: none), and the page it kept at its keep-enqueue
/// before with the cursor it had there, if it has left that page since.
#[derive(Clone, Copy, Default)]
struct Held {
    kept: usize,
    left: Option<(usize, usize)>,
}

/// Per context (its page state's address): the page it kept at its last
/// keep-enqueue of the graphics queue and its cursor there.
static LAST_KEPT: Mutex<BTreeMap<usize, (usize, usize)>> = Mutex::new(BTreeMap::new());

/// The pages a batch of the graphics queue names, at its enqueue: its freed
/// pages are final, and so are the pages its context retired and still
/// holds (every page first taken since the context's enqueue before is on
/// a chain of the batch's entries; the one other page written since is the
/// page kept there). Each that is neither freed nor kept goes up whole, or
/// below its mark.
///
/// # Safety
/// As [`walk_freed`].
unsafe fn enqueue_pages(t: &HeapEvents, image: usize, batch: usize, held: Held) {
    let tp = &t.transient;
    let mut freed = Vec::new();
    // SAFETY: by the contract.
    unsafe {
        walk_freed(t, image, batch, |pool, memory, page| {
            freed.push(memory);
            release_page(pool, memory, page);
        });
        walk_pages(t, image, batch, tp.entry_taken_at, tp.page_next_taken_at, |_, memory, page| {
            if memory != 0 && memory != held.kept && !freed.contains(&memory) {
                heapfeed::written(memory, page, Event::TransientRetired);
            }
        });
    }
    if let Some((memory, cursor)) = held.left
        && cursor > memory
        && let Some(mark) = MARKS.pool(t, image).and_then(|p| p.mark(memory))
        && mark.load(Ordering::Acquire) == cursor
    {
        heapfeed::written(memory, cursor - memory, Event::TransientRetired);
    }
}

/// One released page at `memory`, `page` bytes: whole, or below its mark.
fn release_page(pool: Option<&Pool>, memory: usize, page: usize) {
    if memory == 0 {
        seen(OUTSIDE, 1);
        return;
    }
    let end = memory + page;
    let mark = match pool.and_then(|p| p.mark(memory)) {
        Some(mark) => mark.swap(0, Ordering::AcqRel),
        None => {
            seen(OUTSIDE, 1);
            0
        }
    };
    let top = match mark {
        0 => end,
        m if (memory..=end).contains(&m) => m,
        _ => {
            seen(STALE_MARK, 1);
            end
        }
    };
    if top > memory {
        heapfeed::written(memory, top - memory, Event::TransientRelease);
    }
}

/// A context's page state as it stands.
#[derive(Clone, Copy)]
struct PageState {
    record: usize,
    memory: usize,
    cursor: usize,
    left: usize,
}

/// # Safety
/// `cmdbuf` is a context's page state, laid out as `t` says.
unsafe fn page_state(t: &HeapEvents, cmdbuf: usize) -> PageState {
    let tp = &t.transient;
    // SAFETY: by the contract; the record's memory read only when there is
    // a record.
    unsafe {
        let record: usize = load(cmdbuf + tp.page_at);
        PageState {
            record,
            memory: if record == 0 { 0 } else { load(record + tp.page_memory_at) },
            cursor: load(cmdbuf + tp.cursor_at),
            left: load::<u32>(cmdbuf + tp.left_at) as usize,
        }
    }
}

/// Where a cursor stands after the trim before a keep-enqueue.
fn trimmed(t: &HeapEvents, state: PageState) -> usize {
    state.cursor - (state.cursor % t.transient.trim).min(state.left)
}

/// The kept page of `cmdbuf` as it stands: from its cursor up to its mark
/// (or its end) is final, and the mark moves to the cursor.
///
/// # Safety
/// As [`page_state`]; `t` is the table of the image at `image`.
unsafe fn kept(t: &HeapEvents, image: usize, cmdbuf: usize) -> Option<PageState> {
    // SAFETY: by the contract.
    let state = unsafe { page_state(t, cmdbuf) };
    if state.record == 0 {
        return None;
    }
    let pool = MARKS.pool(t, image)?;
    let end = state.memory + pool.page;
    if state.memory == 0 || !(state.memory..=end).contains(&state.cursor) {
        seen(OUTSIDE, 1);
        return None;
    }
    let previous = match pool.mark(state.memory) {
        Some(mark) => mark.swap(state.cursor, Ordering::AcqRel),
        None => {
            seen(OUTSIDE, 1);
            0
        }
    };
    let top = match previous {
        0 => end,
        m if (state.cursor..=end).contains(&m) => m,
        _ => {
            seen(STALE_MARK, 1);
            end
        }
    };
    if top > state.cursor {
        heapfeed::written(state.cursor, top - state.cursor, Event::TransientKick);
    }
    Some(state)
}

/// A keep-enqueue of the graphics queue running on this thread.
#[derive(Clone, Copy)]
struct Keeping {
    cmdbuf: usize,
    entry: PageState,
    below_trim: usize,
}

thread_local! {
    /// The keep-enqueue this thread is in, until the nested enqueue takes
    /// it or the outer function returns.
    static KEEPING: Cell<Option<Keeping>> = const { Cell::new(None) };
}

/// The note of a keep-enqueue, cleared when the outer function returns.
struct KeepNote(Option<Keeping>);

impl KeepNote {
    fn new(keeping: Keeping) -> Self {
        KeepNote(KEEPING.replace(Some(keeping)))
    }
}

impl Drop for KeepNote {
    fn drop(&mut self) {
        KEEPING.set(self.0);
    }
}

/// # Safety
/// As [`page_state`].
unsafe fn keep_note(t: &HeapEvents, cmdbuf: usize, below_trim: usize) -> KeepNote {
    // SAFETY: by the contract.
    KeepNote::new(Keeping { cmdbuf, entry: unsafe { page_state(t, cmdbuf) }, below_trim })
}

/// At the nested enqueue of a keep-enqueue on this thread: the kept page
/// from the cursor as it stands now, and how far the cursor fell beyond
/// the trim since the outer entry. What the context holds.
///
/// # Safety
/// As [`kept`].
unsafe fn kept_at_enqueue(t: &HeapEvents, image: usize, keeping: Keeping) -> Held {
    // SAFETY: by the contract.
    let now = unsafe { kept(t, image, keeping.cmdbuf) };
    let mut last = LAST_KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(now) = now else {
        last.remove(&keeping.cmdbuf);
        return Held::default();
    };
    let before = last.insert(keeping.cmdbuf, (now.memory, now.cursor));
    drop(last);
    if now.record == keeping.entry.record {
        let expected = trimmed(t, keeping.entry);
        if now.cursor < expected {
            seen(keeping.below_trim, (expected - now.cursor) as u64);
        }
    }
    Held { kept: now.memory, left: before.filter(|b| b.0 != now.memory) }
}

extern "system" fn enqueueing_lists(batch: usize, b: usize, c: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { original(ENQUEUE_LISTS) };
    if !heapfeed::on() {
        return original(batch, b, c);
    }
    if let Some((t, image)) = table() {
        // SAFETY: the context of the keep-enqueue this call is nested in.
        let held = KEEPING.take().map_or_else(Held::default, |keeping| unsafe { kept_at_enqueue(t, image, keeping) });
        // SAFETY: the batch the title passed, alive for this call.
        unsafe { enqueue_pages(t, image, batch, held) };
    }
    original(batch, b, c)
}

extern "system" fn enqueueing_batch(queue: usize, batch: usize, c: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { original(ENQUEUE_BATCH) };
    if !heapfeed::on() {
        return original(queue, batch, c);
    }
    if let Some((t, image)) = table() {
        // SAFETY: the batch the title passed, alive for this call.
        unsafe { release_freed(t, image, batch) };
    }
    original(queue, batch, c)
}

/// A batch never executed: nothing goes up, its pages' marks are forgotten.
extern "system" fn discarding(queue: usize, batch: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { original(DISCARD_BATCH) };
    if !heapfeed::on() {
        return original(queue, batch);
    }
    if let Some((t, image)) = table() {
        // SAFETY: the batch the title passed, alive for this call.
        unsafe {
            walk_freed(t, image, batch, |pool, memory, _| {
                if let Some(mark) = pool.and_then(|p| p.mark(memory)) {
                    mark.store(0, Ordering::Release);
                }
            })
        };
    }
    original(queue, batch)
}

extern "system" fn kicking(cmdbuf: usize, token: usize, ctx: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { original(KICK) };
    if !heapfeed::on() {
        return original(cmdbuf, token, ctx);
    }
    // SAFETY: the context's page state the title passed, alive for the call.
    let _note = table().map(|(t, _)| unsafe { keep_note(t, cmdbuf, KICK_BELOW_TRIM) });
    original(cmdbuf, token, ctx)
}

extern "system" fn phase_submitting(ctx: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize) -> u64 = unsafe { original(END_PHASE_SUBMIT) };
    if !heapfeed::on() {
        return original(ctx);
    }
    let _note = table().and_then(|(t, _)| {
        let tp = &t.transient;
        // SAFETY: the context the title passed: its flag byte and page state.
        unsafe { (load::<u8>(ctx + tp.submit_flag_at) == tp.submit_flag).then(|| keep_note(t, ctx + tp.context_cmdbuf_at, END_PHASE_BELOW_TRIM)) }
    });
    original(ctx)
}

/// The kept page from its cursor at entry is final (the batch may be
/// enqueued on another thread before the function returns); then the
/// function, and the bytes allocated meanwhile on the same page.
extern "system" fn kicking_async(cmdbuf: usize, token: usize, cctx: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { original(KICK_ASYNC) };
    if !heapfeed::on() {
        return original(cmdbuf, token, cctx);
    }
    let Some((t, image)) = table() else {
        return original(cmdbuf, token, cctx);
    };
    // SAFETY: the context's page state the title passed.
    let entry = unsafe { kept(t, image, cmdbuf) };
    let result = original(cmdbuf, token, cctx);
    if let Some(entry) = entry {
        // SAFETY: as above.
        let now = unsafe { page_state(t, cmdbuf) };
        let expected = trimmed(t, entry);
        if now.record == entry.record && now.cursor < expected {
            heapfeed::written(now.cursor, entry.cursor - now.cursor, Event::TransientKick);
            if let Some(mark) = MARKS.pool(t, image).and_then(|p| p.mark(entry.memory)) {
                mark.store(now.cursor, Ordering::Release);
            }
            seen(ASYNC_KICK_ALLOCATED, (expected - now.cursor) as u64);
        }
    }
    result
}

/// A material's instances as its structures hold them now: S, the handles
/// (0: none), the blocks n and the table's slots.
struct Instances {
    shader: usize,
    handles: usize,
    blocks: usize,
    slots: usize,
}

/// # Safety
/// `material` is 0 or a material the title passed, alive for the call.
unsafe fn instances(t: &HeapEvents, material: usize) -> Option<Instances> {
    let m = &t.materials;
    if material == 0 {
        return None;
    }
    // SAFETY: P at +0, S at P+0, each read only when not 0.
    unsafe {
        let p: usize = load(material);
        if p == 0 {
            return None;
        }
        let shader: usize = load(p);
        if shader == 0 {
            return None;
        }
        Some(Instances {
            shader,
            handles: load(material + m.handles_at),
            blocks: usize::from(load::<u8>(shader + m.block_count_at)),
            slots: usize::from(load::<u8>(p + m.table_slots_at)),
        })
    }
}

fn handle(t: &HeapEvents, of: &Instances, i: usize) -> usize {
    of.handles + t.materials.handle * i
}

/// # Safety
/// `of` was read by [`instances`] with handles; handle `i` exists.
unsafe fn stamp(t: &HeapEvents, of: &Instances, i: usize) -> u64 {
    // SAFETY: by the contract.
    unsafe { load(handle(t, of, i) + t.materials.stamp_at) }
}

/// Block `k`'s instance is final.
///
/// # Safety
/// `of` was read by [`instances`] with handles.
unsafe fn block_written(t: &HeapEvents, of: &Instances, k: usize) {
    if k >= of.blocks {
        return;
    }
    // SAFETY: handle k of n, and the shader's sizes, read only when not 0.
    unsafe {
        let sizes: usize = load(of.shader + t.materials.block_sizes_at);
        if sizes == 0 {
            return;
        }
        let size = usize::from(load::<u16>(sizes + size_of::<u16>() * k));
        let ptr: usize = load(handle(t, of, k));
        if ptr != 0 && size != 0 {
            heapfeed::written(ptr, size, Event::Material);
        }
    }
}

/// The texture-index table's instance is final.
///
/// # Safety
/// `of` was read by [`instances`] with handles.
unsafe fn table_written(t: &HeapEvents, of: &Instances) {
    if of.slots == 0 {
        return;
    }
    // SAFETY: with slots, the handles are n + 1 and the table's is H[n].
    let ptr: usize = unsafe { load(handle(t, of, of.blocks)) };
    if ptr != 0 {
        heapfeed::written(ptr, t.materials.table_slot * of.slots, Event::Material);
    }
}

/// The setters of a material's instances in flight (one entry each, by the
/// material passed). A setter can be inside its function while another
/// thread binds that material, and the bind takes an instance still being
/// written; so a bind whose material has a setter in flight ends only when
/// that setter's statement is made ([`setters_done`]). No setter waits for
/// a recording thread or calls a bind, so a waiting bind cannot hold up
/// what it waits for.
struct Setters {
    materials: Mutex<Vec<usize>>,
    done: Condvar,
}

static SETTERS: Setters = Setters { materials: Mutex::new(Vec::new()), done: Condvar::new() };

/// How many entries [`SETTERS`] holds: read by every bind with no lock.
static SETTING: AtomicUsize = AtomicUsize::new(0);

/// A setter of the material's instances in flight on this thread.
struct Setting(usize);

impl Setting {
    fn new(material: usize) -> Self {
        let mut materials = SETTERS.materials.lock().unwrap_or_else(PoisonError::into_inner);
        materials.push(material);
        SETTING.fetch_add(1, Ordering::SeqCst);
        Setting(material)
    }
}

impl Drop for Setting {
    fn drop(&mut self) {
        let mut materials = SETTERS.materials.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(i) = materials.iter().position(|&m| m == self.0) {
            materials.swap_remove(i);
        }
        SETTING.fetch_sub(1, Ordering::SeqCst);
        drop(materials);
        SETTERS.done.notify_all();
    }
}

fn setters_done(material: usize) {
    seen(BIND_WHILE_SETTING, 1);
    let mut materials = SETTERS.materials.lock().unwrap_or_else(PoisonError::into_inner);
    if !materials.contains(&material) {
        return;
    }
    seen(BIND_WAITED, 1);
    while materials.contains(&material) {
        materials = SETTERS.done.wait(materials).unwrap_or_else(PoisonError::into_inner);
    }
}

/// The instances of the material at `material`, as its writer left them.
fn material_written(material: usize, blocks: bool, table_too: bool) {
    let Some((t, _)) = table() else {
        return;
    };
    // SAFETY: the material the title passed to the writer, alive at its
    // return; the handles read only when not 0.
    unsafe {
        let Some(of) = instances(t, material).filter(|of| of.handles != 0) else {
            return;
        };
        if blocks {
            for k in 0..of.blocks {
                block_written(t, &of, k);
            }
        }
        if table_too {
            table_written(t, &of);
        }
    }
}

extern "system" fn material_created(material: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize) -> u64 = unsafe { original(MATERIAL_CREATE) };
    if !heapfeed::on() {
        return original(material);
    }
    let result = original(material);
    material_written(material, true, true);
    result
}

extern "system" fn material_param_set(material: usize, param: usize, source: usize, size: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { original(MATERIAL_SET_PARAM) };
    if !heapfeed::on() {
        return original(material, param, source, size);
    }
    let _setting = Setting::new(material);
    let result = original(material, param, source, size);
    // A byte, in the low byte of its register.
    let param = param & 0xff;
    if param != 0
        && let Some((t, _)) = table()
    {
        let m = &t.materials;
        // SAFETY: the material the title passed: its shader's parameter
        // table (read only when not 0) and the block it names.
        unsafe {
            if let Some(of) = instances(t, material).filter(|of| of.handles != 0) {
                let params: usize = load(of.shader + m.params_at);
                if params != 0 {
                    let k = load::<u16>(params + m.param_stride * (param - 1) + m.param_block_at);
                    block_written(t, &of, usize::from(k));
                }
            }
        }
    }
    result
}

extern "system" fn material_param_copied(material: usize, param: usize, source: usize, source_param: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { original(MATERIAL_COPY_PARAM) };
    if !heapfeed::on() {
        return original(material, param, source, source_param);
    }
    let result = original(material, param, source, source_param);
    let param = param & 0xff;
    if param != 0
        && let Some((t, _)) = table()
    {
        let m = &t.materials;
        // SAFETY: as above, the parameter's kind too.
        unsafe {
            if let Some(of) = instances(t, material).filter(|of| of.handles != 0) {
                let params: usize = load(of.shader + m.params_at);
                if params != 0 {
                    let record = params + m.param_stride * (param - 1);
                    if load::<u8>(record + m.param_kind_at) == m.param_constant {
                        block_written(t, &of, usize::from(load::<u16>(record + m.param_block_at)));
                    }
                }
            }
        }
    }
    result
}

extern "system" fn material_texture_set(material: usize, slot: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { original(MATERIAL_SET_TEXTURE) };
    if !heapfeed::on() {
        return original(material, slot);
    }
    let setting = Setting::new(material);
    let result = original(material, slot);
    material_written(material, false, true);
    drop(setting);
    result
}

extern "system" fn material_textures_rebuilt(material: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize) -> u64 = unsafe { original(MATERIAL_REBUILD_TEXTURES) };
    if !heapfeed::on() {
        return original(material);
    }
    let setting = Setting::new(material);
    let result = original(material);
    material_written(material, false, true);
    drop(setting);
    result
}

/// Each handle the descriptor names whose stamp is 0 (bound for the first
/// time since it was written) is final; then the function; then, while a
/// setter of the material is in flight, the wait for its statement. The
/// full fence keeps the function's stamps and the load of [`SETTING`] in
/// order.
extern "system" fn material_binding(material: usize, ctx: usize, descriptor: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { original(MATERIAL_BIND) };
    if !heapfeed::on() || descriptor == 0 {
        return original(material, ctx, descriptor);
    }
    if let Some((t, _)) = table() {
        let m = &t.materials;
        // SAFETY: the material and the descriptor the title passed: the
        // descriptor's bytes as the table lays them out, the handles named.
        unsafe {
            if let Some(of) = instances(t, material).filter(|of| of.handles != 0) {
                let root: u8 = load(descriptor + m.bind_root_at);
                let view: u8 = load(descriptor + m.bind_view_at);
                if (root != m.no_root_constant || view != 0) && of.slots != 0 && stamp(t, &of, of.blocks) == 0 {
                    table_written(t, &of);
                }
                let textures = usize::from(load::<u8>(descriptor + m.bind_textures_at));
                let blocks_at = descriptor + m.bind_textures_at + 1 + textures;
                let named = usize::from(load::<u8>(blocks_at));
                for j in 0..named {
                    let k = usize::from(load::<u8>(blocks_at + 1 + j));
                    if k < of.blocks && stamp(t, &of, k) == 0 {
                        block_written(t, &of, k);
                    }
                }
            }
        }
    }
    let result = original(material, ctx, descriptor);
    fence(Ordering::SeqCst);
    if SETTING.load(Ordering::Relaxed) != 0 {
        setters_done(material);
    }
    result
}

extern "system" fn record_rebuilt(set: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize) -> u64 = unsafe { original(RECORD_REBUILD) };
    if !heapfeed::on() {
        return original(set);
    }
    let Some((t, image)) = table() else {
        return original(set);
    };
    let r = &t.record_pool;
    // SAFETY: the set the title passed, alive for this call.
    let writes = set != 0 && unsafe { load::<i64>(set + r.rebuild_at) } < 0;
    let result = original(set);
    if writes {
        // SAFETY: the title's global, the pool's descriptor (read only when
        // not 0): its records' base and stride.
        unsafe {
            let pool: usize = global(image + r.pool);
            if pool != 0 {
                let records: usize = load(pool + r.records_at);
                let stride = load::<u32>(pool + r.stride_at) as usize;
                let index = (result & r.index_mask) as usize;
                if records != 0 {
                    heapfeed::written(records + index * stride, r.record, Event::RecordPool);
                }
            }
        }
    }
    result
}

/// The function, then the item's draw record, which it writes on every
/// path after its write-backs.
extern "system" fn drawpacket_built(item: usize, model: usize, a: u64, b: u64, e: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, u64, u64, u64) -> u64 = unsafe { original(DRAWPACKET_BUILD) };
    if !heapfeed::on() {
        return original(item, model, a, b, e);
    }
    let result = original(item, model, a, b, e);
    if item != 0
        && let Some((t, _)) = table()
    {
        // SAFETY: the item the title passed, alive at the return.
        let record: usize = unsafe { load(item + t.draw_record_at) };
        if record != 0 {
            heapfeed::written(record, t.draw_record, Event::WriteBack);
        }
    }
    result
}

/// The drawpacket item of `entity` for `view` with sub-item 0; 0 if none.
///
/// # Safety
/// `entity` is an entity the title's list for the view names.
unsafe fn view_item(t: &HeapEvents, entity: usize, view: u32) -> usize {
    let v = &t.view_items;
    // SAFETY: the entity's items, each key read only when the address is
    // not 0.
    unsafe {
        let count = (load::<u32>(entity + v.item_count_at) as usize).min(v.items_most);
        for i in 0..count {
            let item: usize = load(entity + v.items_at + size_of::<u64>() * i);
            if item == 0 {
                continue;
            }
            let key: u32 = load(item + v.item_key_at);
            if key >> v.view_shift == view && (key >> v.sub_shift) & v.sub_mask == 0 {
                return item;
            }
        }
    }
    0
}

/// The key of `object` in the frame's instance map as the finish job forms
/// it, with pool index `pool`; `None` when the pool has no descriptor.
///
/// # Safety
/// `object` is 0 or an object the view's list names, in an image at `image`.
unsafe fn instance_key(v: &ViewItems, image: usize, object: usize, pool: usize) -> Option<u32> {
    if object == 0 {
        return Some(0x1FFFF);
    }
    // SAFETY: the pools' table is the title's, each descriptor's fields read
    // only when it is not 0.
    unsafe {
        let descriptor: usize = global(image + v.pools + size_of::<u64>() * (pool & 0x1F));
        if descriptor == 0 {
            return None;
        }
        let base: usize = load(descriptor);
        let stride = load::<u32>(descriptor + v.pool_stride_at) as usize;
        let generations: usize = load(descriptor + v.pool_generations_at);
        if stride == 0 || generations == 0 || object < base {
            return None;
        }
        let index = ((object - base) / stride) as u32 & 0x1FFFF;
        let generation: u32 = load(generations + size_of::<u32>() * index as usize);
        Some(index | ((pool as u32 & 0x1F) << 17) | ((generation << 5) & 0xFFC0_0000))
    }
}

/// Whether the frame's instance map holds `key`, probed as its inserter
/// probes it (a group with an empty control byte ends the search).
///
/// # Safety
/// The map's globals are the title's, in an image at `image`.
unsafe fn map_holds(v: &ViewItems, image: usize, key: u32) -> bool {
    // SAFETY: the map's count and groups, each group read inside the count.
    unsafe {
        let groups_n = global::<u32>(image + v.map);
        let groups: usize = global(image + v.map + size_of::<u64>());
        if groups_n == 0 || groups == 0 || !groups_n.is_power_of_two() {
            return false;
        }
        let tag_hash = map_hash(key);
        let tag = (tag_hash & 0x7F) as u8;
        let mut group = (tag_hash >> 7) & (groups_n - 1);
        for _ in 0..groups_n {
            let at = groups + v.map_group * group as usize;
            let mut empty = false;
            for i in 0..16 {
                let control: u8 = load(at + i);
                if control == tag && load::<u32>(at + 16 + 8 * i) == key {
                    return true;
                }
                empty |= control == 0x80;
            }
            if empty {
                return false;
            }
            group = (group + 1) & (groups_n - 1);
        }
        false
    }
}

/// The instance map's hash of a key (a 32-bit finaliser).
fn map_hash(key: u32) -> u32 {
    let mut h = key ^ (key >> 16);
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^ (h >> 16)
}

/// How often the finish job was spared an object its map does not hold.
static UNHELD: AtomicU64 = AtomicU64::new(0);

/// Calls the finish job for `vis`, but first asks the frame's instance map
/// for every object of the view's list as the job will: one object the map
/// does not hold keeps the job turning and the frame never begins. Such
/// entries are left out of the list the job reads (a list of our own, the
/// title's put back at the return), so their objects are not drawn in this
/// view this frame, and each case is said. The list is untouched when every
/// object is held.
///
/// # Safety
/// `vis` is the view the title passed to its finish job, at the job's entry.
unsafe fn without_unheld(vis: usize, original: extern "system" fn(usize) -> u64) -> u64 {
    let Some((t, image)) = table() else {
        return original(vis);
    };
    let v = &t.view_items;
    if vis == 0 || v.map == 0 {
        return original(vis);
    }
    // SAFETY: the view the title passed and its list, which only its job
    // reads while it runs; the list's globals put back before the return.
    unsafe {
        let view = load::<i32>(vis + v.view_at);
        if view < 0 {
            return original(vis);
        }
        let list = image + v.lists + v.list_stride * view as usize;
        let count = global::<u32>(list + v.count_at) as usize;
        let entries: usize = global(list + v.entries_at);
        if entries == 0 || count == 0 || count > WALK_GUARD {
            return original(vis);
        }
        let unheld = |i: usize| -> Option<(usize, u32, usize)> {
            let entry = entries + v.entry * i;
            let entity: usize = load(entry + v.entry_entity_at);
            if entity != 0 && load::<u8>(entity + v.skip_at) & v.skip_bit != 0 {
                return None;
            }
            let object: usize = load(entry + v.entry_object_at);
            let pool = if object == 0 { 0 } else { load::<u8>(object + v.pool_at) as usize };
            let key = instance_key(v, image, object, pool)?;
            (!map_holds(v, image, key)).then_some((object, key, pool))
        };
        let Some(first) = (0..count).find(|&i| unheld(i).is_some()) else {
            return original(vis);
        };
        let words = v.entry / size_of::<u64>();
        let mut kept: Vec<u64> = Vec::with_capacity(count * words);
        let mut left = 0;
        for i in 0..count {
            let entry = entries + v.entry * i;
            if i >= first
                && let Some((object, key, pool)) = unheld(i)
            {
                left += 1;
                let n = UNHELD.fetch_add(1, Ordering::Relaxed);
                if n < 32 || n.is_power_of_two() {
                    let entity: usize = load(entry + v.entry_entity_at);
                    tracing::warn!(
                        "view finish: the frame's instance map does not hold the object of entry {i} of view {view}'s {count} (object \
                         {object:#x}, pool {pool}, key {key:#010x}, entity {entity:#x}, has an item: {}); map {} groups, {} entries; left \
                         out so the finish job does not turn for ever (case {})",
                        view_item(t, entity, view as u32) != 0,
                        global::<u32>(image + v.map),
                        global::<u32>(image + v.map + 4),
                        n + 1,
                    );
                }
                continue;
            }
            kept.extend_from_slice(std::slice::from_raw_parts(entry as *const u64, words));
        }
        let entries_at = (list + v.entries_at) as *mut usize;
        let count_at = (list + v.count_at) as *mut u32;
        entries_at.write_volatile(kept.as_ptr() as usize);
        count_at.write_volatile((count - left) as u32);
        let result = original(vis);
        entries_at.write_volatile(entries);
        count_at.write_volatile(count as u32);
        result
    }
}

/// The function (spared unheld objects), then the per-LOD instance lists of
/// the items it filled, each list whole.
extern "system" fn view_finished(vis: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize) -> u64 = unsafe { original(VIEW_FINISH) };
    // SAFETY: the view the title passed, at the entry of its finish job.
    let result = unsafe { without_unheld(vis, original) };
    if !heapfeed::on() || vis == 0 {
        return result;
    }
    let Some((t, image)) = table() else {
        return result;
    };
    let v = &t.view_items;
    // SAFETY: the view the title passed, alive at the return; its list of
    // CPU-path instances, which no other thread changes while the job runs.
    unsafe {
        let view = load::<i32>(vis + v.view_at);
        if view < 0 {
            return result;
        }
        let list = image + v.lists + v.list_stride * view as usize;
        let count = global::<u32>(list + v.count_at) as usize;
        let entries: usize = global(list + v.entries_at);
        if entries == 0 {
            return result;
        }
        // Consecutive entries of one entity are the rule: its item is told once.
        let (mut last, mut told) = (0, 0);
        for i in 0..count.min(WALK_GUARD) {
            let entity: usize = load(entries + v.entry * i + v.entry_entity_at);
            if entity == 0 || entity == last || load::<u8>(entity + v.skip_at) & v.skip_bit != 0 {
                continue;
            }
            last = entity;
            let item = view_item(t, entity, view as u32);
            if item == 0 || item == told {
                continue;
            }
            told = item;
            let record: usize = load(item + t.draw_record_at);
            if record == 0 {
                continue;
            }
            let bytes = load::<u32>(record + v.record_count_at) as usize * v.list_entry;
            for lod in 0..v.lods {
                let lod_list: usize = load(item + v.lod_lists_at + size_of::<u64>() * lod);
                if lod_list != 0 && bytes != 0 {
                    heapfeed::written(lod_list, bytes, Event::InstanceLists);
                }
            }
            if heapfeed::more_wanted() {
                item_arrays_written(item);
            }
        }
        if count > WALK_GUARD {
            seen(WALK_STOPPED, 1);
        }
    }
    result
}

/// The writers the first set misses, heard with `VICTORY_HEAP_EVENTS_MORE=1`
/// beside it. A check drive named them: per 64 KB block whose changed bytes
/// had no statement, the title's code that opened the block. Their reading
/// is per function, from the retail 1.0.2.1 image.
struct MoreEvents {
    /// The skinning job (`job`, built on its caller's stack): 48 bytes a
    /// bone at the job's destination, as many bones as its remap names
    /// (or, with no remap, as the skeleton has), one more when its extra
    /// byte is 1.
    skinning: Function,
    skin: SkinJob,
    /// Per-instance records (`ctx, out, source, index, values, previous`):
    /// one record, or with a negative index one per entry of the source,
    /// in stream A at `out`; when the context's flag has `b_bit`, in stream
    /// B too, `ctx[b_offset_at]` records further.
    instance_records: Function,
    records: InstanceRecords,
    /// A work item's block filled (`ctx, block, ..., obj, slot`): its caller
    /// allocates `work_block` bytes, clears them and has this fill them.
    work_fill: Function,
    work_block: usize,
    /// An entity's palette set from its model (`entity, model`): on one
    /// path a new array at `palette_at` in the entity, `palette_entry`
    /// bytes per entry, as many as the u16 at `palette_count_at` says.
    entity_palette: Function,
    palette_at: usize,
    palette_count_at: usize,
    palette_entry: usize,
    /// In a drawpacket item, two arrays its view's finish job changes: the
    /// buckets (`bucket` bytes each, as many as the u32 at
    /// `bucket_count_at`) and the entries (as many bytes as the u32 at
    /// `entries_size_at`).
    item_buckets_at: usize,
    item_bucket_count_at: usize,
    item_bucket: usize,
    item_entries_at: usize,
    item_entries_size_at: usize,
    /// No statement of these is larger: a field read wrong overstates by
    /// this at most.
    most: usize,
}

struct SkinJob {
    skeleton_at: usize,
    dest_at: usize,
    remap_at: usize,
    count_at: usize,
    extra_at: usize,
    /// In the skeleton: its bones (u32).
    skeleton_bones_at: usize,
    bone: usize,
}

struct InstanceRecords {
    /// In the source: its entries' count (u32).
    source_count_at: usize,
    /// In the context: stream B's distance in records (u32), the flag byte.
    b_offset_at: usize,
    flags_at: usize,
    b_bit: u8,
    record: usize,
}

static MORE_1021: MoreEvents = MoreEvents {
    // push r15, r14, r13
    skinning: Function { rva: 0x4E3_33F0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    skin: SkinJob { skeleton_at: 0, dest_at: 8, remap_at: 0x18, count_at: 0x20, extra_at: 0x23, skeleton_bones_at: 0x1D4, bone: 48 },
    // push rbp, r15, r14
    instance_records: Function { rva: 0x2A_4600, entry: &[0x55, 0x41, 0x57, 0x41, 0x56], rip_relative: &[] },
    records: InstanceRecords { source_count_at: 0xF4, b_offset_at: 0x160, flags_at: 0x168, b_bit: 2, record: 128 },
    work_fill: Function { rva: 0x501_7DC0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    work_block: 0x2E0,
    entity_palette: Function { rva: 0x7_92D0, entry: &[0x55, 0x41, 0x57, 0x41, 0x56], rip_relative: &[] },
    palette_at: 0x298,
    palette_count_at: 0x228,
    palette_entry: 64,
    item_buckets_at: 0x58,
    item_bucket_count_at: 0x50,
    item_bucket: 20,
    item_entries_at: 0x88,
    item_entries_size_at: 0x90,
    most: 4 << 20,
};

/// The functions as they were, one per hook of [`MORE_1021`].
static MORE_ORIGINALS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
const SKINNING: usize = 0;
const INSTANCE_RECORDS: usize = 1;
const WORK_FILL: usize = 2;
const ENTITY_PALETTE: usize = 3;

/// A function of [`MORE_1021`] as it was. Each is called with six
/// arguments: those it takes are passed on as they came, the others are
/// read from the caller's frame and not used.
///
/// # Safety
/// Its slot holds the function as it was.
unsafe fn more_original(row: usize) -> Six {
    let at = MORE_ORIGINALS[row].load(Ordering::Acquire);
    // SAFETY: by the contract, a function's address.
    unsafe { std::mem::transmute::<usize, Six>(at) }
}

type Six = extern "system" fn(usize, usize, usize, usize, usize, usize) -> u64;

/// The two arrays of `item` its view's finish job changes.
///
/// # Safety
/// `item` is a drawpacket item the finish job just filled.
unsafe fn item_arrays_written(item: usize) {
    let m = &MORE_1021;
    // SAFETY: by the contract; each array stated only when its address is
    // not 0.
    unsafe {
        let buckets: usize = load(item + m.item_buckets_at);
        if buckets != 0 {
            let n = load::<u32>(item + m.item_bucket_count_at) as usize;
            heapfeed::written(buckets, (m.item_bucket * n).min(m.most), Event::InstanceLists);
        }
        let entries: usize = load(item + m.item_entries_at);
        if entries != 0 {
            let bytes = load::<u32>(item + m.item_entries_size_at) as usize;
            heapfeed::written(entries, bytes.min(m.most), Event::InstanceLists);
        }
    }
}

/// The job read at the entry, its bones stated at the return.
extern "system" fn skinned(job: usize, b: usize, c: usize, d: usize, e: usize, f: usize) -> u64 {
    // SAFETY: the function as it was.
    let original = unsafe { more_original(SKINNING) };
    if !heapfeed::on() || job == 0 {
        return original(job, b, c, d, e, f);
    }
    let s = &MORE_1021.skin;
    // SAFETY: the job the title passed, read as the function reads it; the
    // skeleton's count only when there is no remap.
    let (dest, bones) = unsafe {
        let dest: usize = load(job + s.dest_at);
        let remap: usize = load(job + s.remap_at);
        let skeleton: usize = load(job + s.skeleton_at);
        let n = if remap != 0 {
            usize::from(load::<u16>(job + s.count_at))
        } else if skeleton != 0 {
            load::<u32>(skeleton + s.skeleton_bones_at) as usize
        } else {
            0
        };
        (dest, n + usize::from(load::<u8>(job + s.extra_at) == 1))
    };
    let result = original(job, b, c, d, e, f);
    if dest != 0 {
        heapfeed::written(dest, (s.bone * bones).min(MORE_1021.most), Event::Skinning);
    }
    result
}

/// The records' count and stream B read at the entry; both streams stated
/// whole at the return (each record is in one of them: the other's is
/// overstated).
extern "system" fn records_written(ctx: usize, out: usize, source: usize, index: usize, e: usize, f: usize) -> u64 {
    // SAFETY: the function as it was.
    let original = unsafe { more_original(INSTANCE_RECORDS) };
    if !heapfeed::on() || out == 0 {
        return original(ctx, out, source, index, e, f);
    }
    let r = &MORE_1021.records;
    // SAFETY: the context and the source the title passed, read as the
    // function reads them; each only when not 0.
    let (n, b) = unsafe {
        let n = if (index as u32 as i32) < 0 {
            if source == 0 { 0 } else { load::<u32>(source + r.source_count_at) as usize }
        } else {
            1
        };
        let b = (ctx != 0 && load::<u8>(ctx + r.flags_at) & r.b_bit != 0)
            .then(|| out.wrapping_add(r.record * load::<u32>(ctx + r.b_offset_at) as usize));
        (n, b)
    };
    let result = original(ctx, out, source, index, e, f);
    let bytes = (r.record * n).min(MORE_1021.most);
    heapfeed::written(out, bytes, Event::InstanceRecords);
    if let Some(b) = b {
        heapfeed::written(b, bytes, Event::InstanceRecords);
    }
    result
}

/// The block stated at the return when it is in the heap (no field read:
/// other callers' blocks elsewhere are left alone).
extern "system" fn work_filled(a: usize, block: usize, c: usize, d: usize, e: usize, f: usize) -> u64 {
    // SAFETY: the function as it was.
    let original = unsafe { more_original(WORK_FILL) };
    let result = original(a, block, c, d, e, f);
    if heapfeed::on() && heapfeed::holds(block) {
        heapfeed::written(block, MORE_1021.work_block, Event::Copies);
    }
    result
}

/// The entity's palette read at the entry; stated at the return when the
/// function put a new one there.
extern "system" fn palette_set(entity: usize, model: usize, c: usize, d: usize, e: usize, f: usize) -> u64 {
    // SAFETY: the function as it was.
    let original = unsafe { more_original(ENTITY_PALETTE) };
    if !heapfeed::on() || entity == 0 {
        return original(entity, model, c, d, e, f);
    }
    let m = &MORE_1021;
    // SAFETY: the entity the title passed, alive for this call.
    let before: usize = unsafe { load(entity + m.palette_at) };
    let result = original(entity, model, c, d, e, f);
    // SAFETY: as above, at the return.
    unsafe {
        let palette: usize = load(entity + m.palette_at);
        if palette != 0 && palette != before {
            let n = usize::from(load::<u16>(entity + m.palette_count_at));
            heapfeed::written(palette, (m.palette_entry * n).min(m.most), Event::Copies);
        }
    }
    result
}

/// Places [`MORE_1021`]'s hooks, each on its own: one refused is said and
/// leaves the others in.
///
/// # Safety
/// As [`install`]'s: the image at `base` is the table's, and no title code
/// runs yet.
unsafe fn install_more(base: usize) {
    let m = &MORE_1021;
    let detours: [(&str, &Function, usize, usize); 4] = [
        ("the skinning job", &m.skinning, skinned as *const () as usize, SKINNING),
        ("per-instance records", &m.instance_records, records_written as *const () as usize, INSTANCE_RECORDS),
        ("a work item's block filled", &m.work_fill, work_filled as *const () as usize, WORK_FILL),
        ("an entity's palette set", &m.entity_palette, palette_set as *const () as usize, ENTITY_PALETTE),
    ];
    let mut placed = 0;
    for (name, f, hook, row) in detours {
        // SAFETY: by the contract.
        match unsafe { victory_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &MORE_ORIGINALS[row]) } {
            Ok(()) => placed += 1,
            Err(e) => tracing::warn!("heap events (VICTORY_HEAP_EVENTS_MORE=1): {name} at title+{:#x} not hooked: {e}", f.rva),
        }
    }
    tracing::info!(
        "heap events (VICTORY_HEAP_EVENTS_MORE=1): {placed} of {} more writers hooked; drawpacket items' buckets and entries stated at \
         their views' finish",
        detours.len()
    );
}

/// With `VICTORY_HEAP_EVENTS=1`, in the retail 1.0.2.1 image at `base`
/// (BLAKE3 `hash_hex`): detours the title's statements that a range of its
/// graphics heap is written, and tells the feed when all are in. Any
/// function whose first bytes differ refuses its detour and those after it.
///
/// # Safety
/// The image at `base` is mapped and bound, and no title thread runs yet.
pub unsafe fn install(base: usize, hash_hex: &str) {
    if !heapfeed::wanted() {
        return;
    }
    if !hash_hex.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("heap events: no table for this build ({hash_hex}); not placed");
        return;
    }
    let _ = BASE.set(base);
    let e = &TABLE_1021;
    // The enqueues and the discard first, which take what the kicks note and
    // mark; the flip before the write-back, whose marks it takes. Until the
    // feed is told the hooks are in, each placed hook only calls the function.
    let detours: [(&str, &Function, usize, usize); 17] = [
        ("the graphics queue's enqueue", &e.enqueue_lists, enqueueing_lists as *const () as usize, ENQUEUE_LISTS),
        ("the compute queues' enqueue", &e.enqueue_batch, enqueueing_batch as *const () as usize, ENQUEUE_BATCH),
        ("a batch discarded", &e.discard_batch, discarding as *const () as usize, DISCARD_BATCH),
        ("a graphics kick", &e.kick, kicking as *const () as usize, KICK),
        ("an end of phase", &e.end_phase_submit, phase_submitting as *const () as usize, END_PHASE_SUBMIT),
        ("an async compute kick", &e.kick_async, kicking_async as *const () as usize, KICK_ASYNC),
        ("the frame heaps' flip", &e.flip, flipping as *const () as usize, FLIP),
        ("the cache write-back", &e.writeback, written_back as *const () as usize, WRITEBACK),
        ("material instances made", &e.material_create, material_created as *const () as usize, MATERIAL_CREATE),
        ("a material parameter set", &e.material_set_param, material_param_set as *const () as usize, MATERIAL_SET_PARAM),
        ("a material parameter copied", &e.material_copy_param, material_param_copied as *const () as usize, MATERIAL_COPY_PARAM),
        ("a material texture index set", &e.material_set_texture, material_texture_set as *const () as usize, MATERIAL_SET_TEXTURE),
        (
            "a material's texture indices rebuilt",
            &e.material_rebuild_textures,
            material_textures_rebuilt as *const () as usize,
            MATERIAL_REBUILD_TEXTURES,
        ),
        ("a material bound", &e.material_bind, material_binding as *const () as usize, MATERIAL_BIND),
        ("a record rebuilt", &e.record_rebuild, record_rebuilt as *const () as usize, RECORD_REBUILD),
        ("a draw record built", &e.drawpacket_build, drawpacket_built as *const () as usize, DRAWPACKET_BUILD),
        ("a view's finish job", &e.view_finish, view_finished as *const () as usize, VIEW_FINISH),
    ];
    for (name, f, hook, row) in detours {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { victory_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &ORIGINALS[row]) } {
            Ok(()) => tracing::debug!("heap events: {name} hooked at title+{:#x}", f.rva),
            Err(e) => {
                tracing::warn!(
                    "heap events: {name} at title+{:#x} not hooked: {e}; the hooks after it are not placed and nothing is heard",
                    f.rva
                );
                return;
            }
        }
    }
    if heapfeed::more_wanted() {
        // SAFETY: as above.
        unsafe { install_more(base) };
    }
    heapfeed::hooked();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The instance map's hash spreads a key's bits as the title's does
    /// (a known 32-bit finaliser: these values are its outputs).
    #[test]
    fn the_instance_map_hash_is_the_32_bit_finaliser() {
        assert_eq!(map_hash(0), 0);
        assert_eq!(map_hash(1), 0x514E_28B7);
    }

    /// Every detour of the table displaces whole instructions of five bytes
    /// or more, and its RIP-relative operands lie inside them.
    #[test]
    fn the_table_displaces_five_bytes_or_more() {
        let e = &TABLE_1021;
        for f in [
            &e.writeback,
            &e.flip,
            &e.enqueue_lists,
            &e.enqueue_batch,
            &e.discard_batch,
            &e.kick,
            &e.kick_async,
            &e.end_phase_submit,
            &e.material_create,
            &e.material_set_param,
            &e.material_copy_param,
            &e.material_set_texture,
            &e.material_rebuild_textures,
            &e.material_bind,
            &e.record_rebuild,
            &e.drawpacket_build,
            &e.view_finish,
            &MORE_1021.skinning,
            &MORE_1021.instance_records,
            &MORE_1021.work_fill,
            &MORE_1021.entity_palette,
        ] {
            assert!((5..=19).contains(&f.entry.len()), "{:#x}", f.rva);
            assert!(f.rip_relative.iter().all(|&at| at + 4 <= f.entry.len()), "{:#x}", f.rva);
        }
    }
}
