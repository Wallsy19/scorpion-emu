//! The card's memory held by host textures, counted by kind as they are made
//! and let go, for a line every 10 seconds after the memory line
//! ([`rendered_line`]): the host copies the host renders to or writes
//! (colour targets, depth, unordered access textures, the colour twins of
//! depth, aliased targets, the upscaling's) and the copies of textures the
//! title fills outside the texture blocks, set against the card's "rest".
//!
//! The rest (what DXGI counts in use, less the texture blocks and the copies'
//! card sides: `crate::residency`) grew from 517 MB to 2,967 MB over two
//! hours of run 63, and nothing in a release build said what it was. In run
//! 62 (diagnostics) the host copies of title textures the host writes grew
//! from 79 (206 MB) to 1,090 (1,750 MB) while the title made 1,274 such
//! textures and released 88: each gets a copy of its own the first time it is
//! used, kept until the title releases the texture, where the console puts
//! many of them in the same memory (`crate::alias_rt`). Atomic counters
//! only: a few adds when a host texture is made, told its kind or let go.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{HostTexture, ResourceDesc};

/// What a host texture is ([`HostTexture::census`]): "other" until it is
/// told ([`set_kind`]).
pub(super) const OTHER: u8 = 0;
const TARGET: u8 = 1;
const DEPTH: u8 = 2;
const UNORDERED: u8 = 3;
pub(super) const TWIN: u8 = 4;
const ALIASED: u8 = 5;
const UPSCALING: u8 = 6;
/// Copies of textures the title fills: outside the texture blocks, and in
/// them (counted in the blocks already).
const FILLED_APART: u8 = 7;
const FILLED_IN_BLOCKS: u8 = 8;
const KIND_COUNT: usize = 9;

/// Host textures alive by kind: how many, and their bytes.
static ALIVE: [[AtomicU64; 2]; KIND_COUNT] =
    [const { [const { AtomicU64::new(0) }; 2] }; KIND_COUNT];

/// Host copies the host renders to or writes (`TARGET` to `UPSCALING`),
/// since the start: made, and let go.
static MADE_GONE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn rendered(kind: u8) -> bool {
    (TARGET..=UPSCALING).contains(&kind)
}

fn index(kind: u8) -> usize {
    usize::from(kind).min(KIND_COUNT - 1)
}

fn shift(from: u8, to: u8, bytes: u64) {
    ALIVE[index(from)][0].fetch_sub(1, Relaxed);
    ALIVE[index(from)][1].fetch_sub(bytes, Relaxed);
    ALIVE[index(to)][0].fetch_add(1, Relaxed);
    ALIVE[index(to)][1].fetch_add(bytes, Relaxed);
}

/// A host texture of `bytes` was made: "other" until told what it is.
pub(super) fn born(bytes: u64) {
    ALIVE[index(OTHER)][0].fetch_add(1, Relaxed);
    ALIVE[index(OTHER)][1].fetch_add(bytes, Relaxed);
}

/// A host texture of `kind` and `bytes` was let go.
pub(super) fn died(kind: u8, bytes: u64) {
    ALIVE[index(kind)][0].fetch_sub(1, Relaxed);
    ALIVE[index(kind)][1].fetch_sub(bytes, Relaxed);
    if rendered(kind) {
        MADE_GONE[1].fetch_add(1, Relaxed);
    }
}

/// Host texture `texture`, just made, is of `kind`.
pub(super) fn set_kind(texture: &HostTexture, kind: u8) {
    let old = texture.census.swap(kind, Relaxed);
    if old != kind {
        shift(old, kind, texture.bytes);
        if old == OTHER && rendered(kind) {
            MADE_GONE[0].fetch_add(1, Relaxed);
        }
    }
}

/// The kind of `host`, the host copy of a title texture described by `desc`
/// (its `filled` already said).
pub(super) fn kind_of(desc: &ResourceDesc, host: &HostTexture) -> u8 {
    const TARGET_FLAG: u32 = 1;
    const DEPTH_FLAG: u32 = 2;
    const UNORDERED_FLAG: u32 = 4;
    if host.filled {
        if crate::pool::is_pooled(&host.texture) {
            FILLED_IN_BLOCKS
        } else {
            FILLED_APART
        }
    } else if host.aliased_rt.is_some() {
        ALIASED
    } else if desc.flags & DEPTH_FLAG != 0 {
        DEPTH
    } else if desc.flags & TARGET_FLAG != 0 {
        TARGET
    } else if desc.flags & UNORDERED_FLAG != 0 {
        UNORDERED
    } else {
        OTHER
    }
}

/// A texture of an upscaling (`crate::streamline`): counted as the
/// upscaling's from now on, if it is a target, depth or unordered access
/// copy.
pub(crate) fn note_upscaling(texture: &HostTexture) {
    let old = texture.census.load(Relaxed);
    if matches!(old, TARGET | DEPTH | UNORDERED)
        && texture
            .census
            .compare_exchange(old, UPSCALING, Relaxed, Relaxed)
            .is_ok()
    {
        shift(old, UPSCALING, texture.bytes);
    }
}

/// Every 10 seconds, after the memory line (`crate::host`'s sweep, once a
/// second): host textures by kind, and how much of the card's rest they are.
/// `video` is the card's memory as the sweep read it (budget, in use, ...).
pub(crate) fn rendered_line(video: Option<[u64; 4]>) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    let last = LAST.load(Relaxed);
    if now.saturating_sub(last) < 10_000
        || LAST.compare_exchange(last, now, Relaxed, Relaxed).is_err()
    {
        return;
    }
    let n = |kind: u8| ALIVE[index(kind)][0].load(Relaxed);
    let mb = |kind: u8| ALIVE[index(kind)][1].load(Relaxed) >> 20;
    // Aliased targets have no bytes of their own: the pool's are theirs.
    let pool = crate::alias_rt::allocated_bytes();
    // The rest as `crate::residency` counts it: in use, less the texture
    // blocks and the copies' card sides. Copies cut from the blocks are in
    // those, so not in what these copies explain of it.
    let [big, small] = crate::pool::card_blocks();
    let [buffers, twins, windows, arenas] = crate::shadow::card_kinds();
    let used = video.map_or(0, |[_, used, ..]| used);
    let rest = used.saturating_sub(big[0] + small[0] + buffers + twins + windows + arenas);
    let own = [OTHER, TARGET, DEPTH, UNORDERED, TWIN, UPSCALING, FILLED_APART]
        .iter()
        .map(|&kind| ALIVE[index(kind)][1].load(Relaxed))
        .sum::<u64>()
        + pool;
    tracing::info!(
        "host copies the host renders to or writes, by kind: colour targets {} ({} MB), depth {} ({} MB), unordered access {} ({} MB), \
         colour twins of depth {} ({} MB), aliased targets {} (their pool {} MB), upscaling and frame generation {} ({} MB), other {} ({} MB); \
         {} made and {} let go since the start; title textures the host writes: {} made, {} released by the title; \
         copies of textures the title fills outside the texture blocks {} ({} MB), in them {} ({} MB); \
         of the card's rest {} MB these copies are {} MB, the other {} MB (swap chain, the upscaling's own, twins' through buffers, the driver)",
        n(TARGET),
        mb(TARGET),
        n(DEPTH),
        mb(DEPTH),
        n(UNORDERED),
        mb(UNORDERED),
        n(TWIN),
        mb(TWIN),
        n(ALIASED),
        pool >> 20,
        n(UPSCALING),
        mb(UPSCALING),
        n(OTHER),
        mb(OTHER),
        MADE_GONE[0].load(Relaxed),
        MADE_GONE[1].load(Relaxed),
        super::TARGET_TEXTURES[0].load(Relaxed),
        super::TARGET_TEXTURES[1].load(Relaxed),
        n(FILLED_APART),
        mb(FILLED_APART),
        n(FILLED_IN_BLOCKS),
        mb(FILLED_IN_BLOCKS),
        rest >> 20,
        own >> 20,
        rest.saturating_sub(own) >> 20,
    );
}
