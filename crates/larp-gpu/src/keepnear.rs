//! What stays on a small card, and what stays off it.
//!
//! On a card of 6 GB (an RTX 2060, 2026-12-22) the use was 5.9 to 6.4 GB of
//! a budget of 5.1. The system then moves the excess to the PC's memory and
//! the card reads it from there: 4 to 6 GB a second came over the bus, the
//! card said it was 99% busy at 110 W with its own memory 8% busy, and a
//! frame took 85 ms. Two things made it worse than it had to be.
//!
//! **Upload memory lay on the card** ([`upload_heap`]). Where the CPU can map
//! the whole of the card's memory (a large BAR), NVIDIA's driver puts the
//! plain upload heaps of the programs it has that on for there. The account
//! (`crate::hostmem`) had them in the PC's memory, so nothing was given up
//! for them: each time a heap of 64 MB came or went, the card's memory in no
//! pool moved by 64 MB and the PC's did not move. 460 to 530 MB lay there,
//! most of it free room for the next uploads. Shown apart from the game with
//! 8 heaps of 64 MB: in a program named `vodka.exe` all 512 MB were counted
//! on the card, in the same program by another name all in the PC. Memory the
//! CPU caches (write-back) was in the PC under both, so on a small card the
//! upload heaps are made of that.
//!
//! The runtime's word for a large BAR (`GPUUploadHeapSupported`) does not
//! tell: Windows 10 says no there while the driver does it all the same. So
//! the card's size alone decides.
//!
//! What draws read at a high rate ([`near`]: constants, root views, tables)
//! stays in plain upload memory, each buffer committed by itself, so that the
//! driver may still have it on the card. It is 65 to 135 MB; the account has
//! it in the PC's memory.
//!
//! **What is moved out was left to chance** ([`Rank`]). The system cannot see
//! what a list of commands reads; it goes by each allocation's priority. By
//! itself it has committed targets at HIGH, the larger the higher, and
//! everything else at NORMAL, heaps included.
//!
//! On 2026-12-23, after 24 minutes on that card, frames took 350 ms instead
//! of 55 for some seconds at a time, and after 80 minutes for good, with as
//! much memory in use as before and 2 to 7 GB a second going OUT over the
//! bus: work the card writes lay in the PC's memory. What the system does
//! was then looked at apart from the game, with the card 700 MB overfull
//! (Windows 10 22H2, driver 610.47):
//!
//! - Memory made while the card is full can go to the PC's memory at once,
//!   whatever its priority. There it stays: not `Evict` and `MakeResident`,
//!   nor letting go of 1.3 GB of other memory, brought most of it back
//!   within the 6 seconds looked at. Only memory made anew was on the card.
//! - With memory made while there was room, and all kinds of it coming and
//!   going after, the priorities did count: ranked as below, no target and
//!   none of the frame's memory left the card in two runs of three looks;
//!   with the alias pool alone raised, 32 to 64 MB of the frame's did.
//!
//! So on a small card every kind of memory has a rank of its own, from what
//! goes last to what goes first: the alias pool, the other targets, what a
//! frame builds and reads everywhere (ray tracing's structures, the fed
//! heap, its buffers), geometry and title memory (read by every draw), the
//! textures the title makes as objects, and the streamed textures, which the
//! card's caches serve best; of those, heaps of large ones before heaps of
//! small ones. The last two together are more than what is over the budget,
//! so nothing above them has to go.
//!
//! A card with room keeps both as they were: there the driver's choice for
//! upload memory saves a trip over the bus, and nothing is moved out.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::hostmem::{Place, Pool};

/// A card with less memory of its own than this is a small one.
const SMALL_CARD: u64 = 10 << 30;

/// Bytes given a rank since the start (not taken out when they go).
static RANKED: AtomicU64 = AtomicU64::new(0);

/// [`RANKED`], for the log.
pub(crate) fn ranked() -> u64 {
    RANKED.load(Relaxed)
}

/// Whether a card of `dedicated` bytes of its own memory is a small one (0:
/// not known).
fn small(dedicated: u64) -> bool {
    dedicated != 0 && dedicated < SMALL_CARD
}

/// What a switch's value asks for; `None`: by the card.
fn asked(value: Option<&str>) -> Option<bool> {
    match value.map(str::trim) {
        Some("1" | "on") => Some(true),
        Some("0" | "off") => Some(false),
        _ => None,
    }
}

/// The switch `var`, or `by_card` where it says nothing: decided once, with
/// the host. While the host is being made it is off and nothing is decided
/// (asking for the host there would wait for itself).
fn decide(cell: &OnceLock<bool>, var: &str, label: &str, by_card: impl FnOnce(&crate::host::Host) -> bool) -> bool {
    if let Some(&on) = cell.get() {
        return on;
    }
    let Some(host) = crate::host::made_host() else { return false };
    *cell.get_or_init(|| {
        let on = asked(std::env::var(var).ok().as_deref()).unwrap_or_else(|| by_card(host));
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

/// Whether upload memory is kept in the PC's memory (`LARP_UPLOAD_IN_PC`:
/// `1`, `0`; else on a small card).
fn upload_in_pc() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    decide(&ON, "LARP_UPLOAD_IN_PC", "upload memory kept off a small card", |host| small(host.adapter_memory()))
}

/// The heap upload memory is made in: the PC's memory for certain, or a
/// plain upload heap, which the driver may put on the card.
pub(crate) fn upload_heap() -> D3D12_HEAP_PROPERTIES {
    upload_properties(upload_in_pc())
}

/// The plain upload heap for a buffer of `pool`, where draws read that at a
/// high rate and the shared upload heaps are kept off the card: the buffer is
/// to be committed in it by itself. `None`: as every other upload buffer.
pub(crate) fn near(pool: Pool) -> Option<D3D12_HEAP_PROPERTIES> {
    (read_by_draws(pool) && upload_in_pc()).then(|| upload_properties(false))
}

/// Constants, root views and tables. Staging is read once, by a copy.
fn read_by_draws(pool: Pool) -> bool {
    matches!(pool, Pool::Bind)
}

fn upload_properties(in_pc: bool) -> D3D12_HEAP_PROPERTIES {
    if in_pc {
        D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        }
    } else {
        D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() }
    }
}

/// What memory on the card is for, as to when it is moved out: the first is
/// moved out last. The system's own values are NORMAL 0x78000000 and HIGH
/// 0xa0010000; any value between two of its names is allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// Streamed textures' heaps, by the shim's pool: large mips first.
    Streamed(u8),
    /// Geometry and host copies of title memory: read by every draw.
    Read,
    /// What a frame builds and reads everywhere.
    Frame,
    /// Textures the card writes, in memory of their own.
    Target,
    /// The alias pool: the title's targets.
    Alias,
}

impl Rank {
    /// The priority of an object of `bytes`. As the system does it for
    /// targets, the larger of two of a rank is kept longer: it takes longer
    /// to bring back.
    fn priority(self, bytes: u64) -> D3D12_RESIDENCY_PRIORITY {
        let base = match self {
            Rank::Streamed(order) => 0x6000_0000 + (i32::from(order) << 16),
            Rank::Read => 0x8400_0000_u32 as i32,
            Rank::Frame => 0x9000_0000_u32 as i32,
            Rank::Target | Rank::Alias => D3D12_RESIDENCY_PRIORITY_HIGH.0,
        };
        let by_size = if self == Rank::Alias { 0xffff } else { (bytes / 10_000_000).min(0xfffe) as i32 };
        D3D12_RESIDENCY_PRIORITY(base | by_size)
    }
}

/// The rank of what `pool` holds; `None`: left to the system. The system
/// gives a texture that is only read NORMAL, which is between geometry and
/// the streamed textures (`crate::resource::idle` moves idle ones lower).
/// The streamed textures' heaps get theirs from [`streamed_priorities`],
/// the alias pool's from [`alias_pool_priority`].
fn rank_of(pool: Pool, flags: D3D12_RESOURCE_FLAGS) -> Option<Rank> {
    match pool {
        Pool::Textures => {
            let written = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
                | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL
                | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
            (flags.0 & written.0 != 0).then_some(Rank::Target)
        }
        Pool::FrameGen | Pool::Sharpen | Pool::RayReconstruction => Some(Rank::Target),
        Pool::RayTracing | Pool::FedHeap | Pool::Bind => Some(Rank::Frame),
        Pool::Geometry | Pool::Copies => Some(Rank::Read),
        Pool::AliasPool | Pool::Streamed | Pool::Upload | Pool::ReadBack | Pool::Diagnostics => None,
    }
}

/// Whether the empty spare heap for the buffers a frame makes is kept when
/// the card is full (`LARP_KEEP_FRAME_HEAP`: `1`, `0`; else on a small card).
/// Let go, it is made again for the next burst, on a full card, and the
/// frame's buffers then lie in the PC's memory for as long as one is in it.
pub(crate) fn keep_frame_heap() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    decide(&ON, "LARP_KEEP_FRAME_HEAP", "the frame's spare heap stays on a small card", |host| small(host.adapter_memory()))
}

/// Whether memory on the card is ranked (`LARP_RESIDENCY_RANKS`: `1`, `0`;
/// else on a small card).
fn ranking() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    decide(&ON, "LARP_RESIDENCY_RANKS", "what leaves a small card first is ranked", |host| small(host.adapter_memory()))
}

/// The priority of an alias pool's heap that is to be moved out last.
pub(crate) fn alias_pool_priority() -> D3D12_RESIDENCY_PRIORITY {
    if ranking() { Rank::Alias.priority(0) } else { D3D12_RESIDENCY_PRIORITY_HIGH }
}

/// The priorities of the streamed textures' heaps, by the pools of
/// `d3d12ma/shim.cpp` (`Heaps::pools`: medium, targets, on 4 KiB, large,
/// largest); 0: left to the system.
pub(crate) fn streamed_priorities() -> [i32; 5] {
    if !ranking() {
        return [0; 5];
    }
    [Rank::Streamed(2), Rank::Target, Rank::Streamed(3), Rank::Streamed(1), Rank::Streamed(0)].map(|r| r.priority(0).0)
}

/// `resource`, made committed for `pool`, gets its rank.
pub(crate) fn resource(pool: Pool, place: Place, flags: D3D12_RESOURCE_FLAGS, bytes: u64, resource: &ID3D12Resource) {
    if place == Place::Card && let Some(rank) = rank_of(pool, flags) && ranking() {
        give(resource, rank, bytes);
    }
}

/// `heap`, used whole by `pool`, gets its rank.
pub(crate) fn heap(pool: Pool, place: Place, bytes: u64, heap: &ID3D12Heap) {
    resource_or_heap(rank_of(pool, D3D12_RESOURCE_FLAG_NONE), place, bytes, heap);
}

/// `heap`, one that `crate::heaps` cuts pieces from on the card, gets its
/// rank: streamed geometry's, or that of the buffers a frame makes and of
/// ray tracing's structures.
pub(crate) fn heap_of_pieces(geometry: bool, bytes: u64, heap: &ID3D12Heap) {
    resource_or_heap(Some(if geometry { Rank::Read } else { Rank::Frame }), Place::Card, bytes, heap);
}

fn resource_or_heap(rank: Option<Rank>, place: Place, bytes: u64, object: &impl Interface) {
    if place == Place::Card && let Some(rank) = rank && ranking() {
        give(object, rank, bytes);
    }
}

/// A committed resource or a heap: nothing else has a priority of its own.
fn give(object: &impl Interface, rank: Rank, bytes: u64) {
    let Some(host) = crate::host::made_host() else { return };
    let (Ok(device), Ok(pageable)) = (host.device.cast::<ID3D12Device1>(), object.cast::<ID3D12Pageable>()) else {
        return;
    };
    let objects = [Some(pageable)];
    let priorities = [rank.priority(bytes)];
    // SAFETY: one live object and its priority.
    match unsafe { device.SetResidencyPriority(1, objects.as_ptr(), priorities.as_ptr()) } {
        Ok(()) => {
            RANKED.fetch_add(bytes, Relaxed);
        }
        Err(error) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(%error, ?rank, bytes, "residency: a rank was not taken (said once)"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_is_on_off_or_left_to_the_card() {
        assert_eq!(asked(None), None);
        assert_eq!(asked(Some("auto")), None);
        assert_eq!(asked(Some("1 ")), Some(true));
        assert_eq!(asked(Some("0")), Some(false));
        assert_eq!(asked(Some("off")), Some(false));
    }

    #[test]
    fn a_card_of_unknown_size_is_not_small() {
        assert!(!small(0));
        assert!(small(6 << 30));
        assert!(small(8 << 30));
        assert!(!small(12 << 30));
    }

    #[test]
    fn upload_memory_off_the_card_is_cached_system_memory() {
        let pc = upload_properties(true);
        assert_eq!(pc.Type, D3D12_HEAP_TYPE_CUSTOM);
        assert_eq!(pc.CPUPageProperty, D3D12_CPU_PAGE_PROPERTY_WRITE_BACK);
        assert_eq!(pc.MemoryPoolPreference, D3D12_MEMORY_POOL_L0);
        assert_eq!(crate::hostmem::place_of(&pc), Place::Pc);
        let plain = upload_properties(false);
        assert_eq!(plain.Type, D3D12_HEAP_TYPE_UPLOAD);
        assert_eq!(crate::hostmem::place_of(&plain), Place::Pc);
    }

    #[test]
    fn only_what_draws_read_stays_near() {
        assert!(read_by_draws(Pool::Bind));
        for staged in [Pool::Upload, Pool::Copies, Pool::Textures, Pool::RayTracing] {
            assert!(!read_by_draws(staged));
        }
    }

    fn value(rank: Rank, bytes: u64) -> u32 {
        rank.priority(bytes).0 as u32
    }

    #[test]
    fn every_kind_of_memory_has_its_rank() {
        let none = D3D12_RESOURCE_FLAG_NONE;
        assert_eq!(rank_of(Pool::Textures, none), None);
        assert_eq!(rank_of(Pool::Textures, D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS), None);
        for written in [
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ] {
            assert_eq!(rank_of(Pool::Textures, written), Some(Rank::Target));
        }
        for built in [Pool::RayTracing, Pool::FedHeap, Pool::Bind] {
            assert_eq!(rank_of(built, none), Some(Rank::Frame));
        }
        for read in [Pool::Geometry, Pool::Copies] {
            assert_eq!(rank_of(read, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS), Some(Rank::Read));
        }
        for elsewhere in [Pool::AliasPool, Pool::Streamed, Pool::Upload, Pool::ReadBack] {
            assert_eq!(rank_of(elsewhere, none), None);
        }
    }

    #[test]
    fn no_size_lifts_memory_into_the_next_rank() {
        let normal = D3D12_RESIDENCY_PRIORITY_NORMAL.0 as u32;
        let huge = 64 << 30;
        let mut last = D3D12_RESIDENCY_PRIORITY_LOW.0 as u32;
        for order in 0..4 {
            let streamed = Rank::Streamed(order);
            assert!(last < value(streamed, 0));
            last = value(streamed, huge);
        }
        assert!(last < normal && normal < value(Rank::Read, 0));
        assert!(value(Rank::Read, huge) < value(Rank::Frame, 0));
        assert!(value(Rank::Frame, huge) < value(Rank::Target, 0));
        assert!(value(Rank::Target, u64::MAX) < value(Rank::Alias, 0));
        assert!(value(Rank::Alias, huge) < D3D12_RESIDENCY_PRIORITY_MAXIMUM.0 as u32);
    }

    #[test]
    fn a_larger_target_ranks_as_the_system_has_it() {
        // HIGH, and one more for each 10 MB.
        assert_eq!(value(Rank::Target, 0), 0xa001_0000);
        assert_eq!(value(Rank::Target, 25_000_000), 0xa001_0002);
    }
}
