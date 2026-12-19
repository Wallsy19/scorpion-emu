//! Streamed geometry on the card, one exact copy per title buffer, sent once.
//!
//! **Why.** A root view of the title's has an address and no size, so a
//! draw's vertices were read through a window of 4 MiB and 2 MiB past it
//! (`crate::shadow`'s `loose`), in the PC's memory, over the bus, and asked
//! about at every submission that reads it. On a 6 GB card that was 1,044
//! copies and 5.4 GB with none of it on the card, 4,030 windows made in 18
//! minutes, and most of some 9,000 refreshes a frame, 8,000 of which copied
//! nothing.
//!
//! **What the title says.** Three things, heard by hooks that only listen
//! (`victory_hle::pieces`; the title's functions run as they are):
//! - a buffer object is made ([`made`]): its memory, its bytes, its bind;
//! - a streamed resource is placed ([`placed`]): the bytes of its physical
//!   chunks are final from then on;
//! - a chunk goes back to the pager ([`released`]), told before it does.
//!
//! That the bytes stay as they are between the last two, and the titles'
//! functions that say so, were found by the VODKA project and the larp
//! project it grew from (GPL-3.0-or-later), whose streamed chunks and
//! pieces are the idea here. This is written anew, and smaller: the title's
//! pager and its addresses stay, nothing of the title is replaced.
//!
//! **What is done with it.** A buffer that lies in a placed chunk, and that
//! shaders do not write, gets a copy of exactly its bytes the first time a
//! draw reads it: a part of a larger buffer on the card, filled once ahead
//! of the next submission's lists. No write watch, no guard, no refresh and
//! no CPU side. With no room on the card it is a part of a buffer in the
//! PC's memory instead, still exact and still never asked about; when there
//! is room again it is let go and made on the card at its next use.
//!
//! **Who reads it.** Only what looks an address up at every list: root
//! shader resource views, vertex and index buffers (`crate::draw`). Not the
//! title's descriptors: a host slot made for one stays until the title
//! writes the slot again, and could show the part of the buffer after
//! another piece had taken it.
//!
//! A piece goes when its chunk does, or when nothing read it for a while.
//! Its range is free again once the submissions of then have finished
//! (`crate::host::retire`).
//!
//! Off unless `VICTORY_PIECES=1`. `VICTORY_PIECES_MB` is the most on the
//! card (by default an eighth of its budget, 256 to 1536).
//! `VICTORY_PIECES_CHECK=1` sums a piece's bytes when it is made and again
//! when its chunk is released: a difference is a write nobody told of.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// The pager's two windows as the title's globals hold them at a call: the
/// same memory, at `cpu` for the title's code and at `gpu` for the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Windows {
    pub cpu: u64,
    pub size: u64,
    pub gpu: u64,
}

impl Windows {
    /// The address the GPU is given for title address `at`, if it lies in
    /// either window.
    pub(crate) fn bound(&self, at: u64) -> Option<u64> {
        let within = |base: u64| at.checked_sub(base).filter(|&off| off < self.size);
        within(self.cpu).map(|off| self.gpu + off).or_else(|| within(self.gpu).map(|_| at))
    }
}

/// The bind flag of a buffer shaders write.
const UNORDERED: u16 = 0x80;

/// `VICTORY_PIECES=1` (off by default). Asked by `victory_hle` before it
/// places the hooks.
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PIECES").is_some_and(|v| v == "1"))
}

fn checked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PIECES_CHECK").is_some_and(|v| v == "1"))
}

static HOOKED: AtomicBool = AtomicBool::new(false);

/// Every hook is in: what the title says will come.
pub fn hooked() {
    HOOKED.store(true, Ordering::Release);
    tracing::info!(
        check = checked(),
        "streamed geometry (VICTORY_PIECES=1): the title's buffers in placed chunks get one exact copy each on the card, sent once"
    );
}

/// Whether what the title says is heard (a hook has something to tell).
pub fn on() -> bool {
    HOOKED.load(Ordering::Relaxed)
}

/// What an address was looked up for and is not a piece yet, or why it
/// never is.
#[derive(Debug, PartialEq, Eq)]
enum Look<T> {
    Held(T),
    /// The buffer's range, all of it in its placed chunk.
    Make(u64, u64),
    /// Not in a placed chunk.
    NoChunk,
    /// In one, in no buffer the title made there.
    NoBuffer,
    /// In a buffer shaders write.
    Written,
}

/// What the title said, and the pieces made, by address (the GPU's). Ranges
/// of one kind never overlap.
struct Known<T> {
    /// Buffers: start → end, whether shaders write it. Buffers over the
    /// same bytes are one.
    buffers: BTreeMap<u64, (u64, bool)>,
    /// Placed chunks: start → end.
    chunks: BTreeMap<u64, u64>,
    pieces: BTreeMap<u64, (u64, T)>,
}

/// The keys of `map`'s ranges that meet `[from, to)`.
pub(crate) fn meeting<V>(map: &BTreeMap<u64, V>, from: u64, to: u64, end: impl Fn(&V) -> u64) -> Vec<u64> {
    let mut keys: Vec<u64> = map.range(from..to.max(from)).map(|(&key, _)| key).collect();
    // (Ranges do not overlap: only the last one that begins below can reach in.)
    if let Some((&key, v)) = map.range(..from).next_back()
        && end(v) > from
    {
        keys.push(key);
    }
    keys
}

/// The range of `map` that holds `at`.
fn holding<V>(map: &BTreeMap<u64, V>, at: u64, end: impl Fn(&V) -> u64) -> Option<(u64, &V)> {
    map.range(..=at).next_back().filter(|(_, v)| end(v) > at).map(|(&start, v)| (start, v))
}

impl<T: Clone> Known<T> {
    const fn new() -> Known<T> {
        Known { buffers: BTreeMap::new(), chunks: BTreeMap::new(), pieces: BTreeMap::new() }
    }

    /// The pieces that meet `[from, to)`, taken out.
    fn take(&mut self, from: u64, to: u64) -> Vec<T> {
        let keys = meeting(&self.pieces, from, to, |p| p.0);
        keys.iter().filter_map(|key| self.pieces.remove(key)).map(|(_, piece)| piece).collect()
    }

    /// A buffer is made at `[from, to)`. Pieces of a shorter range there go.
    fn made(&mut self, from: u64, to: u64, written: bool) -> Vec<T> {
        if from >= to {
            return Vec::new();
        }
        let met = meeting(&self.buffers, from, to, |b| b.0);
        if let [key] = met[..]
            && let Some(&(end, was)) = self.buffers.get(&key)
            && key <= from
            && end >= to
            && (was || !written)
        {
            // (Nearly all that meet: the same buffer again, or one inside.)
            return Vec::new();
        }
        let (mut start, mut end, mut written) = (from, to, written);
        for key in met {
            if let Some((e, w)) = self.buffers.remove(&key) {
                start = start.min(key);
                end = end.max(e);
                written |= w;
            }
        }
        self.buffers.insert(start, (end, written));
        self.take(start, end)
    }

    /// A chunk is placed at `[from, to)`: its bytes are new, and final.
    fn placed(&mut self, from: u64, to: u64) -> Vec<T> {
        if from >= to {
            return Vec::new();
        }
        for key in meeting(&self.chunks, from, to, |&end| end) {
            self.chunks.remove(&key);
        }
        self.chunks.insert(from, to);
        self.take(from, to)
    }

    /// `[from, to)` goes back to the pager: what was known there is not any
    /// more.
    fn released(&mut self, from: u64, to: u64) -> Vec<T> {
        for key in meeting(&self.chunks, from, to, |&end| end) {
            self.chunks.remove(&key);
        }
        for key in meeting(&self.buffers, from, to, |b| b.0) {
            self.buffers.remove(&key);
        }
        self.take(from, to)
    }

    fn look(&self, at: u64) -> Look<T> {
        if let Some((_, (_, piece))) = holding(&self.pieces, at, |p| p.0) {
            return Look::Held(piece.clone());
        }
        let Some((chunk, &chunk_end)) = holding(&self.chunks, at, |&end| end) else {
            return Look::NoChunk;
        };
        match holding(&self.buffers, at, |b| b.0) {
            None => Look::NoBuffer,
            Some((_, (_, true))) => Look::Written,
            // (A buffer an earlier tenant of the memory left behind may
            // reach out of the chunk.)
            Some((start, &(end, false))) => Look::Make(start.max(chunk), end.min(chunk_end)),
        }
    }
}

static KNOWN: RwLock<Known<Arc<Piece>>> = RwLock::new(Known::new());

/// The window the GPU reads, for a quick no: start, end.
static SPAN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn note_window(windows: Windows) {
    if SPAN[0].load(Ordering::Relaxed) != windows.gpu || SPAN[1].load(Ordering::Relaxed) != windows.gpu + windows.size {
        SPAN[0].store(windows.gpu, Ordering::Relaxed);
        SPAN[1].store(windows.gpu + windows.size, Ordering::Relaxed);
        tracing::info!(
            cpu = format_args!("{:#x}", windows.cpu),
            gpu = format_args!("{:#x}", windows.gpu),
            size = format_args!("{:#x}", windows.size),
            "streamed geometry: the pager's windows"
        );
    }
}

/// Told since the start: buffers made, chunks placed, chunks released.
static TOLD: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Pieces taken out of the table go once what may still read them has run.
fn let_go(gone: Vec<Arc<Piece>>) {
    if gone.is_empty() {
        return;
    }
    for piece in &gone {
        piece.gone.store(true, Ordering::Release);
    }
    // What lists remember of an address is of before.
    crate::shadow::changed();
    for piece in gone {
        crate::host::retire(piece);
    }
}

/// The title made a buffer object over `len` bytes at `memory`, with `bind`.
pub fn made(windows: Windows, memory: u64, len: u64, bind: u16) {
    let Some(from) = windows.bound(memory) else {
        return;
    };
    if len == 0 {
        return;
    }
    note_window(windows);
    TOLD[0].fetch_add(1, Ordering::Relaxed);
    let gone = KNOWN.write().unwrap_or_else(|e| e.into_inner()).made(from, from + len, bind & UNORDERED != 0);
    let_go(gone);
}

/// The title placed a resource whose physical chunks are `chunks` (address,
/// bytes): their bytes are final until they are released.
pub fn placed(windows: Windows, chunks: impl Iterator<Item = (u64, u64)>) {
    note_window(windows);
    let mut gone = Vec::new();
    {
        let mut known = KNOWN.write().unwrap_or_else(|e| e.into_inner());
        for (at, len) in chunks {
            if let Some(from) = windows.bound(at)
                && len != 0
            {
                TOLD[1].fetch_add(1, Ordering::Relaxed);
                gone.extend(known.placed(from, from + len));
            }
        }
    }
    let_go(gone);
}

/// The title is about to give `len` bytes at `at` back to the pager.
pub fn released(windows: Windows, at: u64, len: u64) {
    let Some(from) = windows.bound(at) else {
        return;
    };
    TOLD[2].fetch_add(1, Ordering::Relaxed);
    let gone = KNOWN.write().unwrap_or_else(|e| e.into_inner()).released(from, from + len.max(1));
    if checked() {
        for piece in &gone {
            piece.check();
        }
    }
    let_go(gone);
}

/// A buffer's exact copy.
pub(crate) struct Piece {
    /// The GPU address the title gives, and the bytes.
    start: u64,
    len: u64,
    /// The host buffer it is a part of, and where it begins there.
    pub(crate) buffer: ID3D12Resource,
    pub(crate) offset: u64,
    gpu: u64,
    /// Its slab, and the range taken there.
    slab: usize,
    taken: (u64, u64),
    on_card: bool,
    /// When a draw last read it (`crate::host::moment`).
    used: AtomicU64,
    gone: AtomicBool,
    /// With `VICTORY_PIECES_CHECK=1`: the sum of its bytes.
    sum: u64,
}

impl Piece {
    /// The host address of title address `at`, which lies in it.
    pub(crate) fn gpu(&self, at: u64) -> u64 {
        self.gpu + (at - self.start)
    }

    /// The offset of title address `at` in [`Piece::buffer`].
    pub(crate) fn offset_of(&self, at: u64) -> u64 {
        self.offset + (at - self.start)
    }

    /// Bytes from title address `at` to its end.
    pub(crate) fn left(&self, at: u64) -> u64 {
        (self.start + self.len).saturating_sub(at)
    }

    /// Whether the title gave its memory back since.
    pub(crate) fn gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    fn check(&self) {
        let mut bytes = vec![0u8; self.len as usize];
        crate::host::copy_mapped(bytes.as_mut_ptr(), self.start as *const u8, bytes.len(), false);
        CHECKED[0].fetch_add(1, Ordering::Relaxed);
        if sum_of(&bytes) != self.sum {
            let n = CHECKED[1].fetch_add(1, Ordering::Relaxed);
            if n < 32 {
                tracing::warn!(
                    start = format_args!("{:#x}", self.start),
                    len = self.len,
                    "a piece's bytes in title memory changed after its chunk was placed: a write nothing told of"
                );
            }
        }
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        give_back(self.slab, self.taken, self.on_card);
    }
}

/// Pieces checked at their release, and those whose bytes had changed.
static CHECKED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A sum of `bytes` that a changed byte or two changed places alter.
fn sum_of(bytes: &[u8]) -> u64 {
    let mix = |sum: u64, word: u64| (sum ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    let (words, rest) = bytes.as_chunks::<8>();
    let sum = words.iter().fold(bytes.len() as u64, |sum, word| mix(sum, u64::from_le_bytes(*word)));
    rest.iter().fold(sum, |sum, &byte| mix(sum, u64::from(byte) | 0x100))
}

/// Pieces begin as far into this many bytes as their title memory does, so
/// that every alignment the title's address has, the host's has.
const GRAIN: u64 = 256;

/// The range of grains that holds `[start, start + len)`: its first byte and
/// its bytes.
fn grains(start: u64, len: u64) -> (u64, u64) {
    let from = start & !(GRAIN - 1);
    (from, (start + len).next_multiple_of(GRAIN) - from)
}

/// The free ranges of a buffer (start → bytes), first fit.
struct Space {
    free: BTreeMap<u64, u64>,
    size: u64,
}

impl Space {
    fn new(size: u64) -> Space {
        Space { free: BTreeMap::from([(0, size)]), size }
    }

    fn take(&mut self, len: u64) -> Option<u64> {
        let (&at, &room) = self.free.iter().find(|&(_, &room)| room >= len)?;
        self.free.remove(&at);
        if room > len {
            self.free.insert(at + len, room - len);
        }
        Some(at)
    }

    fn give(&mut self, at: u64, len: u64) {
        let (mut from, mut to) = (at, at + len);
        if let Some((&before, &room)) = self.free.range(..at).next_back()
            && before + room == at
        {
            self.free.remove(&before);
            from = before;
        }
        if let Some(room) = self.free.remove(&to) {
            to += room;
        }
        self.free.insert(from, to - from);
    }

    fn empty(&self) -> bool {
        self.free.get(&0) == Some(&self.size)
    }
}

/// A host buffer pieces are parts of.
struct Slab {
    buffer: ID3D12Resource,
    gpu: u64,
    /// The mapping of one in the PC's memory.
    data: Option<usize>,
    space: Space,
}

static SLABS: Mutex<Vec<Option<Slab>>> = Mutex::new(Vec::new());

/// Bytes of the slabs alive, and of the pieces in them: on the card, then in
/// the PC's memory.
static SLAB_BYTES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static PIECE_BYTES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static PIECES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

const fn side(on_card: bool) -> usize {
    if on_card { 0 } else { 1 }
}

/// The bytes a new slab is asked for, the largest first: one of a texture
/// block's free ranges may be too narrow for the first.
const SLAB_SIZES: [u64; 4] = [16 << 20, 8 << 20, 4 << 20, 2 << 20];

fn give_back(slab: usize, (at, len): (u64, u64), on_card: bool) {
    let i = side(on_card);
    PIECE_BYTES[i].fetch_sub(len, Ordering::Relaxed);
    PIECES[i].fetch_sub(1, Ordering::Relaxed);
    let gone = {
        let mut slabs = SLABS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(Some(held)) = slabs.get_mut(slab) else {
            return;
        };
        held.space.give(at, len);
        // An empty one goes: on the card its room is the textures' again.
        let empty = held.space.empty();
        if empty { slabs[slab].take() } else { None }
    };
    if let Some(slab) = gone {
        SLAB_BYTES[i].fetch_sub(slab.space.size, Ordering::Relaxed);
        crate::host::retire(slab.buffer);
    }
}

/// The most bytes of slabs on the card.
fn most() -> u64 {
    static MOST: OnceLock<u64> = OnceLock::new();
    *MOST.get_or_init(|| {
        let asked = std::env::var("VICTORY_PIECES_MB").ok().and_then(|v| v.trim().parse::<u64>().ok());
        let budget = || crate::host::host().and_then(|h| h.video_memory()).map_or(0, |[budget, ..]| budget);
        asked.unwrap_or_else(|| default_mb(budget())) << 20
    })
}

/// The default of [`most`] in MiB for a card of `budget` bytes.
fn default_mb(budget: u64) -> u64 {
    ((budget >> 20) / 8).clamp(256, 1536)
}

/// Pieces refused the card since the start for want of room, and when the
/// card is asked for a slab again (`crate::host::now_ms`): a refusal costs a
/// look through the pool and a question to the system.
static REFUSED: AtomicU64 = AtomicU64::new(0);
static ASK_AGAIN: AtomicU64 = AtomicU64::new(0);
const ASK_AGAIN_MS: u64 = 250;

/// `len` bytes of a slab: its index, where in it, the buffer, its address
/// and its mapping.
struct Part {
    slab: usize,
    at: u64,
    buffer: ID3D12Resource,
    gpu: u64,
    data: Option<usize>,
}

/// A part of a slab that is there already.
fn part_of_held(slabs: &mut [Option<Slab>], len: u64, on_card: bool) -> Option<Part> {
    slabs.iter_mut().enumerate().find_map(|(i, slab)| {
        let slab = slab.as_mut().filter(|s| s.data.is_none() == on_card)?;
        let at = slab.space.take(len)?;
        Some(Part { slab: i, at, buffer: slab.buffer.clone(), gpu: slab.gpu, data: slab.data })
    })
}

fn part(len: u64, on_card: bool) -> Option<Part> {
    let mut slabs = SLABS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(part) = part_of_held(&mut slabs, len, on_card) {
        return Some(part);
    }
    let i = side(on_card);
    let (buffer, data, size) = if on_card { card_slab(len)? } else { pc_slab(len)? };
    SLAB_BYTES[i].fetch_add(size, Ordering::Relaxed);
    crate::host::name(&buffer, || format!("streamed geometry, {size:#x} bytes"));
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    let slab = Slab { buffer, gpu, data, space: Space::new(size) };
    match slabs.iter_mut().find(|s| s.is_none()) {
        Some(free) => *free = Some(slab),
        None => slabs.push(Some(slab)),
    }
    part_of_held(&mut slabs, len, on_card)
}

/// Whether the card is past its budget by more than comes and goes.
fn card_far_over() -> bool {
    crate::host::host()
        .and_then(|host| host.video_memory())
        .is_some_and(|[budget, used, ..]| crate::resource::far_over_budget(budget, used))
}

/// A new slab on the card that holds `len` bytes: from the free ranges of the
/// texture blocks, which take no new memory of the card, else a buffer of its
/// own while the card has room for it.
fn card_slab(len: u64) -> Option<(ID3D12Resource, Option<usize>, u64)> {
    let now = crate::host::now_ms();
    if now < ASK_AGAIN.load(Ordering::Relaxed) {
        return None;
    }
    // (What sends the bytes up is the card copies' sync.)
    let host = crate::host::host().filter(|host| crate::shadow::cards() && host.card_ready())?;
    // Nor of the textures' free ranges while the card is far over its budget: textures that find
    // none take new blocks (drive of 2026-12-15: 440 MB of slabs, the card 760 MB over).
    if card_far_over() {
        ASK_AGAIN.store(now + ASK_AGAIN_MS, Ordering::Relaxed);
        return None;
    }
    let held = SLAB_BYTES[0].load(Ordering::Relaxed);
    let sizes = || {
        let wide = len.next_multiple_of(0x1_0000);
        SLAB_SIZES.into_iter().filter(move |&size| size > wide).chain([wide]).filter(move |size| held + size <= most())
    };
    for size in sizes() {
        if let Some(buffer) = crate::pool::buffer_in_holes(&host.device, size) {
            return Some((buffer, None, size));
        }
    }
    if let Some([budget, used, ..]) = host.video_memory() {
        for size in sizes() {
            if crate::resource::card_copy_fits(budget, used, size)
                && let Some(buffer) = host.uav_buffer_now(size)
            {
                return Some((buffer, None, size));
            }
        }
    }
    ASK_AGAIN.store(now + ASK_AGAIN_MS, Ordering::Relaxed);
    None
}

fn pc_slab(len: u64) -> Option<(ID3D12Resource, Option<usize>, u64)> {
    let size = len.next_multiple_of(0x1_0000).max(SLAB_SIZES[1]);
    let (buffer, data) = crate::host::host()?.shared_buffer_own(size)?;
    Some((buffer, Some(data as usize), size))
}

/// Upload memory a piece's bytes wait in: a part of the staging pool's, or a
/// buffer of its own.
enum Source {
    Pooled(#[allow(dead_code)] crate::pool::StagingPiece, ID3D12Resource, u64),
    Own(ID3D12Resource),
}

/// Bytes on their way to a piece on the card: kept until the submission that
/// sends them has run.
pub(crate) struct Upload {
    to: ID3D12Resource,
    at: u64,
    len: u64,
    from: Source,
}

impl Upload {
    pub(crate) fn target(&self) -> &ID3D12Resource {
        &self.to
    }

    /// Puts the copy into `list`.
    ///
    /// # Safety
    /// `list` is open, and what it copies from is kept until it has run.
    pub(crate) unsafe fn record(&self, list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList) {
        let (from, at) = match &self.from {
            Source::Pooled(_, buffer, at) => (buffer, *at),
            Source::Own(buffer) => (buffer, 0),
        };
        // SAFETY: both ranges lie in their live buffers; the caller's promise.
        unsafe { list.CopyBufferRegion(&self.to, self.at, from, at, self.len) };
    }
}

/// Uploads no submission has taken yet.
static WAITING: Mutex<Vec<Upload>> = Mutex::new(Vec::new());
static WAIT: AtomicBool = AtomicBool::new(false);

/// Sent since the start: pieces and bytes.
static SENT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Whether a submission has any to send.
pub(crate) fn any_waiting() -> bool {
    WAIT.load(Ordering::Acquire)
}

/// What a submission has to send up ahead of its lists.
pub(crate) fn waiting() -> Vec<Upload> {
    if !WAIT.load(Ordering::Acquire) {
        return Vec::new();
    }
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    WAIT.store(false, Ordering::Release);
    std::mem::take(&mut *waiting)
}

fn send(upload: Upload) {
    SENT[0].fetch_add(1, Ordering::Relaxed);
    SENT[1].fetch_add(upload.len, Ordering::Relaxed);
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    waiting.push(upload);
    WAIT.store(true, Ordering::Release);
}

/// Upload memory for `len` bytes, and its mapping.
fn upload_memory(len: u64) -> Option<(Source, *mut u8)> {
    let host = crate::host::host()?;
    if let Some((piece, buffer, at, data)) = crate::pool::staging(host, len) {
        return Some((Source::Pooled(piece, buffer, at), data));
    }
    let (buffer, data) = host.upload_buffer(len)?;
    Some((Source::Own(buffer), data))
}

/// Makes the piece of `[start, end)` of title memory, its bytes taken now: on
/// the card they are there once the next submission has begun.
fn make(start: u64, end: u64) -> Option<Arc<Piece>> {
    let (piece, upload) = make_unsent(start, end)?;
    if let Some(upload) = upload {
        send(upload);
    }
    Some(Arc::new(piece))
}

/// [`make`], with what is still to be sent.
fn make_unsent(start: u64, end: u64) -> Option<(Piece, Option<Upload>)> {
    let len = end.checked_sub(start).filter(|&len| len > 0)?;
    let (from, room) = grains(start, len);
    let skew = start - from;
    let on_card = part(room, true).and_then(|part| match upload_memory(len) {
        Some(memory) => Some((part, Some(memory))),
        None => {
            give_unused(&part, room);
            None
        }
    });
    if on_card.is_none() {
        REFUSED.fetch_add(1, Ordering::Relaxed);
    }
    let (part, memory) = on_card.or_else(|| part_in_pc(room))?;
    let to = match (&memory, part.data) {
        (Some((_, data)), _) => *data,
        // SAFETY: inside the slab's mapping: the part's range is ours.
        (None, Some(data)) => unsafe { (data as *mut u8).add((part.at + skew) as usize) },
        (None, None) => return None,
    };
    crate::host::copy_mapped(to, start as *const u8, len as usize, false);
    let sum = if checked() {
        let mut bytes = vec![0u8; len as usize];
        crate::host::copy_mapped(bytes.as_mut_ptr(), start as *const u8, bytes.len(), false);
        sum_of(&bytes)
    } else {
        0
    };
    let upload = memory.map(|(from, _)| Upload { to: part.buffer.clone(), at: part.at + skew, len, from });
    let on_card = upload.is_some();
    let i = side(on_card);
    PIECE_BYTES[i].fetch_add(room, Ordering::Relaxed);
    PIECES[i].fetch_add(1, Ordering::Relaxed);
    let piece = Piece {
        start,
        len,
        offset: part.at + skew,
        gpu: part.gpu + part.at + skew,
        buffer: part.buffer,
        slab: part.slab,
        taken: (part.at, room),
        on_card,
        used: AtomicU64::new(crate::host::moment()),
        gone: AtomicBool::new(false),
        sum,
    };
    Some((piece, upload))
}

fn part_in_pc(room: u64) -> Option<(Part, Option<(Source, *mut u8)>)> {
    part(room, false).map(|part| (part, None))
}

/// A part nothing was put in goes back.
fn give_unused(part: &Part, len: u64) {
    if let Some(Some(slab)) = SLABS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(part.slab) {
        slab.space.give(part.at, len);
    }
}

/// Asks since the last line: answered with a piece, then not, by why: outside
/// the pager's window, in no placed chunk, in no buffer, in a buffer shaders
/// write, no memory; and with a piece that ends before what was asked for.
static ASKS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

/// [`find`], for what names its bytes: only a piece that holds all `len`.
/// Whether the title's buffer views are counted against what is known here
/// (`VICTORY_PIECES_VIEWS=count`, with `VICTORY_PIECES=1`): how many a piece
/// could show instead of a window of title memory. Only counts; nothing is
/// shown through a piece.
pub(crate) fn count_views() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PIECES_VIEWS").is_some_and(|v| v == "count"))
}

/// Since the last line ([`count_views`]): views asked about and their bytes,
/// those whole in a piece or in a buffer that can be one and their bytes,
/// then the others: outside the pager's window, in no placed chunk, in no
/// buffer, in a buffer shaders write, longer than its buffer.
static VIEWS: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

/// Counts a buffer view of the title's over `[at, at + len)` ([`count_views`]).
/// Only looks: no piece is made.
pub(crate) fn note_view(at: u64, len: u64) {
    if !HOOKED.load(Ordering::Relaxed) || len == 0 {
        return;
    }
    VIEWS[0].fetch_add(1, Ordering::Relaxed);
    VIEWS[1].fetch_add(len, Ordering::Relaxed);
    if at < SPAN[0].load(Ordering::Relaxed) || at >= SPAN[1].load(Ordering::Relaxed) {
        VIEWS[4].fetch_add(1, Ordering::Relaxed);
        return;
    }
    let look = KNOWN.read().unwrap_or_else(|e| e.into_inner()).look(at);
    let whole = match look {
        Look::Held(piece) => piece.left(at) >= len,
        Look::Make(_, end) => at + len <= end,
        other => {
            let why = match other {
                Look::NoChunk => 5,
                Look::NoBuffer => 6,
                _ => 7,
            };
            VIEWS[why].fetch_add(1, Ordering::Relaxed);
            return;
        }
    };
    if whole {
        VIEWS[2].fetch_add(1, Ordering::Relaxed);
        VIEWS[3].fetch_add(len, Ordering::Relaxed);
    } else {
        VIEWS[8].fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn find_whole(at: u64, len: u64) -> Option<Arc<Piece>> {
    let piece = find(at)?;
    if piece.left(at) >= len {
        return Some(piece);
    }
    ASKS[6].fetch_add(1, Ordering::Relaxed);
    None
}

/// The piece that holds title address `at`, made if it is not there. `None`
/// where nothing is known to be final: the caller reads its window as before.
pub(crate) fn find(at: u64) -> Option<Arc<Piece>> {
    if !HOOKED.load(Ordering::Relaxed) {
        return None;
    }
    if at < SPAN[0].load(Ordering::Relaxed) || at >= SPAN[1].load(Ordering::Relaxed) {
        ASKS[1].fetch_add(1, Ordering::Relaxed);
        return None;
    }
    let held = |piece: Arc<Piece>| {
        ASKS[0].fetch_add(1, Ordering::Relaxed);
        // (Read first: the line is shared by all recording threads.)
        let now = crate::host::moment();
        if piece.used.load(Ordering::Relaxed) != now {
            piece.used.store(now, Ordering::Relaxed);
        }
        Some(piece)
    };
    let not = |why: usize| {
        ASKS[why].fetch_add(1, Ordering::Relaxed);
        None
    };
    let look = KNOWN.read().unwrap_or_else(|e| e.into_inner()).look(at);
    match look {
        Look::Held(piece) => return held(piece),
        Look::NoChunk => return not(2),
        Look::NoBuffer => return not(3),
        Look::Written => return not(4),
        Look::Make(..) => {}
    }
    // Made under the lock: a release waits for it, so the title memory it
    // reads stays the title's buffer until its bytes are taken.
    let mut known = KNOWN.write().unwrap_or_else(|e| e.into_inner());
    match known.look(at) {
        Look::Held(piece) => {
            drop(known);
            held(piece)
        }
        Look::Make(start, end) => match make(start, end) {
            Some(piece) => {
                known.pieces.insert(start, (end, piece.clone()));
                drop(known);
                held(piece)
            }
            None => not(5),
        },
        Look::NoChunk => not(2),
        Look::NoBuffer => not(3),
        Look::Written => not(4),
    }
}

/// A piece nothing read for this long goes; with pieces refused the card for
/// want of room since the last sweep, or the card far over its budget, after
/// the shorter time.
const IDLE_MS: u64 = 60_000;
const IDLE_SHORT_MS: u64 = 15_000;
/// The most bytes in the PC's memory let go at a sweep to be made again on
/// the card.
const MOVE_AT_ONCE: u64 = 64 << 20;

/// Lets go of idle pieces, and of some in the PC's memory once the card has
/// room for them. Returns how many of each.
fn sweep() -> [u64; 2] {
    static REFUSED_BEFORE: AtomicU64 = AtomicU64::new(0);
    let refused = REFUSED.load(Ordering::Relaxed);
    let short = REFUSED_BEFORE.swap(refused, Ordering::Relaxed) != refused || card_far_over();
    let idle_ms = if short { IDLE_SHORT_MS } else { IDLE_MS };
    let mut room = if short { 0 } else { MOVE_AT_ONCE.min(most().saturating_sub(SLAB_BYTES[0].load(Ordering::Relaxed))) };
    let mut counts = [0u64; 2];
    let mut gone = Vec::new();
    {
        let mut known = KNOWN.write().unwrap_or_else(|e| e.into_inner());
        known.pieces.retain(|_, (_, piece)| {
            if crate::host::long_ago(piece.used.load(Ordering::Relaxed), idle_ms, 30) {
                counts[0] += 1;
            } else if !piece.on_card && piece.taken.1 <= room {
                room -= piece.taken.1;
                counts[1] += 1;
            } else {
                return true;
            }
            gone.push(piece.clone());
            false
        });
    }
    let_go(gone);
    counts
}

/// Every 5 seconds: the sweep, and the line that says what is held, who
/// asked and what was not answered.
pub(crate) fn line() {
    if !HOOKED.load(Ordering::Relaxed) {
        return;
    }
    static SWEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    for (total, n) in SWEPT.iter().zip(sweep()) {
        total.fetch_add(n, Ordering::Relaxed);
    }
    let (buffers, chunks, chunk_bytes) = {
        let known = KNOWN.read().unwrap_or_else(|e| e.into_inner());
        (known.buffers.len(), known.chunks.len(), known.chunks.iter().map(|(a, b)| b - a).sum::<u64>())
    };
    let n = |a: &AtomicU64| a.load(Ordering::Relaxed);
    let mb = |a: &AtomicU64| a.load(Ordering::Relaxed) >> 20;
    let asks: [u64; 7] = std::array::from_fn(|i| ASKS[i].swap(0, Ordering::Relaxed));
    tracing::info!(
        "streamed geometry (VICTORY_PIECES): on the card {} pieces {} MB in slabs of {} MB (at most {} MB), in the PC's memory {} pieces {} MB \
         in {} MB; {buffers} buffers and {chunks} placed chunks ({} MB) known; since the start: {} buffers made, {} chunks placed, {} released, \
         {} pieces sent ({} MB), {} refused the card for room, {} let go idle, {} moved from the PC's memory; asks since the last line: {} \
         answered, {} outside the pager's window, {} in no placed chunk, {} in no buffer, {} in a buffer shaders write, {} without memory, {} past the piece's end; \
         checked at release (VICTORY_PIECES_CHECK={}): {}, {} of them changed (expected 0)",
        n(&PIECES[0]),
        mb(&PIECE_BYTES[0]),
        mb(&SLAB_BYTES[0]),
        most() >> 20,
        n(&PIECES[1]),
        mb(&PIECE_BYTES[1]),
        mb(&SLAB_BYTES[1]),
        chunk_bytes >> 20,
        n(&TOLD[0]),
        n(&TOLD[1]),
        n(&TOLD[2]),
        n(&SENT[0]),
        mb(&SENT[1]),
        n(&REFUSED),
        n(&SWEPT[0]),
        n(&SWEPT[1]),
        asks[0],
        asks[1],
        asks[2],
        asks[3],
        asks[4],
        asks[5],
        asks[6],
        u8::from(checked()),
        n(&CHECKED[0]),
        n(&CHECKED[1]),
    );
    if count_views() {
        let v: [u64; 9] = std::array::from_fn(|i| VIEWS[i].swap(0, Ordering::Relaxed));
        tracing::info!(
            "the title's buffer views (VICTORY_PIECES_VIEWS=count) since the last line: {} views {} MB; whole in streamed geometry a piece \
             could show: {} views {} MB; the others: {} outside the pager's window, {} in no placed chunk, {} in no buffer, {} in a buffer \
             shaders write, {} longer than their buffer",
            v[0],
            v[1] >> 20,
            v[2],
            v[3] >> 20,
            v[4],
            v[5],
            v[6],
            v[7],
            v[8],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: Windows = Windows { cpu: 0x10_0000, size: 0x1_0000, gpu: 0x50_0000 };

    #[test]
    fn an_address_in_either_window_is_the_gpus() {
        assert_eq!(W.bound(0x10_0000), Some(0x50_0000));
        assert_eq!(W.bound(0x10_FFFF), Some(0x50_FFFF));
        assert_eq!(W.bound(0x11_0000), None);
        assert_eq!(W.bound(0x50_0010), Some(0x50_0010));
        assert_eq!(W.bound(0x4F_FFFF), None);
        // One window for both, as with the title's pager unaliased.
        let one = Windows { gpu: W.cpu, ..W };
        assert_eq!(one.bound(0x10_0010), Some(0x10_0010));
    }

    fn known() -> Known<u32> {
        Known::new()
    }

    /// Nothing is final before its chunk is placed, nor after its release.
    #[test]
    fn a_buffer_is_a_piece_only_while_its_chunk_is_placed() {
        let mut k = known();
        assert!(k.made(0x1100, 0x1900, false).is_empty());
        assert_eq!(k.look(0x1100), Look::NoChunk);
        assert!(k.placed(0x1000, 0x3000).is_empty());
        assert_eq!(k.look(0x1100), Look::Make(0x1100, 0x1900));
        assert_eq!(k.look(0x18FF), Look::Make(0x1100, 0x1900));
        assert_eq!(k.look(0x1900), Look::NoBuffer);
        assert_eq!(k.look(0x3000), Look::NoChunk);
        k.pieces.insert(0x1100, (0x1900, 7));
        assert_eq!(k.look(0x1200), Look::Held(7));
        assert_eq!(k.released(0x1000, 0x3000), vec![7]);
        assert_eq!(k.look(0x1200), Look::NoChunk);
        // The memory's next tenant is not taken for the last one.
        k.placed(0x1000, 0x3000);
        assert_eq!(k.look(0x1200), Look::NoBuffer);
    }

    /// New bytes in the same place: the piece of the old ones goes.
    #[test]
    fn placing_again_lets_the_old_piece_go() {
        let mut k = known();
        k.made(0x1000, 0x1800, false);
        k.placed(0x1000, 0x2000);
        k.pieces.insert(0x1000, (0x1800, 1));
        k.made(0x1000, 0x1800, false);
        assert_eq!(k.look(0x1000), Look::Held(1));
        assert_eq!(k.placed(0x1000, 0x2000), vec![1]);
        assert_eq!(k.look(0x1000), Look::Make(0x1000, 0x1800));
    }

    /// Buffers over the same bytes are one; a shorter piece of it goes, and a
    /// part shaders write makes none of it a piece.
    #[test]
    fn buffers_over_the_same_bytes_are_one() {
        let mut k = known();
        k.placed(0x1000, 0x4000);
        k.made(0x1000, 0x1800, false);
        k.pieces.insert(0x1000, (0x1800, 1));
        // Inside it: nothing changes.
        assert!(k.made(0x1200, 0x1400, false).is_empty());
        assert_eq!(k.look(0x1300), Look::Held(1));
        // Past its end: the union, and the short piece goes.
        assert_eq!(k.made(0x1400, 0x2000, false), vec![1]);
        assert_eq!(k.look(0x1000), Look::Make(0x1000, 0x2000));
        // One that only touches stays apart.
        k.made(0x2000, 0x2100, false);
        assert_eq!(k.look(0x2000), Look::Make(0x2000, 0x2100));
        assert_eq!(k.look(0x1FFF), Look::Make(0x1000, 0x2000));
        k.made(0x1800, 0x1900, true);
        assert_eq!(k.look(0x1000), Look::Written);
        assert_eq!(k.look(0x2000), Look::Make(0x2000, 0x2100));
    }

    /// What an earlier tenant left reaches no further than the chunk.
    #[test]
    fn a_piece_stays_inside_its_chunk() {
        let mut k = known();
        k.made(0x0F00, 0x2200, false);
        k.placed(0x1000, 0x2000);
        assert_eq!(k.look(0x1800), Look::Make(0x1000, 0x2000));
        assert_eq!(k.look(0x0F80), Look::NoChunk);
    }

    /// A release of one small block ends every chunk in it, and only those.
    #[test]
    fn a_release_ends_the_chunks_it_meets() {
        let mut k = known();
        for i in 0..4u64 {
            let at = 0x1000 + i * 0x400;
            k.made(at, at + 0x100, false);
            k.placed(at, at + 0x400);
            k.pieces.insert(at, (at + 0x100, i as u32));
        }
        k.made(0x2000, 0x2100, false);
        k.placed(0x2000, 0x3000);
        let mut gone = k.released(0x1400, 0x2000);
        gone.sort_unstable();
        assert_eq!(gone, vec![1, 2, 3]);
        assert_eq!(k.look(0x1000), Look::Held(0));
        assert_eq!(k.look(0x1400), Look::NoChunk);
        assert_eq!(k.look(0x2000), Look::Make(0x2000, 0x2100));
        // A release from inside a chunk ends it whole.
        assert_eq!(k.released(0x1010, 0x1011), vec![0]);
        assert_eq!(k.look(0x1000), Look::NoChunk);
    }

    #[test]
    fn a_piece_keeps_the_alignment_of_its_memory() {
        assert_eq!(grains(0x1000, 0x100), (0x1000, 0x100));
        assert_eq!(grains(0x1010, 0x100), (0x1000, 0x200));
        assert_eq!(grains(0x10F0, 0x10), (0x1000, 0x100));
        assert_eq!(grains(0x10F0, 0x11), (0x1000, 0x200));
    }

    /// Ranges given back join again, in whatever order.
    #[test]
    fn a_slabs_ranges_join_again() {
        let mut s = Space::new(0x1000);
        let a = s.take(0x400).unwrap();
        let b = s.take(0x400).unwrap();
        let c = s.take(0x800).unwrap();
        assert_eq!((a, b, c), (0, 0x400, 0x800));
        assert_eq!(s.take(0x100), None);
        s.give(a, 0x400);
        s.give(c, 0x800);
        assert!(!s.empty());
        // First fit, and nothing is handed out twice.
        assert_eq!(s.take(0x200), Some(0));
        assert_eq!(s.take(0x400), Some(0x800));
        s.give(0, 0x200);
        s.give(0x800, 0x400);
        s.give(b, 0x400);
        assert!(s.empty());
        assert_eq!(s.free, BTreeMap::from([(0, 0x1000)]));
    }

    #[test]
    fn the_cards_share_follows_its_budget() {
        assert_eq!(default_mb(0), 256);
        assert_eq!(default_mb(4800 << 20), 600);
        assert_eq!(default_mb(22_000 << 20), 1536);
    }

    #[test]
    fn a_changed_byte_changes_the_sum() {
        let bytes: Vec<u8> = (0..1003u32).map(|i| (i * 7) as u8).collect();
        let sum = sum_of(&bytes);
        for at in [0, 8, 500, 1000, 1002] {
            let mut other = bytes.clone();
            other[at] ^= 1;
            assert_ne!(sum_of(&other), sum, "{at}");
        }
        assert_eq!(sum_of(&bytes), sum);
    }

    /// What `len` bytes of `buffer` from `at` on hold once `record`'s commands
    /// have run, on a queue of the test's own.
    fn read_after(
        device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
        buffer: &ID3D12Resource,
        at: u64,
        len: usize,
        record: impl FnOnce(&windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList),
    ) -> Vec<u8> {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::core::Interface;
        let (back, data) = crate::host::host().unwrap().shared_buffer_own(len as u64).unwrap();
        // SAFETY: plain creation; live buffers and ranges inside them; all of
        // it waited for before anything goes.
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .unwrap();
            let open = || -> (ID3D12CommandAllocator, ID3D12GraphicsCommandList) {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                (allocator, list)
            };
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let (first, then) = (open(), open());
            record(&first.1);
            then.1.CopyBufferRegion(&back, 0, buffer, at, len as u64);
            for (value, (_, list)) in (1..).zip([&first, &then]) {
                list.Close().unwrap();
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                queue.Signal(&fence, value).unwrap();
                while fence.GetCompletedValue() < value {
                    std::thread::yield_now();
                }
            }
            std::slice::from_raw_parts(data, len).to_vec()
        }
    }
    /// On the card: a piece made of memory of ours holds its bytes once the
    /// upload ran, at an address as aligned as the memory's, and its range is
    /// free again when it goes.
    #[test]
    fn a_piece_holds_its_bytes_on_the_card() {
        let Some(host) = crate::host::host() else { return };
        let bytes: Vec<u8> = (0..70_000u32).map(|i| (i ^ (i >> 8)) as u8).collect();
        let start = bytes.as_ptr() as u64;
        let Some((piece, upload)) = make_unsent(start, start + bytes.len() as u64) else {
            panic!("no memory for a piece of {} bytes", bytes.len());
        };
        assert_eq!(piece.gpu(start) % GRAIN, start % GRAIN);
        assert_eq!(piece.left(start), bytes.len() as u64);
        assert_eq!(piece.left(start + 100), bytes.len() as u64 - 100);
        // SAFETY: a live buffer.
        assert_eq!(piece.gpu(start + 16), unsafe { piece.buffer.GetGPUVirtualAddress() } + piece.offset_of(start + 16));
        assert_eq!(upload.is_some(), piece.on_card);
        let got = read_after(&host.device, &piece.buffer, piece.offset, bytes.len(), |list| {
            if let Some(upload) = &upload {
                // SAFETY: the list is open; the upload lives until it has run.
                unsafe { upload.record(list) };
            }
        });
        assert!(got == bytes, "the piece's bytes are not the title memory's");
    }

    /// From the title's words to a draw's question and back: a buffer in a
    /// placed chunk is answered with one piece, by either window's address and
    /// with the offset its address has; after the release there is none.
    #[test]
    fn a_placed_buffer_is_found_until_its_release() {
        if crate::host::host().is_none() {
            return;
        }
        let memory: Vec<u8> = (0..0x2_0000u32).map(|i| (i * 13) as u8).collect();
        let base = memory.as_ptr() as u64;
        let w = Windows { cpu: base, size: memory.len() as u64, gpu: base };
        hooked();
        let at = base.next_multiple_of(0x1000) + 0x108;
        made(w, at, 0x5000, 1);
        assert!(find(at).is_none(), "not placed yet");
        placed(w, [(at - 0x108, 0x8000)].into_iter());
        let piece = find(at).expect("a piece");
        assert!(Arc::ptr_eq(&piece, &find(at + 0x4FFF).unwrap()));
        assert_eq!(piece.offset_of(at + 5) & 15, (at + 5) & 15);
        assert!(find(at + 0x5000).is_none(), "past the buffer's end");
        assert!(find_whole(at + 0x10, 0x4FF0).is_some());
        assert!(find_whole(at + 0x10, 0x4FF1).is_none());
        assert!(!piece.gone());
        released(w, at - 0x108, 0x8000);
        assert!(piece.gone());
        assert!(find(at).is_none());
        // A buffer shaders write is read as before.
        made(w, at, 0x5000, 1 | UNORDERED);
        placed(w, [(at - 0x108, 0x8000)].into_iter());
        assert!(find(at).is_none());
        released(w, at - 0x108, 0x8000);
    }
}
