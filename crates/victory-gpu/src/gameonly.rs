//! Which blocks of the title's streamed memory its own code alone reads
//! (`VICTORY_GAME_ONLY=1`, off by default): they are left out of the guards.
//!
//! The title's pager hands out memory by the 64 KiB page, and a resource's
//! map says of every chunk of it whether it is the resource's *virtual* part,
//! which the title's code reads, or its *physical* one, which the card reads.
//! Both lie in one window, side by side, and a guard asks neither: the blocks
//! of virtual chunks under a copy of ours were read-only as the others, and
//! every flag and count of references the title keeps in them faulted, had
//! the block copied and sent up, and guarded again, for bytes no shader reads.
//!
//! What the title says is heard by hooks that only listen
//! (`victory_hle::pieces`): a resource placed, a chunk or a resource's chunks
//! released, a buffer object made. A block is the title's alone while a
//! virtual chunk reaches into it and neither a physical chunk nor a buffer
//! object does. The guards tell it as written once, so that a copy has what
//! was there, and leave it open ([`super::guard`]); as soon as any of that is
//! no longer so, its pages are shown anew or the switch goes off, it is told
//! as written again and guarded as any other ([`super::quiet_end`]).
//!
//! That the maps tell the two parts apart, and what a page of the pager is,
//! is the PengVIn project's finding (GPL-3.0-or-later), which never shows the
//! card the virtual ones. The code here is written anew.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed, Ordering::Release};
use std::sync::Mutex;

use super::{BLOCK, Bits};
use crate::pieces::{Windows, meeting};

/// Whether the blocks of the title's alone are left open now.
pub(crate) fn on() -> bool {
    #[cfg(test)]
    if TEST_ON.load(Relaxed) {
        return true;
    }
    crate::asked_for!("VICTORY_GAME_ONLY")
}

/// For the tests: on, whatever the variable says.
#[cfg(test)]
pub(super) static TEST_ON: AtomicBool = AtomicBool::new(false);

/// Whether the hooks are to be placed for this: the switch is on, or may
/// come on while the title runs.
pub fn wanted() -> bool {
    #[cfg(any(feature = "diagnostics", feature = "ab"))]
    if crate::ab::bit("VICTORY_GAME_ONLY").is_some() {
        return true;
    }
    on()
}

static HOOKED: AtomicBool = AtomicBool::new(false);

/// Every hook is in. (With the hooks there for the geometry's sake and this
/// not asked for, a diagnostics build keeps the books for its counts.)
pub fn hooked() {
    if wanted() || cfg!(feature = "diagnostics") {
        HOOKED.store(true, Release);
    }
    if wanted() {
        tracing::info!("the title's own blocks (VICTORY_GAME_ONLY): streamed memory its code alone reads is left unguarded");
    }
}

/// Whether what the title says is heard.
pub fn heard() -> bool {
    HOOKED.load(Relaxed)
}

/// What is known of the window, by offset in it. Ranges of one kind never
/// overlap.
struct Book {
    /// Of the title's code, of the card, and of buffer objects.
    kinds: [BTreeMap<u64, u64>; 3],
}

const CODE: usize = 0;
const CARD: usize = 1;
const BUFFER: usize = 2;

impl Book {
    const fn new() -> Book {
        Book { kinds: [const { BTreeMap::new() }; 3] }
    }

    fn meets(&self, kind: usize, from: u64, to: u64) -> bool {
        !meeting(&self.kinds[kind], from, to, |&end| end).is_empty()
    }

    /// `[from, to)` is of `kind` from here on, with what of that kind it
    /// meets.
    fn add(&mut self, kind: usize, mut from: u64, mut to: u64) {
        for key in meeting(&self.kinds[kind], from, to, |&end| end) {
            if let Some(end) = self.kinds[kind].remove(&key) {
                (from, to) = (from.min(key), to.max(end));
            }
        }
        self.kinds[kind].insert(from, to);
    }

    /// Nothing of `kind` is known in `[from, to)` any more; what reaches out
    /// of it stays there.
    fn cut(&mut self, kind: usize, from: u64, to: u64) {
        for key in meeting(&self.kinds[kind], from, to, |&end| end) {
            if let Some(end) = self.kinds[kind].remove(&key) {
                if key < from {
                    self.kinds[kind].insert(key, from);
                }
                if end > to {
                    self.kinds[kind].insert(to, end);
                }
            }
        }
    }
}

static BOOK: Mutex<Book> = Mutex::new(Book::new());

/// The blocks, at either window's addresses: the title's alone; and, for the
/// counts, those that hold some of a virtual chunk, of a physical one, of a
/// buffer object.
static ALONE: Bits = Bits::new();
static KINDS: [Bits; 3] = [const { Bits::new() }; 3];

/// How many blocks are the title's alone, at one window.
static ALONE_NOW: AtomicUsize = AtomicUsize::new(0);

/// Since the last line: what the title told (placed virtual chunks and
/// physical ones, releases, buffers made), and of the buffers those that
/// took a block from the title's alone.
static TOLD: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Whether the title's code alone reads `block`, as far as it said.
pub(super) fn alone(block: usize) -> bool {
    ALONE.any(block, block + 1)
}

/// Whether [`alone`] holds for any of `[first, last)`.
pub(super) fn any_alone(first: usize, last: usize) -> bool {
    ALONE_NOW.load(Relaxed) != 0 && ALONE.any(first, last)
}

/// Looks at the blocks of `[from, to)` (offsets in the window) again, with
/// the book held. Those that are the title's alone no more are guarded
/// again before this returns.
fn looked(book: &Book, windows: Windows, from: u64, to: u64) -> usize {
    let size = BLOCK as u64;
    if !windows.cpu.is_multiple_of(size) || !windows.gpu.is_multiple_of(size) {
        return 0;
    }
    let bases = [windows.cpu as usize / BLOCK, windows.gpu as usize / BLOCK];
    let mut lost = Vec::new();
    for block in from / size..to.div_ceil(size) {
        let (a, b) = (block * size, (block + 1) * size);
        let kinds = [CODE, CARD, BUFFER].map(|kind| book.meets(kind, a, b));
        let alone = kinds[CODE] && !kinds[CARD] && !kinds[BUFFER];
        let was = ALONE.any(bases[1] + block as usize, bases[1] + block as usize + 1);
        for base in bases {
            let at = base + block as usize;
            for (bits, &is) in KINDS.iter().zip(&kinds) {
                if is { bits.set(at) } else { bits.clear(at) }
            }
            if alone {
                ALONE.set(at);
            } else {
                ALONE.clear(at);
                if was {
                    lost.push(at);
                }
            }
        }
        match (was, alone) {
            (false, true) => ALONE_NOW.fetch_add(1, Relaxed),
            (true, false) => ALONE_NOW.fetch_sub(1, Relaxed),
            _ => 0,
        };
    }
    // (Under the book's lock: what a later word of the title's makes of the
    // block comes after this. The guards never ask for the book.)
    super::quiet_end(&lost);
    lost.len() / 2
}

/// The offset in the window of title address `at` at either.
fn offset(windows: Windows, at: u64) -> Option<u64> {
    windows.bound(at).map(|at| at - windows.gpu)
}

/// The title placed a resource: `chunks` are its chunks (address, bytes,
/// whether the card's).
pub fn placed(windows: Windows, chunks: impl Iterator<Item = (u64, u64, bool)>) {
    let mut book = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    for (at, len, card) in chunks {
        if len != 0
            && let Some(from) = offset(windows, at)
        {
            let (kind, other) = if card { (CARD, CODE) } else { (CODE, CARD) };
            TOLD[usize::from(card)].fetch_add(1, Relaxed);
            // (A chunk of the other kind there before was let go with no
            // word heard. What buffers were made of a chunk's bytes before
            // it was placed stay: the title may make them first.)
            book.cut(other, from, from + len);
            book.add(kind, from, from + len);
            looked(&book, windows, from, from + len);
        }
    }
}

/// The title is about to give `len` bytes at `at` back to its pager.
pub fn released(windows: Windows, at: u64, len: u64) {
    if let Some(from) = offset(windows, at) {
        let mut book = BOOK.lock().unwrap_or_else(|e| e.into_inner());
        TOLD[2].fetch_add(1, Relaxed);
        let to = from + len.max(1);
        for kind in [CODE, CARD, BUFFER] {
            book.cut(kind, from, to);
        }
        looked(&book, windows, from, to);
    }
}

/// The title made a buffer object over `len` bytes at `at`: the card reads
/// them.
pub fn made(windows: Windows, at: u64, len: u64) {
    if len != 0
        && let Some(from) = offset(windows, at)
    {
        let mut book = BOOK.lock().unwrap_or_else(|e| e.into_inner());
        TOLD[3].fetch_add(1, Relaxed);
        book.add(BUFFER, from, from + len);
        if looked(&book, windows, from, from + len) != 0 {
            TOLD[4].fetch_add(1, Relaxed);
        }
    }
}

/// Since the last line: guarded blocks a write of the title's opened, by what
/// the block is: the title's alone; with a virtual chunk and more; with a
/// physical chunk; with a buffer object alone; none of these.
#[cfg(feature = "diagnostics")]
static FAULTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// A write fault opened `block`.
#[cfg(feature = "diagnostics")]
pub(super) fn fault(block: usize) {
    let is = |kind: usize| KINDS[kind].any(block, block + 1);
    let n = match (is(CODE), is(CARD), is(BUFFER)) {
        (true, false, false) => 0,
        (true, ..) => 1,
        (_, true, _) => 2,
        (_, _, true) => 3,
        _ => 4,
    };
    FAULTS[n].fetch_add(1, Relaxed);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn line(frames: f64) {
    if !heard() {
        return;
    }
    let f = FAULTS.each_ref().map(|n| n.swap(0, Relaxed) as f64 / frames);
    let t = TOLD.each_ref().map(|n| n.swap(0, Relaxed));
    let [quiet, told, ended] = super::quiet_counts();
    tracing::info!(
        "write faults on guards per frame by whose memory it is: {:.0} of the title's code alone, {:.0} of it and the card's, {:.0} of \
         the card's chunks, {:.0} of buffers outside chunks, {:.0} of none of these; the title's alone (VICTORY_GAME_ONLY is {}): {} \
         blocks known, {} left open now, {:.0} told a frame, {} guarded again; heard: {} virtual chunks and {} physical placed, {} \
         releases, {} buffers made ({} on a block of its alone)",
        f[0],
        f[1],
        f[2],
        f[3],
        f[4],
        if on() { "on" } else { "off" },
        ALONE_NOW.load(Relaxed),
        quiet,
        told as f64 / frames,
        ended,
        t[0],
        t[1],
        t[2],
        t[3],
        t[4],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: u64 = BLOCK as u64;

    #[test]
    fn a_book_joins_and_cuts_its_ranges() {
        let mut book = Book::new();
        book.add(CODE, 10, 20);
        book.add(CODE, 15, 30);
        book.add(CODE, 40, 50);
        assert_eq!(book.kinds[CODE], BTreeMap::from([(10, 30), (40, 50)]));
        book.cut(CODE, 12, 45);
        assert_eq!(book.kinds[CODE], BTreeMap::from([(10, 12), (45, 50)]));
        book.cut(CODE, 46, 47);
        assert_eq!(book.kinds[CODE], BTreeMap::from([(10, 12), (45, 46), (47, 50)]));
        assert!(book.meets(CODE, 11, 13) && !book.meets(CODE, 12, 45) && !book.meets(CARD, 0, 100));
    }

    /// A block is the title's alone while nothing else has a part in it, at
    /// both windows.
    #[test]
    fn a_block_is_the_titles_alone_until_the_card_has_a_part_in_it() {
        // (Addresses of nobody's: only the bits are asked.)
        let windows = Windows { cpu: 0x5000_0000_0000, size: 64 * K, gpu: 0x5100_0000_0000 };
        let both = |block: u64| {
            let [a, b] = [windows.cpu, windows.gpu].map(|base| alone(((base + block * K) / K) as usize));
            assert_eq!(a, b, "block {block}: at both windows alike");
            a
        };
        let all = || (0..8).map(both).collect::<Vec<_>>();
        placed(windows, [(windows.cpu, 3 * K, false), (windows.gpu + 3 * K, K, true)].into_iter());
        assert_eq!(all(), [true, true, true, false, false, false, false, false]);
        // A buffer object over part of one.
        made(windows, windows.gpu + K + 100, 8);
        assert_eq!(all()[..4], [true, false, true, false]);
        // A small physical chunk beside a virtual one in a block.
        placed(windows, [(windows.gpu + 2 * K + 4096, 4096, true)].into_iter());
        assert_eq!(all()[..4], [true, false, false, false]);
        // Given back and handed out anew.
        released(windows, windows.gpu, 4 * K);
        assert!(!all().contains(&true));
        placed(windows, [(windows.gpu + K, 2 * K, false)].into_iter());
        assert_eq!(all()[..4], [false, true, true, false]);
        released(windows, windows.cpu + K, K);
        assert_eq!(all()[..4], [false, false, true, false]);
        released(windows, windows.cpu + 2 * K, K);
        assert!(!all().contains(&true));
        // Outside the windows: nothing.
        placed(windows, [(0x1000, K, false)].into_iter());
        assert!(!alone(0x1000 / BLOCK));
    }
}
