//! The title's statements that a range of its graphics heap is written
//! (`victory_hle::heap_events`, hooks in the title's own code), heard.
//!
//! The heap (one title buffer over the transient pool, the frame heaps and
//! the pools, 174 MB) is the largest of the card copies and the one whose
//! sync costs the most: in run 71, 17 MB a frame sent up in 550 pieces,
//! most of the refreshes' 22 ms on the submitting thread, and the card's
//! own sync and compare lists (4.7 ms of card time a frame). The larp
//! project (GPL-3.0-or-later) feeds that buffer from these statements
//! alone, through the copy queue, with no guards, no compare and nothing
//! fetched back.
//!
//! This first step changes nothing the card sees. With
//! `VICTORY_HEAP_EVENTS=1` the hooks are placed and every statement is
//! counted, and each 64-byte granule of the heap remembers the flip of
//! its last statement. Where the card copies' sync sends a range of the
//! heap up as changed ([`sent_up`]), the line says how much of it had
//! been stated within [`RECENT_FLIPS`] flips and how much not, by part of
//! the heap: bytes changed with no statement are what a fed heap would
//! leave stale on the card. When that stays near zero the heap can be fed.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// What the title's statement was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A cache write-back of cached heap memory (or a draw record built,
    /// which the title writes back itself).
    WriteBack,
    /// The frame heaps' flip: what was allocated after the write-back job.
    Flip,
    /// A transient page released.
    TransientRelease,
    /// A kept transient page at a kick, up to its cursor.
    TransientKick,
    /// A transient page its context retired and still holds, at the enqueue
    /// of lists that read it.
    TransientRetired,
    /// The material constants pool.
    Material,
    /// The record pool.
    RecordPool,
    /// The instance lists a view's finish job fills (frame heap 5).
    InstanceLists,
    /// A write of ours into title memory (a value a list writes when it
    /// has run).
    Layer,
}

const EVENTS: usize = 9;
const NAMES: [&str; EVENTS] = [
    "write-backs",
    "the flip",
    "transient releases",
    "transient kicks",
    "retired transient pages",
    "material constants",
    "the record pool",
    "views' instance lists",
    "our own writes",
];

/// A miss outside the named parts, by what was last stated in its 64 KB
/// ([`CHUNK`]); the first: nothing yet.
const OTHER_NEAR: [&str; EVENTS + 1] = [
    "other, nothing stated in its 64 KB",
    "other, near write-backs",
    "other, near the flip",
    "other, near transient releases",
    "other, near transient kicks",
    "other, near retired transient pages",
    "other, near material constants",
    "other, near the record pool",
    "other, near views' instance lists",
    "other, near our own writes",
];

/// Bytes of a chunk of [`Marks`] that remembers the kind of its last
/// statement.
const CHUNK: usize = 64 << 10;

/// The kind of the last statement in a chunk, in words.
fn near(kind: u8) -> &'static str {
    match kind {
        0 => "nothing",
        k => NAMES.get(usize::from(k) - 1).copied().unwrap_or("?"),
    }
}

/// `VICTORY_HEAP_EVENTS=1` (off by default): the hooks are placed and the
/// statements counted and checked. Asked by `victory_hle` before it places
/// them.
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_HEAP_EVENTS").is_some_and(|v| v == "1"))
}

static HOOKED: AtomicBool = AtomicBool::new(false);

/// Every hook is in: statements will come.
pub fn hooked() {
    HOOKED.store(true, Ordering::Release);
    tracing::info!(
        "heap events (VICTORY_HEAP_EVENTS=1): the title's statements that a range of its graphics heap is written are heard; \
         counted and held against what the card copies' sync sends up, nothing else changes"
    );
}

/// Whether statements are heard (a hook has something to tell).
pub fn on() -> bool {
    HOOKED.load(Ordering::Relaxed)
}

/// Since the last line: per [`Event`], statements and their bytes.
static COUNTS: [AtomicU64; 2 * EVENTS] = [const { AtomicU64::new(0) }; 2 * EVENTS];

/// The frame heaps' flips since the start.
static FLIPS: AtomicU64 = AtomicU64::new(0);

/// A granule stated this many flips back or fewer counts as stated.
pub const RECENT_FLIPS: u8 = 3;

/// Bytes of a granule of [`Marks`].
const GRANULE: usize = 64;

/// The heap's span, per granule the flip of its last statement (the flips'
/// count modulo 255, plus one; 0: never), and per [`CHUNK`] the kind of its
/// last statement (the [`Event`] plus one; 0: none).
struct Marks {
    lo: usize,
    hi: usize,
    granules: Box<[AtomicU8]>,
    chunks: Box<[AtomicU8]>,
}

static MARKS: OnceLock<Marks> = OnceLock::new();

/// The flip as a granule's stamp.
fn stamp() -> u8 {
    (FLIPS.load(Ordering::Relaxed) % 255) as u8 + 1
}

/// The named parts of the heap as of the last flip, sorted by start.
static PARTS: Mutex<Vec<(&'static str, usize, usize)>> = Mutex::new(Vec::new());

/// The card's own ranges as of the last flip, sorted.
static CARDS_OWN: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// Bytes `[address, address + len)` of title memory are final now.
pub fn written(address: usize, len: usize, event: Event) {
    if len == 0 || !on() {
        return;
    }
    COUNTS[2 * event as usize].fetch_add(1, Ordering::Relaxed);
    COUNTS[2 * event as usize + 1].fetch_add(len as u64, Ordering::Relaxed);
    let Some(m) = MARKS.get() else { return };
    let (from, to) = (address.max(m.lo), address.saturating_add(len).min(m.hi));
    if from >= to {
        return;
    }
    let s = stamp();
    for g in &m.granules[(from - m.lo) / GRANULE..(to - m.lo).div_ceil(GRANULE)] {
        g.store(s, Ordering::Relaxed);
    }
    for c in &m.chunks[(from - m.lo) / CHUNK..(to - m.lo).div_ceil(CHUNK)] {
        c.store(event as u8 + 1, Ordering::Relaxed);
    }
}

/// The heap's parts as the hooks know them at a flip (the frame heaps'
/// buffers, the gpupool region, the transient pool): their span is the
/// heap's, for the check, once.
pub fn parts(named: &[(&'static str, usize, usize)]) {
    let mut sorted: Vec<_> = named.iter().copied().filter(|p| p.1 < p.2).collect();
    sorted.sort_unstable_by_key(|p| p.1);
    if MARKS.get().is_none()
        && let (Some(lo), Some(hi)) = (sorted.iter().map(|p| p.1).min(), sorted.iter().map(|p| p.2).max())
        && hi - lo <= 512 << 20
    {
        let granules = (0..(hi - lo).div_ceil(GRANULE)).map(|_| AtomicU8::new(0)).collect();
        let chunks = (0..(hi - lo).div_ceil(CHUNK)).map(|_| AtomicU8::new(0)).collect();
        if MARKS.set(Marks { lo, hi, granules, chunks }).is_ok() {
            use std::fmt::Write;
            let mut list = String::new();
            for (name, a, b) in &sorted {
                let _ = write!(list, "; {name} {a:#x}+{:#x}", b - a);
            }
            tracing::info!(
                "heap events: the heap's parts span {lo:#x}+{:#x}; statements are marked there by 64-byte granule{list}",
                hi - lo
            );
        }
    }
    *PARTS.lock().unwrap_or_else(|e| e.into_inner()) = sorted;
}

/// The ranges the card alone writes (frame heap 4), as of this flip.
pub fn cards_own(ranges: &[(usize, usize)]) {
    let mut own: Vec<_> = ranges.iter().copied().filter(|r| r.0 < r.1).collect();
    own.sort_unstable();
    *CARDS_OWN.lock().unwrap_or_else(|e| e.into_inner()) = own;
}

/// The frame heaps flipped (after the flip's own statements).
pub fn flipped() {
    FLIPS.fetch_add(1, Ordering::Relaxed);
}

/// Since the last line, of what the card copies' sync sent up inside the
/// heap: bytes stated recently, bytes not, bytes in the card's own ranges;
/// and the bytes not stated by part ([`PARTS`] order, the last "other").
static CHECK: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static MISSED_BY_PART: Mutex<Vec<(&'static str, u64)>> = Mutex::new(Vec::new());
static SAMPLES: AtomicU64 = AtomicU64::new(0);
/// Misses are sampled [`SAMPLES_PER_WINDOW`] to a window of this many
/// flips.
const SAMPLE_WINDOW: u64 = 2000;
const SAMPLES_PER_WINDOW: u64 = 6;
static SAMPLE_AT: AtomicU64 = AtomicU64::new(0);
static SAMPLE_BUDGET: AtomicU64 = AtomicU64::new(0);

/// The card copies' sync sends the ranges `ranges` (offsets from `start`,
/// title memory) of a copy up as changed: each granule of them inside the
/// heap is held against its last statement.
pub(crate) fn sent_up(start: u64, ranges: impl Iterator<Item = (usize, usize)>) {
    let Some(m) = MARKS.get() else { return };
    if !on() {
        return;
    }
    let now = stamp();
    let recent = |s: u8| s != 0 && (u16::from(now) + 255 - u16::from(s)) % 255 <= u16::from(RECENT_FLIPS);
    let (mut stated, mut missed, mut own_bytes) = (0u64, 0u64, 0u64);
    let mut misses: Vec<(usize, usize)> = Vec::new();
    for (a, b) in ranges {
        let (from, to) = ((start as usize + a).max(m.lo), (start as usize + b).min(m.hi));
        if from >= to {
            continue;
        }
        let mut at = from;
        while at < to {
            let g = (at - m.lo) / GRANULE;
            let end = (m.lo + (g + 1) * GRANULE).min(to);
            let bytes = (end - at) as u64;
            if recent(m.granules[g].load(Ordering::Relaxed)) {
                stated += bytes;
            } else {
                missed += bytes;
                match misses.last_mut() {
                    Some(last) if last.1 == at => last.1 = end,
                    _ => misses.push((at, end)),
                }
            }
            at = end;
        }
    }
    if !misses.is_empty() {
        let own = CARDS_OWN.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let parts = PARTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut by = MISSED_BY_PART.lock().unwrap_or_else(|e| e.into_inner());
        for &(a, b) in &misses {
            let in_own: u64 = own.iter().map(|&(x, y)| (b.min(y).saturating_sub(a.max(x))) as u64).sum();
            own_bytes += in_own;
            let kind = m.chunks[(a - m.lo) / CHUNK].load(Ordering::Relaxed);
            let name = parts.iter().find(|p| a >= p.1 && a < p.2).map_or(OTHER_NEAR[usize::from(kind).min(EVENTS)], |p| p.0);
            match by.iter_mut().find(|e| e.0 == name) {
                Some(e) => e.1 += (b - a) as u64,
                None => by.push((name, (b - a) as u64)),
            }
            let n = SAMPLES.fetch_add(1, Ordering::Relaxed);
            // The first 40, then a few in every window of flips.
            let window = FLIPS.load(Ordering::Relaxed) / SAMPLE_WINDOW;
            if SAMPLE_AT.swap(window, Ordering::Relaxed) != window {
                SAMPLE_BUDGET.store(SAMPLES_PER_WINDOW, Ordering::Relaxed);
            }
            let take = SAMPLE_BUDGET.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |b| b.checked_sub(1)).is_ok();
            if n < 40 || take {
                let part = parts.iter().find(|p| a >= p.1 && a < p.2);
                tracing::info!(
                    "heap events: changed bytes the card copies' sync sends up with no statement in {RECENT_FLIPS} flips: {a:#x}+{:#x}, in {} (+{:#x}){}; \
                     its 64 KB last stated by {} (case {})",
                    b - a,
                    part.map_or("no part known", |p| p.0),
                    part.map_or(0, |p| a - p.1),
                    if in_own > 0 { ", in the card's own range" } else { "" },
                    near(kind),
                    n + 1
                );
            }
        }
    }
    CHECK[0].fetch_add(stated, Ordering::Relaxed);
    CHECK[1].fetch_add(missed, Ordering::Relaxed);
    CHECK[2].fetch_add(own_bytes, Ordering::Relaxed);
}

/// The frame-rate line's companion: the statements per frame by kind, and
/// the check.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let c: [u64; 2 * EVENTS] = std::array::from_fn(|i| COUNTS[i].swap(0, Ordering::Relaxed));
    let [stated, missed, own] = CHECK.each_ref().map(|v| v.swap(0, Ordering::Relaxed));
    let by: Vec<(&'static str, u64)> = std::mem::take(&mut *MISSED_BY_PART.lock().unwrap_or_else(|e| e.into_inner()));
    let mut kinds = String::new();
    for (i, name) in NAMES.iter().enumerate() {
        use std::fmt::Write;
        let _ = write!(kinds, "{}{name} {:.1} ({:.2} MB)", if i == 0 { "" } else { ", " }, c[2 * i] as f64 / frames, c[2 * i + 1] as f64 / 1e6 / frames);
    }
    let mut parts = String::new();
    for (name, bytes) in by.iter().filter(|e| e.1 > 0) {
        use std::fmt::Write;
        let _ = write!(parts, "; {name} {:.3}", *bytes as f64 / 1e6 / frames);
    }
    tracing::info!(
        "heap events per frame (VICTORY_HEAP_EVENTS=1): statements at {kinds}; of the heap's bytes the card copies' sync sent up, \
         {:.2} MB stated within {RECENT_FLIPS} flips, {:.3} MB not ({:.3} of them in the card's own range){} (MB by part); {} flips so far",
        stated as f64 / 1e6 / frames,
        missed as f64 / 1e6 / frames,
        own as f64 / 1e6 / frames,
        parts,
        FLIPS.load(Ordering::Relaxed)
    );
}
