//! The card fetches what changed of title memory itself (`VICTORY_CARD_FETCH=1`, off by default;
//! turned on and off by `VICTORY_AB`): the long runs of a copy in the card's memory that go up
//! are copied by the card straight out of the title's memory, through a buffer placed over our
//! own view of the section run that holds them (`crate::inplace::place_run`), not out of the
//! copy's CPU side through memory of the submission's own ([`super::send`]).
//!
//! Why: in the city 23 of the ~26 MB sent up a frame come from the title's one graphics heap
//! (run 16920, 2026-12-18), every byte of it copied by the CPU once more, into send memory, on
//! the submitting thread; the card copies out of title memory at full bus speed (12 GB/s,
//! measured 2026-12-19). It is the PengVIn project's way of fetching from title memory
//! (GPL-3.0-or-later; written anew here), with copies where it has shaders read: on this card a
//! shader reading the PC's memory is some 100 times slower.
//!
//! When: the card copies when it comes to the submission, not when the submission is prepared.
//! For what the title's CPU writes that is as on the console, where the card reads the title's
//! memory when it runs: the title does not write what a submission still in the air reads, and
//! its fences are set only once the card has run it (`crate::host::late_signal`). It is not so
//! for what we write into title memory ahead of the card: the title's own buffer copies, done by
//! the CPU as a later submission is prepared, and what shaders wrote, put back. Pages either has
//! ever written (`crate::watch::ours_ever`) go up as before. What is left: a page's first such
//! write can come while a submission that fetches it is in the air, which then sees it; those are
//! counted on the frame-rate line ([`noted`]).
//!
//! Not for copies whose card side keeps shaders' stores between the dwords the title changed
//! (`Shadow::sends_whole_ranges`), nor for memory that is not one run of an importable section.
//! The copies' CPU sides are refreshed as before: other steps read them.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use super::Host;
use crate::shadow::Shadow;

const K64: u64 = 64 << 10;

/// The most bytes of title memory opened for fetches: their pages are locked into the PC's
/// memory while they stand.
const MOST_BYTES: u64 = 1 << 30;

/// Whether the card fetches now.
pub(super) fn on() -> bool {
    #[cfg(test)]
    if TEST_ON.load(Ordering::Relaxed) {
        return true;
    }
    crate::asked_for!("VICTORY_CARD_FETCH")
}

#[cfg(test)]
pub(super) static TEST_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether our writes ahead of the card are noted ([`noted`]): the switch is on, or
/// `VICTORY_AB` may turn it on.
pub(crate) fn wanted() -> bool {
    #[cfg(test)]
    if TEST_ON.load(Ordering::Relaxed) {
        return true;
    }
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| {
        #[cfg(any(feature = "diagnostics", feature = "ab"))]
        if crate::ab::bit("VICTORY_CARD_FETCH").is_some() {
            return true;
        }
        on()
    })
}

/// A run of a section the title shows, as a buffer the card copies out of.
pub(super) struct Source {
    /// The title addresses the run is shown at.
    start: u64,
    end: u64,
    placed: crate::inplace::Placed,
}

// SAFETY: D3D12 objects are free-threaded; our view is unmapped by whoever drops the last holder.
unsafe impl Send for Source {}
// SAFETY: as above; nothing in it changes after it is made.
unsafe impl Sync for Source {}

impl Source {
    pub(super) fn buffer(&self) -> &ID3D12Resource {
        &self.placed.buffer
    }
}

/// One long run the card copies out of title memory.
pub(super) struct Fetch {
    /// Which of the submission's copies, and the offset in it.
    pub(super) copy: usize,
    pub(super) at: u64,
    pub(super) source: Arc<Source>,
    /// The offset in the source's buffer, and the bytes.
    pub(super) from: u64,
    pub(super) len: u64,
}

struct Sources {
    open: Vec<Arc<Source>>,
    /// 64 KiB blocks no run could be opened over, until the title shows something else there.
    refused: Vec<(u64, u64)>,
}

static SOURCES: Mutex<Sources> = Mutex::new(Sources { open: Vec::new(), refused: Vec::new() });

/// The lowest start and highest end of what [`SOURCES`] holds (both 0: nothing), for [`forget`],
/// which every change of the title's mappings calls.
static BOUNDS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Since the last line: bytes fetched and runs; bytes of long runs sent as before because we or
/// shaders wrote a page of them ahead of the card, and because no run of a section was there to
/// fetch from; first writes of ours ahead of the card into pages of the runs open. Since the
/// start: runs of sections opened, their bytes, forgotten, refused.
static STATS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

fn count(which: usize, n: u64) {
    STATS[which].fetch_add(n, Ordering::Relaxed);
}

fn bounds(s: &Sources) {
    let ranges = s.open.iter().map(|o| (o.start, o.end)).chain(s.refused.iter().copied());
    let (lo, hi) = ranges.fold((u64::MAX, 0), |(lo, hi), (a, b)| (lo.min(a), hi.max(b)));
    BOUNDS[0].store(if hi == 0 { 0 } else { lo }, Ordering::Relaxed);
    BOUNDS[1].store(hi, Ordering::Relaxed);
}

/// The title shows something else at `[at, at + len)`, or nothing: the runs open there are let
/// go (submissions in the air hold theirs until they have run), and their refusals forgotten.
pub(crate) fn forget(at: usize, len: usize) {
    let (at, end) = (at as u64, (at as u64).saturating_add(len as u64));
    let hi = BOUNDS[1].load(Ordering::Relaxed);
    if hi == 0 || hi <= at || BOUNDS[0].load(Ordering::Relaxed) >= end {
        return;
    }
    let mut s = SOURCES.lock().unwrap_or_else(|e| e.into_inner());
    let before = s.open.len();
    s.open.retain(|o| o.end <= at || o.start >= end);
    count(8, (before - s.open.len()) as u64);
    s.refused.retain(|r| r.1 <= at || r.0 >= end);
    bounds(&s);
}

/// Our CPU writes `[at, at + len)` of title memory ahead of the card (`crate::host::copy_mapped`).
pub(crate) fn noted(at: usize, len: usize) {
    if !wanted() {
        return;
    }
    let new = crate::watch::ours_wrote(at, len);
    if new == 0 {
        return;
    }
    let (from, to) = (at as u64, (at + len) as u64);
    let hi = BOUNDS[1].load(Ordering::Relaxed);
    if hi != 0 && from < hi && to > BOUNDS[0].load(Ordering::Relaxed) {
        let s = SOURCES.lock().unwrap_or_else(|e| e.into_inner());
        if s.open.iter().any(|o| o.start < to && from < o.end) {
            count(4, new as u64);
        }
    }
}

/// The source holding title memory `[at, at + len)`, opened if needed, and the offset of `at`
/// in its buffer.
fn source_for(host: &Host, at: u64, len: u64) -> Option<(Arc<Source>, u64)> {
    let end = at + len;
    let mut s = SOURCES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(o) = s.open.iter().find(|o| o.start <= at && at < o.end) {
        // (A run that goes past the end of the one it begins in goes as before.)
        return (end <= o.end).then(|| (o.clone(), at - o.start + o.placed.bias));
    }
    if s.refused.iter().any(|r| r.0 <= at && at < r.1) {
        return None;
    }
    let block = at & !(K64 - 1);
    let open: u64 = s.open.iter().map(|o| o.end - o.start).sum();
    let made = crate::inplace::place_run(&host.device, block as usize, K64 as usize)
        .and_then(|(start, bytes, placed)| {
            if open + bytes > MOST_BYTES {
                return Err(format!("{} MB open already", open >> 20));
            }
            Ok(Arc::new(Source { start, end: start + bytes, placed }))
        });
    let found = match made {
        Ok(source) => {
            count(6, 1);
            count(7, source.end - source.start);
            tracing::info!(
                start = format_args!("{:#x}", source.start),
                bytes = source.end - source.start,
                "the card fetches out of title memory (VICTORY_CARD_FETCH): a run of a section opened for it"
            );
            s.open.push(source.clone());
            (end <= source.end).then(|| (source.clone(), at - source.start + source.placed.bias))
        }
        Err(why) => {
            let n = STATS[9].fetch_add(1, Ordering::Relaxed);
            if n < 8 || n.is_power_of_two() {
                tracing::info!(
                    at = format_args!("{block:#x}"),
                    why,
                    "the card fetches out of title memory (VICTORY_CARD_FETCH): not here, sent up as before"
                );
            }
            s.refused.push((block, block + K64));
            None
        }
    };
    bounds(&s);
    found
}

/// Of the ranges `ranges` that copy number `copy` of a submission sends up, the long runs the
/// card fetches itself go to `out`; the ranges left, if any went.
pub(super) fn split(host: &Host, copy: usize, shadow: &Shadow, ranges: &[(usize, usize)], out: &mut Vec<Fetch>) -> Option<Vec<(usize, usize)>> {
    if ranges.is_empty() || !shadow.sends_whole_ranges() {
        return None;
    }
    let base = shadow.span().0;
    split_with(ranges, |a, len| {
        let at = base + a as u64;
        if crate::watch::ours_ever(at as usize, len) {
            count(2, len as u64);
            return false;
        }
        let Some((source, from)) = source_for(host, at, len as u64) else {
            count(3, len as u64);
            return false;
        };
        count(0, len as u64);
        count(1, 1);
        out.push(Fetch { copy, at: a as u64, source, from, len: len as u64 });
        true
    })
}

/// [`split`]'s walk: `fetch(offset, bytes)` of each long run says whether it went.
fn split_with(ranges: &[(usize, usize)], mut fetch: impl FnMut(usize, usize) -> bool) -> Option<Vec<(usize, usize)>> {
    let mut kept: Option<Vec<(usize, usize)>> = None;
    for (i, &(a, b)) in ranges.iter().enumerate() {
        let len = b.saturating_sub(a);
        let went = len > 0 && !super::send::short(a, len) && fetch(a, len);
        match (&mut kept, went) {
            (None, false) => {}
            (None, true) => kept = Some(ranges[..i].to_vec()),
            (Some(k), false) => k.push((a, b)),
            (Some(_), true) => {}
        }
    }
    kept
}

/// The frame-rate line's companion, while the card fetches or has.
pub(super) fn line(frames: f64) {
    let s: Vec<u64> = (0..5).map(|i| STATS[i].swap(0, Ordering::Relaxed)).collect();
    if s.iter().all(|&n| n == 0) && !on() {
        return;
    }
    let mb = |b: u64| b as f64 / 1e6 / frames;
    tracing::info!(
        "the card's fetches out of title memory per frame (VICTORY_CARD_FETCH is {}): {:.2} MB in {:.0} runs; long runs sent up as \
         before: {:.2} MB in pages we or shaders wrote ahead of the card, {:.2} MB with no run of a section to fetch from; {:.1} first \
         writes of ours ahead of the card into pages that may be fetched (a submission in the air may have seen them); since the \
         start: {} runs of sections opened ({} MB), {} let go, {} blocks refused",
        if on() { "on" } else { "off" },
        mb(s[0]),
        s[1] as f64 / frames,
        mb(s[2]),
        mb(s[3]),
        s[4] as f64 / frames,
        STATS[6].load(Ordering::Relaxed),
        STATS[7].load(Ordering::Relaxed) >> 20,
        STATS[8].load(Ordering::Relaxed),
        STATS[9].load(Ordering::Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::split_with;

    /// Long runs the card can fetch leave the ranges; short runs of whole words (pairs of one
    /// dispatch) and those it cannot stay, in their order.
    #[test]
    fn fetched_runs_leave_the_ranges_and_the_rest_stay_in_order() {
        let ranges = [(0, 16), (64, 4096), (8192, 8195), (12288, 65536), (70000, 70256), (80000, 90000)];
        // Nothing fetched: the ranges as they were.
        assert_eq!(split_with(&ranges, |_, _| false), None);
        let mut asked = Vec::new();
        let kept = split_with(&ranges, |a, len| {
            asked.push((a, len));
            a != 80000
        });
        // Not asked: (0, 16) and (70000, 70256), words that go as pairs.
        assert_eq!(asked, [(64, 4032), (8192, 3), (12288, 53248), (80000, 10000)]);
        assert_eq!(kept.unwrap(), [(0, 16), (70000, 70256), (80000, 90000)]);
        // All fetched but the pairs.
        assert_eq!(split_with(&ranges, |_, _| true).unwrap(), [(0, 16), (70000, 70256)]);
        assert_eq!(split_with(&[(64, 4096)], |_, _| true).unwrap(), []);
    }
}
