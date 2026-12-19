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
//!
//! With `VICTORY_HEAP_FED=1` as well, the parts for which it does stay near
//! zero are ([`feed`]): the write watch leaves them alone, and the card
//! copies take the ranges the statements name.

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
    /// Skinning matrices, 48 bytes a bone (`VICTORY_HEAP_EVENTS_MORE`).
    Skinning,
    /// Per-instance records, 128 bytes each (`VICTORY_HEAP_EVENTS_MORE`).
    InstanceRecords,
    /// Bytes the title copies or fills with the C runtime's routines
    /// (`VICTORY_HEAP_EVENTS_MORE`).
    Copies,
}

const EVENTS: usize = 12;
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
    "skinning matrices",
    "instance records",
    "copies",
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
    "other, near skinning matrices",
    "other, near instance records",
    "other, near copies",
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

/// `VICTORY_HEAP_EVENTS_MORE=1` (off by default) beside
/// `VICTORY_HEAP_EVENTS=1`: the hooks of the writers the first set misses
/// (skinning matrices, per-instance records, the C runtime's copies and
/// fills of named callers) are placed too. Each is placed on its own: one
/// refused leaves the others and the first set in.
pub fn more_wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| wanted() && std::env::var_os("VICTORY_HEAP_EVENTS_MORE").is_some_and(|v| v == "1"))
}

/// `VICTORY_HEAP_FED=1` (off by default) beside `VICTORY_HEAP_EVENTS=1`:
/// parts of the heap are fed from the statements alone, with no guard, no
/// fault and no asking ([`FED`]), and a window of them is compared with
/// title memory every few refreshes ([`sweep_bytes`]): what a statement
/// missed reaches the card late, and is counted. `alternate`: fed and
/// guarded in turns of [`TURN_MS`], to measure the one against the other in
/// the same places ([`take_turns`]).
pub fn fed_wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| wanted() && (alternates() || std::env::var_os("VICTORY_HEAP_FED").is_some_and(|v| v == "1")))
}

fn alternates() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_HEAP_FED").is_some_and(|v| v == "alternate"))
}

/// Milliseconds the parts are fed, then guarded, with
/// `VICTORY_HEAP_FED=alternate`: short, so that both see the same place
/// (over a drive of a quarter of an hour chance moves the difference of their
/// refreshes by 0.7 ms with turns of 6 s, by several with 20).
const TURN_MS: u64 = 8_000;

/// Whether the parts are fed now (else guarded, in their turn).
static FEEDING: AtomicBool = AtomicBool::new(false);

/// With `VICTORY_HEAP_FED=alternate`, at a flip: feeds or guards the fed
/// ranges if their turn has come.
fn take_turns(fed: &[(usize, usize)]) {
    if !alternates() {
        return;
    }
    let on = (sweep_clock() / TURN_MS).is_multiple_of(2);
    if FEEDING.swap(on, Ordering::Relaxed) == on {
        return;
    }
    for &(a, b) in fed {
        if on {
            // (Its statements are told already: none goes missing.)
            let _ = crate::watch::feed(a, b - a);
        } else {
            crate::watch::unfeed_range(a, b);
        }
    }
    tracing::info!("heap feed (VICTORY_HEAP_FED=alternate): {} from here on", if on { "fed" } else { "guarded" });
}

/// The parts fed, by `VICTORY_HEAP_FED_PARTS` (comma-separated; default
/// `transient`): `transient` the transient pool (in this title it lies in the
/// view heap: refused with `VICTORY_HEAP_HOOKS=1`, which takes its writes
/// with no fault already), `gpupool` the gpupool
/// region (stated whole at each write-back: copied whole every frame),
/// `card` frame heap 4 (the card's alone: never copied).
fn fed_part(name: &str) -> bool {
    static PARTS: OnceLock<Vec<String>> = OnceLock::new();
    let wanted = PARTS.get_or_init(|| {
        std::env::var("VICTORY_HEAP_FED_PARTS")
            .unwrap_or_else(|_| "transient".into())
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    });
    wanted.iter().any(|w| match w.as_str() {
        "transient" => name == "the transient pool",
        "gpupool" => name == "the gpupool region",
        "card" => name.starts_with("frame heap 4,"),
        _ => false,
    })
}

/// The ranges fed (whole guard blocks), set once at the first flip that
/// knows them.
static FED: OnceLock<Box<[(usize, usize)]>> = OnceLock::new();

/// Feeds the wanted parts, once; given up after a few flips at which none
/// could be.
fn feed(parts: &[(&'static str, usize, usize)]) {
    const TRIES: u64 = 100;
    static TRIED: AtomicU64 = AtomicU64::new(0);
    if !fed_wanted() {
        return;
    }
    if let Some(fed) = FED.get() {
        take_turns(fed);
        return;
    }
    let tried = TRIED.fetch_add(1, Ordering::Relaxed);
    if tried >= TRIES {
        if tried == TRIES {
            tracing::warn!("heap feed (VICTORY_HEAP_FED=1): nothing could be fed in {TRIES} flips (shown at other addresses too, or the hooked view heap's): everything guarded as before");
        }
        return;
    }
    let mut fed = Vec::new();
    let mut list = String::new();
    for &(name, a, b) in parts.iter().filter(|p| fed_part(p.0)) {
        if let Some((from, to)) = crate::watch::feed(a, b - a) {
            use std::fmt::Write;
            fed.push((from, to));
            let _ = write!(list, "; {name} {from:#x}+{:#x}", to - from);
        }
    }
    if fed.is_empty() {
        return;
    }
    fed.sort_unstable();
    let mb = fed.iter().map(|r| r.1 - r.0).sum::<usize>() as f64 / 1e6;
    if FED.set(fed.into_boxed_slice()).is_ok() {
        FEEDING.store(true, Ordering::Relaxed);
        // (Statements made while the guards were going away went nowhere.)
        for &(a, b) in FED.get().into_iter().flatten() {
            crate::watch::owner_wrote(a, b - a);
        }
        tracing::info!(
            "heap feed (VICTORY_HEAP_FED=1): {mb:.1} MB of the heap fed from the title's statements, no guards; {} KB of it \
             compared every {SWEEP_MS} ms a copy of it is refreshed in{list}",
            sweep_bytes() >> 10
        );
    }
}

/// A copy's fed bytes are compared with title memory at one refresh in this
/// many milliseconds: what it costs does not grow with the refreshes (a busy
/// frame has tens of thousands), and the times it looks at are spread over
/// the frame.
pub(crate) const SWEEP_MS: u64 = 16;

/// Milliseconds since the first call, plus [`SWEEP_MS`] (so that 0, a copy
/// never compared, is long ago).
pub(crate) fn sweep_clock() -> u64 {
    static FIRST: OnceLock<std::time::Instant> = OnceLock::new();
    FIRST.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + SWEEP_MS
}

/// The part of `parts` (sorted, apart) a copy's `turn`-th look compares:
/// one window of `most` bytes of them taken end to end, cut to the parts.
/// The windows follow each other by the golden ratio, so that any run of
/// turns, or of every second or third turn, is spread evenly over all: the
/// refreshes of one copy take turns over ranges of their own.
pub(crate) fn sweep_window(parts: &[(usize, usize)], turn: u64, most: usize) -> Vec<(usize, usize)> {
    let all: usize = parts.iter().map(|p| p.1 - p.0).sum();
    if all == 0 || most == 0 {
        return Vec::new();
    }
    let windows = all.div_ceil(most) as u64;
    let n = ((turn.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) * windows) >> 32;
    let (from, to) = (n as usize * most, ((n as usize + 1) * most).min(all));
    let mut out = Vec::new();
    let mut at = 0;
    for &(a, b) in parts {
        let (x, y) = (from.max(at), to.min(at + (b - a)));
        if x < y {
            out.push((a + x - at, a + y - at));
        }
        at += b - a;
    }
    out
}

/// Bytes of the fed parts compared with title memory at a look
/// (`VICTORY_HEAP_FED_SWEEP_KB`, default 64; 0: none).
pub(crate) fn sweep_bytes() -> usize {
    static KB: OnceLock<usize> = OnceLock::new();
    *KB.get_or_init(|| std::env::var("VICTORY_HEAP_FED_SWEEP_KB").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(64)) << 10
}

/// Since the last line: bytes of the fed parts compared; and of those found
/// different, right after a refresh that took all that was stated, and
/// copied then: the ones last stated at this flip or the one before, earlier,
/// and never ([`swept`]).
static SWEPT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// A look compared `compared` bytes of fed parts.
pub(crate) fn swept(compared: usize) {
    SWEPT[0].fetch_add(compared as u64, Ordering::Relaxed);
}

/// A look found title memory `[from, to)` in a fed part different from its
/// copy. The title may be at it just now, for a list it has yet to send (a
/// statement follows), or its statement was late or never comes: told apart
/// by following them ([`follow`], diagnostics builds) and by how long ago the
/// bytes were stated.
pub(crate) fn swept_different(from: usize, to: usize) {
    let Some(m) = MARKS.get() else { return };
    let (from, to) = (from.max(m.lo), to.min(m.hi));
    if from >= to {
        return;
    }
    let now = stamp();
    let mut at = from;
    while at < to {
        let g = (at - m.lo) / GRANULE;
        let end = (m.lo + (g + 1) * GRANULE).min(to);
        let slot = match age(m.granules[g].load(Ordering::Relaxed), now) {
            Some(0..=1) => 1,
            Some(_) => 2,
            None => 3,
        };
        SWEPT[slot].fetch_add((end - at) as u64, Ordering::Relaxed);
        at = end;
    }
    if cfg!(feature = "diagnostics") {
        followed_from(&FED_FOLLOWED, from, to);
    }
}

static HOOKED: AtomicBool = AtomicBool::new(false);

/// Every hook is in: statements will come.
pub fn hooked() {
    HOOKED.store(true, Ordering::Release);
    tracing::info!(
        "heap events (VICTORY_HEAP_EVENTS=1): the title's statements that a range of its graphics heap is written are heard; \
         counted and held against what the card copies' sync sends up{}",
        if fed_wanted() { "; parts of it are fed from them (VICTORY_HEAP_FED=1)" } else { ", nothing else changes" }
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
    if let Some(fed) = FED.get() {
        let end = address.saturating_add(len);
        for &(a, b) in fed.iter().filter(|r| r.0 < end && address < r.1) {
            let (from, to) = (address.max(a), end.min(b));
            crate::watch::owner_wrote(from, to - from);
        }
    }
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

/// Whether `address` lies in the heap the check knows (false before its
/// first flip): for a hook whose function some callers use outside it.
pub fn holds(address: usize) -> bool {
    MARKS.get().is_some_and(|m| address >= m.lo && address < m.hi)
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
        #[cfg(feature = "diagnostics")]
        {
            let _ = OPENERS.set((0..(hi - lo).div_ceil(CHUNK)).map(|_| AtomicU64::new(0)).collect());
            let _ = CALLERS.set((0..(hi - lo).div_ceil(CHUNK)).map(|_| AtomicU64::new(0)).collect());
        }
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
    feed(&sorted);
    *PARTS.lock().unwrap_or_else(|e| e.into_inner()) = sorted;
}

/// Diagnostics builds: per [`CHUNK`] of the heap (a guarded block of
/// `crate::watch`), the address of the title's code whose write last opened
/// it, a write fault on its guard (0: none seen).
#[cfg(feature = "diagnostics")]
static OPENERS: OnceLock<Box<[AtomicU64]>> = OnceLock::new();
/// The same blocks' openers' callers (the code a copy routine of the C
/// runtime returns to, as often as not the title's).
#[cfg(feature = "diagnostics")]
static CALLERS: OnceLock<Box<[AtomicU64]>> = OnceLock::new();

/// Diagnostics builds: a write of the title's code at `code` to `at`
/// faulted on its block's guard and opens it ([`OPENERS`]); `context`, the
/// faulting thread's, gives its caller ([`CALLERS`]).
#[cfg(feature = "diagnostics")]
pub(crate) fn opened_by(at: usize, code: usize, context: *const windows_sys::Win32::System::Diagnostics::Debug::CONTEXT) {
    let (Some(m), Some(openers), Some(callers)) = (MARKS.get(), OPENERS.get(), CALLERS.get()) else { return };
    if (m.lo..m.hi).contains(&at) {
        let chunk = (at - m.lo) / CHUNK;
        openers[chunk].store(code as u64, Ordering::Relaxed);
        callers[chunk].store(crate::heap_hooks::caller(context) as u64, Ordering::Relaxed);
    }
}

/// Diagnostics builds, since the last line: the bytes sent up with no
/// statement ([`sent_up`]) by the code that last opened their block and its
/// caller ([`OPENERS`], [`CALLERS`]): bytes, ranges, and the part most of
/// them lay in.
#[cfg(feature = "diagnostics")]
static WRITERS: Mutex<Option<std::collections::HashMap<(u64, u64), (u64, u64, &'static str)>>> = Mutex::new(None);

/// Diagnostics builds, since the last line: of those bytes whose block no
/// fault opened, in views read-only by our guard now, in views open now, in
/// private memory (the kernel's write watch, which no fault names), elsewhere.
#[cfg(feature = "diagnostics")]
static NO_FAULT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// [`WRITERS`] of a miss `[a, b)` in `part`, block by block.
#[cfg(feature = "diagnostics")]
fn note_writers(m: &Marks, a: usize, b: usize, part: &'static str) {
    let (Some(openers), Some(callers)) = (OPENERS.get(), CALLERS.get()) else { return };
    let mut writers = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
    let writers = writers.get_or_insert_with(Default::default);
    let mut at = a;
    while at < b {
        let chunk = (at - m.lo) / CHUNK;
        let end = (m.lo + (chunk + 1) * CHUNK).min(b);
        let code = openers[chunk].load(Ordering::Relaxed);
        let caller = if code == 0 { 0 } else { callers[chunk].load(Ordering::Relaxed) };
        let e = writers.entry((code, caller)).or_insert((0, 0, part));
        e.0 += (end - at) as u64;
        e.1 += 1;
        if code == 0 {
            NO_FAULT[no_fault_kind(at)].fetch_add((end - at) as u64, Ordering::Relaxed);
        }
        at = end;
    }
}

/// [`NO_FAULT`]'s place for `at`: a view guarded now, a view open now,
/// private memory, other.
#[cfg(feature = "diagnostics")]
fn no_fault_kind(at: usize) -> usize {
    use windows_sys::Win32::System::Memory::{MEM_MAPPED, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, VirtualQuery};
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size; any address may be asked.
    let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
    match (n != 0).then_some(info.Type) {
        Some(MEM_MAPPED) if crate::watch::guarded_now(at) => 0,
        Some(MEM_MAPPED) => 1,
        Some(MEM_PRIVATE) => 2,
        _ => 3,
    }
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
    if cfg!(feature = "diagnostics") {
        follow(&FOLLOWED);
        follow(&FED_FOLLOWED);
    }
}

/// Diagnostics builds: ranges sent up with no statement are followed for
/// this many flips, to tell a statement that came later (a feed would carry
/// those bytes then) from none at all (a feed would leave them stale).
const FOLLOW_FLIPS: u64 = 8;
/// The most ranges followed at once; more are counted and dropped.
const FOLLOWED_MOST: usize = 1 << 16;

/// Ranges being followed, `[from, to)` and the flip it began at; and since
/// the last line, of those: bytes stated 0 to 1, 2 to 4 and 5 to
/// [`FOLLOW_FLIPS`] flips after it, bytes never stated in that time, and
/// ranges dropped for want of room.
struct Followed(Mutex<std::collections::VecDeque<(usize, usize, u64)>>, [AtomicU64; 5]);

impl Followed {
    const fn new() -> Followed {
        Followed(Mutex::new(std::collections::VecDeque::new()), [const { AtomicU64::new(0) }; 5])
    }
}

/// The misses ([`sent_up`]), and what the looks at the fed parts found
/// different ([`swept_different`]).
static FOLLOWED: Followed = Followed::new();
static FED_FOLLOWED: Followed = Followed::new();

/// The flips since the granule's last statement, as of `now` (its stamp);
/// `None` for a granule never stated.
fn age(stamp: u8, now: u8) -> Option<u64> {
    (stamp != 0).then(|| u64::from((u16::from(now) + 255 - u16::from(stamp)) % 255))
}

/// Settles the followed ranges that are [`FOLLOW_FLIPS`] old: each granule
/// counts as stated afterwards if its last statement is newer.
fn follow(what: &Followed) {
    let Some(m) = MARKS.get() else { return };
    let flips = FLIPS.load(Ordering::Relaxed);
    let now = stamp();
    let due: Vec<(usize, usize, u64)> = {
        let mut followed = what.0.lock().unwrap_or_else(|e| e.into_inner());
        let n = followed.iter().take_while(|f| f.2 + FOLLOW_FLIPS <= flips).count();
        followed.drain(..n).collect()
    };
    for (from, to, at) in due {
        let since = flips - at;
        let mut g = (from - m.lo) / GRANULE;
        let mut pos = from;
        while pos < to {
            let end = (m.lo + (g + 1) * GRANULE).min(to);
            let bytes = (end - pos) as u64;
            let slot = match age(m.granules[g].load(Ordering::Relaxed), now) {
                Some(a) if a <= since => match since - a {
                    0..=1 => 0,
                    2..=4 => 1,
                    _ => 2,
                },
                _ => 3,
            };
            what.1[slot].fetch_add(bytes, Ordering::Relaxed);
            (pos, g) = (end, g + 1);
        }
    }
}

/// Starts following a range (diagnostics builds).
fn followed_from(what: &Followed, from: usize, to: usize) {
    let mut followed = what.0.lock().unwrap_or_else(|e| e.into_inner());
    if followed.len() < FOLLOWED_MOST {
        followed.push_back((from, to, FLIPS.load(Ordering::Relaxed)));
    } else {
        what.1[4].fetch_add(1, Ordering::Relaxed);
    }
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
            if cfg!(feature = "diagnostics") {
                followed_from(&FOLLOWED, a, b);
            }
            let in_own: u64 = own.iter().map(|&(x, y)| (b.min(y).saturating_sub(a.max(x))) as u64).sum();
            own_bytes += in_own;
            let kind = m.chunks[(a - m.lo) / CHUNK].load(Ordering::Relaxed);
            let name = parts.iter().find(|p| a >= p.1 && a < p.2).map_or(OTHER_NEAR[usize::from(kind).min(EVENTS)], |p| p.0);
            #[cfg(feature = "diagnostics")]
            note_writers(m, a, b, name);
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
    if FED.get().is_some() {
        let mb = |b: u64| b as f64 / 1e6 / frames;
        let [compared, lately, before, never] = SWEPT.each_ref().map(|v| v.swap(0, Ordering::Relaxed));
        tracing::info!(
            "heap feed per frame ({} now): {:.2} MB of the fed parts compared with title memory right after a refresh, \
             {:.4} MB of it found different and copied then (last stated at this flip or the one before {:.4}, earlier {:.4}, \
             never {:.4})",
            if FEEDING.load(Ordering::Relaxed) { "fed" } else { "guarded" },
            mb(compared),
            mb(lately + before + never),
            mb(lately),
            mb(before),
            mb(never)
        );
        if cfg!(feature = "diagnostics") {
            let f: [u64; 5] = std::array::from_fn(|i| FED_FOLLOWED.1[i].swap(0, Ordering::Relaxed));
            tracing::info!(
                "heap feed, those bytes followed for {FOLLOW_FLIPS} flips, per frame: stated afterwards {:.4} MB (0 to 1 flips later \
                 {:.4}, 2 to 4 {:.4}, 5 to {FOLLOW_FLIPS} {:.4}), never stated in that time {:.4} MB; {} ranges not followed (no room)",
                mb(f[0] + f[1] + f[2]),
                mb(f[0]),
                mb(f[1]),
                mb(f[2]),
                mb(f[3]),
                f[4]
            );
        }
    }
    if cfg!(feature = "diagnostics") {
        let f: [u64; 5] = std::array::from_fn(|i| FOLLOWED.1[i].swap(0, Ordering::Relaxed));
        let mb = |b: u64| b as f64 / 1e6 / frames;
        tracing::info!(
            "heap events, the bytes sent up with no statement followed for {FOLLOW_FLIPS} flips, per frame: stated afterwards {:.3} MB \
             (0 to 1 flips later {:.3}, 2 to 4 {:.3}, 5 to {FOLLOW_FLIPS} {:.3}), never stated in that time {:.3} MB; {} ranges not followed (no room)",
            mb(f[0] + f[1] + f[2]),
            mb(f[0]),
            mb(f[1]),
            mb(f[2]),
            mb(f[3]),
            f[4]
        );
    }
    #[cfg(feature = "diagnostics")]
    {
        let writers = WRITERS.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        let no_fault: [u64; 4] = std::array::from_fn(|i| NO_FAULT[i].swap(0, Ordering::Relaxed));
        if !writers.is_empty() {
            let mut top: Vec<((u64, u64), (u64, u64, &'static str))> = writers.into_iter().collect();
            top.sort_unstable_by(|x, y| y.1.0.cmp(&x.1.0));
            let all: u64 = top.iter().map(|w| w.1.0).sum();
            let mut list = String::new();
            for ((code, caller), (bytes, ranges, part)) in top.iter().take(16) {
                use std::fmt::Write;
                let who = if *code == 0 {
                    "no fault seen".to_string()
                } else {
                    format!("{} called from {}", crate::heap_hooks::place(*code as usize), crate::heap_hooks::place(*caller as usize))
                };
                let _ = write!(list, "; {who} {:.3} MB in {:.0} ranges, in {part}", *bytes as f64 / 1e6 / frames, *ranges as f64 / frames);
            }
            let mb = |b: u64| b as f64 / 1e6 / frames;
            tracing::info!(
                "heap events, the bytes sent up with no statement by the title's code that opened their block, per frame \
                 ({:.3} MB from {} places in all; with no fault seen: {:.3} MB in views guarded now, {:.3} in views open now, \
                 {:.3} in private memory, {:.3} elsewhere; the most){list}",
                mb(all),
                top.len(),
                mb(no_fault[0]),
                mb(no_fault[1]),
                mb(no_fault[2]),
                mb(no_fault[3])
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{age, sweep_window};

    /// A stamp's age counts flips back across the wrap of the stamps.
    #[test]
    fn a_granules_age_counts_across_the_wrap() {
        assert_eq!(age(0, 5), None);
        assert_eq!(age(5, 5), Some(0));
        assert_eq!(age(3, 5), Some(2));
        assert_eq!(age(254, 2), Some(3));
        assert_eq!(age(255, 1), Some(1));
    }

    /// The looks at fed parts reach every byte of them, also when a copy's
    /// refreshes of other ranges take every second or third turn, and stay
    /// inside them.
    #[test]
    fn the_looks_at_fed_parts_reach_all_of_them() {
        let parts = [(0x1_0000, 0x5_0000), (0x9_0000, 0x9_0400), (0x20_0000, 0x73_2000)];
        let all: usize = parts.iter().map(|p| p.1 - p.0).sum();
        const MOST: usize = 64 << 10;
        for step in [1, 2, 3, 7] {
            let mut seen = std::collections::BTreeSet::new();
            let windows = all.div_ceil(MOST) as u64;
            for turn in 0..4 * windows {
                let pieces = sweep_window(&parts, 5 + turn * step, MOST);
                let bytes: usize = pieces.iter().map(|p| p.1 - p.0).sum();
                assert!(bytes > 0 && bytes <= MOST);
                for (a, b) in pieces {
                    assert!(parts.iter().any(|p| p.0 <= a && a < b && b <= p.1), "{a:#x}..{b:#x}");
                    seen.extend((a / 64..b.div_ceil(64)).map(|g| g * 64));
                }
            }
            assert_eq!(seen.len() * 64, all, "every {step} turns");
        }
        assert!(sweep_window(&[], 3, MOST).is_empty() && sweep_window(&parts, 3, 0).is_empty());
        assert_eq!(sweep_window(&[(64, 256)], 9, MOST), [(64, 256)]);
    }
}
