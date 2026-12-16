//! Final ranges of title memory (`VICTORY_WC_FINAL=1`, off by default):
//! bytes of the title's write-combined heap that one of its own calls said
//! it will not write until a later call of its own says otherwise.
//!
//! **Why.** A host copy of title memory is brought up to date at every
//! submission that reads it by asking the write watch what changed, and
//! copying that. In a city frame on an RTX 2060 (2026-12-15) that was 375
//! askings over 4.7 GB, 98% of it unchanged, 27 ms a frame, and 18 ms of
//! refreshes beside it: work the title could have told us was not needed.
//!
//! **What the title says** (heard by `victory_hle::wc_final`, hooks that
//! only listen). A buffer of the heap is written by the CPU only inside a
//! write window that ends at `tex_unlock`, or by the initial-data copy of
//! its creation; its memory goes back to the heap through
//! `gbuf_release_parts`. So:
//! - a creation with initial data, and the unlock of a write lock (the last
//!   of those open over it), make the range final with a new generation
//!   ([`make`]);
//! - a lock that may write, a creation without initial data and a release
//!   end what is final there ([`end`], [`end_origin`]).
//!
//! These functions, and that the heap's buffers are written only so, were
//! found by the VODKA project and the larp project it grew from
//! (GPL-3.0-or-later). This is written anew and smaller: one class, no
//! buffers taken from the title, nothing replaced.
//!
//! **What is done with it.** A host copy ([`crate::shadow::Shadow`]) takes
//! a final range's bytes from title memory once per generation and from
//! then on neither asks the write watch about them nor copies them again
//! ([`refresh`]); the rest of what it is asked for is brought up to date as
//! before. Our own writes into title memory (a storage read, a host copy's
//! bytes put back, a remapping) end what is final there first ([`written`]).
//!
//! `VICTORY_WC_FINAL_CHECK=1`: each time a final range is passed over, its
//! title bytes are compared with the copy's; a difference is counted, said
//! once, and ends the range (the copy is brought up to date as before).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

/// `VICTORY_WC_FINAL=1`. Asked by `victory_hle` before it places the hooks.
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_WC_FINAL").is_some_and(|v| v == "1"))
}

/// `VICTORY_WC_FINAL_CHECK=1`.
pub(crate) fn checked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_WC_FINAL_CHECK").is_some_and(|v| v == "1"))
}

static HOOKED: AtomicBool = AtomicBool::new(false);

/// Every hook is in: what the title says will come.
pub fn hooked() {
    HOOKED.store(true, Ordering::Release);
    tracing::info!(
        check = checked(),
        "write-combined heap (VICTORY_WC_FINAL=1): buffers the title has finished writing are copied once and not asked about again"
    );
}

/// Whether what the title says is heard.
pub fn on() -> bool {
    HOOKED.load(Ordering::Relaxed)
}

/// A final range: `[start, end)` (its key is `start`), the generation it was
/// made with, and the memory of the buffer it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Final {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) generation: u64,
    origin: usize,
}

/// The final ranges, apart, by start.
static TABLE: RwLock<BTreeMap<usize, Final>> = RwLock::new(BTreeMap::new());
/// How many there are, and the lowest start and highest end there ever were
/// since the table was last empty: a range outside them meets none, asked
/// without the lock.
static COUNT: AtomicUsize = AtomicUsize::new(0);
static LOW: AtomicUsize = AtomicUsize::new(usize::MAX);
static HIGH: AtomicUsize = AtomicUsize::new(0);
static GENERATION: AtomicU64 = AtomicU64::new(1);

fn read() -> std::sync::RwLockReadGuard<'static, BTreeMap<usize, Final>> {
    TABLE.read().unwrap_or_else(|e| e.into_inner())
}

fn write() -> std::sync::RwLockWriteGuard<'static, BTreeMap<usize, Final>> {
    TABLE.write().unwrap_or_else(|e| e.into_inner())
}

/// The entries of `map` that meet `[from, to)`, in order.
fn meeting(map: &BTreeMap<usize, Final>, from: usize, to: usize) -> Vec<Final> {
    let mut out = Vec::new();
    // One that starts before `from` may reach into it.
    if let Some((_, f)) = map.range(..from).next_back()
        && f.end > from
    {
        out.push(*f);
    }
    out.extend(map.range(from..to).map(|(_, f)| *f));
    out
}

/// Whether any final range may meet `[from, to)` (no lock taken).
pub(crate) fn touches(from: usize, to: usize) -> bool {
    COUNT.load(Ordering::Acquire) != 0 && from < HIGH.load(Ordering::Acquire) && to > LOW.load(Ordering::Acquire)
}

/// Removes the entries meeting `[from, to)`; how many.
fn remove_meeting(map: &mut BTreeMap<usize, Final>, from: usize, to: usize) -> usize {
    let gone = meeting(map, from, to);
    for f in &gone {
        map.remove(&f.start);
    }
    gone.len()
}

fn settle(map: &BTreeMap<usize, Final>) {
    COUNT.store(map.len(), Ordering::Release);
    if map.is_empty() {
        LOW.store(usize::MAX, Ordering::Release);
        HIGH.store(0, Ordering::Release);
    }
}

/// `[start, end)` of the buffer at `origin` is final from now on, with a new
/// generation; what was final there before is replaced.
pub fn make(start: usize, end: usize, origin: usize) {
    if start >= end {
        return;
    }
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
    let mut map = write();
    let replaced = remove_meeting(&mut map, start, end);
    map.insert(start, Final { start, end, generation, origin });
    LOW.fetch_min(start, Ordering::AcqRel);
    HIGH.fetch_max(end, Ordering::AcqRel);
    settle(&map);
    drop(map);
    COUNTS[MADE].fetch_add(1, Ordering::Relaxed);
    COUNTS[MADE_BYTES].fetch_add((end - start) as u64, Ordering::Relaxed);
    if replaced != 0 {
        COUNTS[REPLACED].fetch_add(replaced as u64, Ordering::Relaxed);
    }
}

/// What is final in `[start, end)` is not any longer (whole ranges: a part
/// left over is not final either).
pub fn end(start: usize, end: usize) {
    if start >= end || !touches(start, end) {
        return;
    }
    let mut map = write();
    let n = remove_meeting(&mut map, start, end);
    settle(&map);
    drop(map);
    COUNTS[ENDED].fetch_add(n as u64, Ordering::Relaxed);
}

/// The final ranges of the buffer at `origin` are not any longer (its memory
/// goes back to the heap). They lie in the buffer, so from `origin` on.
pub fn end_origin(origin: usize) {
    if COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut map = write();
    let gone: Vec<usize> =
        map.range(origin..).take_while(|(_, f)| f.origin == origin).map(|(&start, _)| start).collect();
    for start in &gone {
        map.remove(start);
    }
    settle(&map);
    drop(map);
    COUNTS[ENDED].fetch_add(gone.len() as u64, Ordering::Relaxed);
}

/// Our own write into title memory `[at, at + len)` is about to be made:
/// what is final there is not any longer.
pub(crate) fn written(at: usize, len: usize) {
    if on() {
        end(at, at.saturating_add(len));
    }
}

/// What a host copy holds of final ranges: by a range's start, the
/// generation it holds and the parts of it taken at that generation.
#[derive(Default)]
pub(crate) struct Held(Mutex<BTreeMap<usize, (u64, Vec<(usize, usize)>)>>);

impl Held {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<usize, (u64, Vec<(usize, usize)>)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Adds `[a, b)` to the sorted, apart `parts`, joining what it meets.
fn merge(parts: &mut Vec<(usize, usize)>, a: usize, b: usize) {
    let (mut a, mut b) = (a, b);
    parts.retain(|&(x, y)| {
        if y < a || x > b {
            true
        } else {
            a = a.min(x);
            b = b.max(y);
            false
        }
    });
    let at = parts.partition_point(|&(x, _)| x < a);
    parts.insert(at, (a, b));
}

/// The parts of `[a, b)` that `parts` (sorted, apart) does not cover.
fn missing(parts: &[(usize, usize)], a: usize, b: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = a;
    for &(x, y) in parts {
        if y <= at {
            continue;
        }
        if x >= b {
            break;
        }
        if x > at {
            out.push((at, x.min(b)));
        }
        at = at.max(y);
        if at >= b {
            break;
        }
    }
    if at < b {
        out.push((at, b));
    }
    out
}

/// What a host copy's refresh of `[from, to)` is, as far as final ranges go:
/// the parts of final ranges the copy does not hold at their generation
/// (`take`), those it holds (`pass`, with their range), and the parts
/// outside final ranges (`plain`), each in order. `None` if no final range
/// meets `[from, to)`.
pub(crate) struct Plan {
    pub(crate) take: Vec<(usize, usize, Final)>,
    pub(crate) pass: Vec<(usize, usize, Final)>,
    pub(crate) plain: Vec<(usize, usize)>,
}

/// The [`Plan`] of a refresh of `[from, to)` by a copy that holds `held`.
pub(crate) fn plan(held: &Held, from: usize, to: usize) -> Option<Plan> {
    if !on() || !touches(from, to) {
        return None;
    }
    let finals = meeting(&read(), from, to);
    if finals.is_empty() {
        return None;
    }
    let mut plan = Plan { take: Vec::new(), pass: Vec::new(), plain: Vec::new() };
    let h = held.lock();
    let mut at = from;
    for f in &finals {
        let (a, b) = (f.start.max(from), f.end.min(to));
        if at < a {
            plan.plain.push((at, a));
        }
        let parts: &[(usize, usize)] = match h.get(&f.start) {
            Some((generation, parts)) if *generation == f.generation => parts,
            _ => &[],
        };
        let lacking = missing(parts, a, b);
        // The held parts are what is not lacking.
        let mut x = a;
        for &(m, n) in &lacking {
            if x < m {
                plan.pass.push((x, m, *f));
            }
            plan.take.push((m, n, *f));
            x = n;
        }
        if x < b {
            plan.pass.push((x, b, *f));
        }
        at = at.max(b);
    }
    if at < to {
        plan.plain.push((at, to));
    }
    Some(plan)
}

/// The copy now holds `[a, b)` of `f` at its generation.
pub(crate) fn hold(held: &Held, f: &Final, a: usize, b: usize) {
    let mut h = held.lock();
    // Entries of ranges no longer final go when their start is met again.
    let entry = h.entry(f.start).or_insert_with(|| (f.generation, Vec::new()));
    if entry.0 != f.generation {
        *entry = (f.generation, Vec::new());
    }
    merge(&mut entry.1, a, b);
}

/// Whether a copy that holds `held` has all of `[from, to)` in final ranges
/// at their generation (a refresh would copy and ask nothing): `None` if no
/// final range meets it, `Some(false)` if a part is outside them or not
/// held.
pub(crate) fn all_held(held: &Held, from: usize, to: usize) -> Option<bool> {
    let plan = plan(held, from, to)?;
    Some(plan.take.is_empty() && plan.plain.is_empty())
}

/// A check (`VICTORY_WC_FINAL_CHECK=1`) found `[a, b)` of `f` changed in
/// title memory though it was final: counted, said once, and the range
/// ends.
pub(crate) fn changed_under(f: &Final, a: usize, b: usize) {
    if COUNTS[CHANGED].fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::warn!(
            range = format_args!("{:#x}..{:#x}", f.start, f.end),
            changed = format_args!("{a:#x}..{b:#x}"),
            buffer = format_args!("{:#x}", f.origin),
            "write-combined heap: title memory changed in a final range with no lock seen (said once; counted)"
        );
    }
    end(f.start, f.end);
}

/// Bytes a refresh took from a final range, and passed over.
pub(crate) fn counted(took: usize, passed: usize) {
    if took != 0 {
        COUNTS[TOOK].fetch_add(took as u64, Ordering::Relaxed);
    }
    if passed != 0 {
        COUNTS[PASSED].fetch_add(passed as u64, Ordering::Relaxed);
    }
}

/// The title's events, as `victory_hle::wc_final` counts them.
pub fn event(what: usize) {
    if let Some(c) = COUNTS.get(LOCKS + what) {
        c.fetch_add(1, Ordering::Relaxed);
    }
}

/// [`event`]: a lock that may write, an unlock that made a range final, an
/// unlock that did not, a release.
pub const LOCK: usize = 0;
pub const UNLOCK_FINAL: usize = 1;
pub const UNLOCK_PLAIN: usize = 2;
pub const RELEASE: usize = 3;

const MADE: usize = 0;
const MADE_BYTES: usize = 1;
const REPLACED: usize = 2;
const ENDED: usize = 3;
const TOOK: usize = 4;
const PASSED: usize = 5;
const CHANGED: usize = 6;
const LOCKS: usize = 7;
static COUNTS: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];

/// The line of the 5-second placement lines (`crate::host`).
pub(crate) fn line() {
    if !on() {
        return;
    }
    static LAST: Mutex<Option<(std::time::Instant, u64, [u64; 11])>> = Mutex::new(None);
    let now = std::array::from_fn::<u64, 11, _>(|i| COUNTS[i].load(Ordering::Relaxed));
    let frame = crate::frame::current();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let Some((_, frame_then, then)) = last.replace((std::time::Instant::now(), frame, now)) else { return };
    let frames = frame.saturating_sub(frame_then).max(1) as f64;
    let d = |i: usize| (now[i] - then[i]) as f64 / frames;
    let mb = |i: usize| d(i) / (1 << 20) as f64;
    tracing::info!(
        "write-combined heap (VICTORY_WC_FINAL) per frame: {:.1} ranges made final ({:.2} MB), {:.1} ended; refreshes took {:.2} MB \
         of final ranges and passed over {:.1} MB without asking; the title's write locks {:.1}, unlocks that made a range final {:.1}, \
         that did not {:.1}, releases {:.1}; {} final now; changed under a final range since the start: {} (VICTORY_WC_FINAL_CHECK)",
        d(MADE),
        mb(MADE_BYTES),
        d(ENDED),
        mb(TOOK),
        mb(PASSED),
        d(LOCKS + LOCK),
        d(LOCKS + UNLOCK_FINAL),
        d(LOCKS + UNLOCK_PLAIN),
        d(LOCKS + RELEASE),
        COUNT.load(Ordering::Relaxed),
        now[CHANGED],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_parts_are_the_gaps() {
        assert_eq!(missing(&[], 10, 20), [(10, 20)]);
        assert_eq!(missing(&[(12, 14), (16, 30)], 10, 20), [(10, 12), (14, 16)]);
        assert_eq!(missing(&[(0, 100)], 10, 20), []);
        assert_eq!(missing(&[(0, 11), (19, 25)], 10, 20), [(11, 19)]);
    }

    #[test]
    fn merged_parts_join_what_they_meet() {
        let mut p = vec![(0, 4), (8, 10)];
        merge(&mut p, 4, 8);
        assert_eq!(p, [(0, 10)]);
        merge(&mut p, 20, 30);
        assert_eq!(p, [(0, 10), (20, 30)]);
        merge(&mut p, 15, 16);
        assert_eq!(p, [(0, 10), (15, 16), (20, 30)]);
    }

    /// One test for the whole table: it is process-wide.
    #[test]
    fn a_copy_takes_a_final_range_once_per_generation() {
        HOOKED.store(true, Ordering::Release);
        let held = Held::default();
        // Nothing final: no plan.
        assert!(plan(&held, 0x1000, 0x2000).is_none());
        make(0x1000, 0x1800, 0x1000);
        let p = plan(&held, 0x0800, 0x2000).unwrap();
        assert_eq!(p.plain, [(0x0800, 0x1000), (0x1800, 0x2000)]);
        assert_eq!(p.take.iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(), [(0x1000, 0x1800)]);
        assert!(p.pass.is_empty());
        let f = p.take[0].2;
        hold(&held, &f, 0x1000, 0x1800);
        // Held: passed over, nothing taken.
        let p = plan(&held, 0x1000, 0x1800).unwrap();
        assert!(p.take.is_empty() && p.plain.is_empty());
        assert_eq!(all_held(&held, 0x1200, 0x1400), Some(true));
        assert_eq!(all_held(&held, 0x1200, 0x1900), Some(false));
        // A new generation (an unlock): taken again.
        make(0x1000, 0x1800, 0x1000);
        assert_eq!(all_held(&held, 0x1000, 0x1800), Some(false));
        // A lock ends it: plain again.
        end(0x1400, 0x1500);
        assert!(plan(&held, 0x1000, 0x1800).is_none());
        // A release ends the buffer's ranges.
        make(0x3000, 0x3100, 0x3000);
        make(0x3100, 0x3200, 0x3000);
        end_origin(0x3000);
        assert!(plan(&held, 0x3000, 0x3200).is_none());
        assert!(!touches(0, usize::MAX) || COUNT.load(Ordering::Relaxed) == 0);
        // Our own writes end what they meet.
        make(0x5000, 0x6000, 0x5000);
        written(0x5ff0, 0x20);
        assert!(plan(&held, 0x5000, 0x6000).is_none());
    }
}
