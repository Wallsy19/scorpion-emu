//! Gives the card memory of shaders that no draw has used for minutes back to
//! the driver, for the next shaders (`LARP_SHADER_ROOM=1`).
//!
//! NVIDIA's driver puts a shader on the card at the first bind of a pipeline
//! that holds it, and keeps it there while any pipeline that holds it lives.
//! Every host pipeline is kept for the run ([`super::shared`]), so that memory
//! only grew: 605 MB in no pool after 8 minutes of play and 1,006 MB after 150,
//! in step with the first binds (2,908 to 5,011), on a 6 GB card that was over
//! its budget from the start.
//!
//! What the driver does was measured without the title (RTX 2060, 610.47):
//! - A released pipeline's memory stays with the process, but the next
//!   pipelines take its place: 900 used, 600 of them let go and 600 others made
//!   and used came to the 38.4 MB the 900 took, against 57.9 MB without.
//! - A copy made while the old pipeline lives shares its shaders, and so does
//!   another pipeline of the same shaders, drawn or not: nothing is given back.
//!   `Evict` does nothing for a pipeline.
//!
//! So a shader's pipelines go together or not at all: once none of them has
//! been bound for [`Settings::idle`], all are let go, and then all are made
//! again from their cached blobs. Not bound yet, the new ones take no memory on
//! the card, and a draw that needs one finds it made. This happens on a thread
//! of its own, below normal priority, for [`EACH_SECOND`] a second, and only
//! while the card's use is over its target.
//!
//! A draw that asks in the moments between makes its pipeline itself
//! ([`HostPipeline::live`]), as at a first draw from a blob.
//!
//! Needs the first binds' lock (`LARP_PSO_FIRST_BIND_LOCK`, on by default),
//! which is what knows of a first bind.

use std::collections::HashMap;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::Interface;

use super::super::host::LivePso;
use super::{HostPipeline, Pending, bulk_building, startup_active};

/// How long its work may take in a second; a group begun is finished.
const EACH_SECOND: Duration = Duration::from_millis(40);

/// The most pipelines let go at once. A shader that more of them hold stays.
const MOST: usize = 128;

/// How often it says what it did.
const SAID_EVERY: Duration = Duration::from_secs(60);

/// How many pipelines that stay, or did not come back, are named in the log.
const SAID_EACH: u64 = 12;

struct Settings {
    /// Seconds of play without a bind after which a pipeline is idle.
    idle: u32,
}

/// `LARP_SHADER_ROOM=1` turns it on, `LARP_SHADER_ROOM_S` sets the seconds
/// (120, at least 10).
fn settings() -> Option<&'static Settings> {
    static SET: OnceLock<Option<Settings>> = OnceLock::new();
    SET.get_or_init(|| {
        let var = |name| std::env::var(name).ok();
        parse(var("LARP_SHADER_ROOM").as_deref(), var("LARP_SHADER_ROOM_S").as_deref())
    })
    .as_ref()
}

fn parse(on: Option<&str>, idle: Option<&str>) -> Option<Settings> {
    (on.map(str::trim) == Some("1")).then(|| Settings {
        idle: idle.and_then(|s| s.trim().parse().ok()).unwrap_or(120u32).max(10),
    })
}

/// Seconds in which frames were drawn ([`second`]); 0 while this is off. Not
/// the clock's: after the PC slept, no thread is found idle in mid-bind.
static TICK: AtomicU32 = AtomicU32::new(0);

/// An object draws use, which can be let go and made again under them.
///
/// [`Kept::get`] marks it used and then reads it; [`Kept::take`] takes it out
/// and then looks at the mark (both sequentially consistent). So one of the two
/// sees the other: either the taker finds the mark and puts it back, or the
/// reader finds it gone and makes another. A reader holds what it got for the
/// length of one bind, far less than the idle time that comes before a take.
pub(crate) struct Kept<T> {
    object: AtomicPtr<T>,
    /// The [`TICK`] it was last asked for in.
    used: AtomicU32,
    /// Held to make another, or to put it back.
    turn: Mutex<()>,
    /// The tick after which another try to make it is due, after one failed.
    failed: AtomicU32,
}

impl<T> Kept<T> {
    pub(crate) fn new(object: T) -> Self {
        Self {
            object: AtomicPtr::new(Box::into_raw(Box::new(object))),
            used: AtomicU32::new(0),
            turn: Mutex::new(()),
            failed: AtomicU32::new(0),
        }
    }

    /// The object for a bind now, or `None` while it is let go.
    #[inline]
    pub(crate) fn get(&self) -> Option<&T> {
        self.get_at(TICK.load(Ordering::Relaxed))
    }

    #[inline]
    fn get_at(&self, tick: u32) -> Option<&T> {
        // Written once a second at most, not at every bind of it.
        if self.used.load(Ordering::Relaxed) != tick {
            self.used.swap(tick, Ordering::SeqCst);
        }
        // SAFETY: taken out only when unused for the idle time (see above).
        unsafe { self.object.load(Ordering::SeqCst).as_ref() }
    }

    /// The object without marking it used: for the thread that takes them.
    fn peek(&self) -> Option<&T> {
        // SAFETY: only the asking thread frees one.
        unsafe { self.object.load(Ordering::Acquire).as_ref() }
    }

    fn idle(&self, tick: u32, idle: u32) -> bool {
        tick.wrapping_sub(self.used.load(Ordering::SeqCst)) >= idle
    }

    fn take(&self) -> Option<NonNull<T>> {
        NonNull::new(self.object.swap(std::ptr::null_mut(), Ordering::SeqCst))
    }

    /// Puts back what [`Kept::take`] took, or returns it if a draw has made
    /// another: a thread may hold the old one still.
    fn put_back(&self, old: NonNull<T>) -> Option<NonNull<T>> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        if !self.object.load(Ordering::Acquire).is_null() {
            return Some(old);
        }
        self.object.store(old.as_ptr(), Ordering::SeqCst);
        None
    }

    /// The object, made by `make` if it is let go. After a failure no other
    /// try is made in the same second.
    fn get_or_make(&self, tick: u32, make: impl FnOnce() -> Option<T>) -> Option<&T> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut object = self.object.load(Ordering::Acquire);
        if object.is_null() {
            let due = tick.wrapping_add(1);
            if self.failed.load(Ordering::Relaxed) == due {
                return None;
            }
            let Some(made) = make() else {
                self.failed.store(due, Ordering::Relaxed);
                return None;
            };
            object = Box::into_raw(Box::new(made));
            self.object.store(object, Ordering::SeqCst);
        }
        // SAFETY: as in `get_at`; the caller has marked it, or is the taker.
        unsafe { object.as_ref() }
    }

    /// The object of a pipeline nothing else sees.
    pub(crate) fn into_inner(mut self) -> Option<T> {
        let object = std::mem::replace(self.object.get_mut(), std::ptr::null_mut());
        // SAFETY: made by `Box::into_raw`, and now out of the cell.
        NonNull::new(object).map(|o| *unsafe { Box::from_raw(o.as_ptr()) })
    }
}

impl<T> Drop for Kept<T> {
    fn drop(&mut self) {
        if let Some(object) = NonNull::new(*self.object.get_mut()) {
            // SAFETY: made by `Box::into_raw`; nothing else sees the cell.
            drop(unsafe { Box::from_raw(object.as_ptr()) });
        }
    }
}

/// Kept pipelines the thread has not listed yet.
static NEW: Mutex<Vec<&'static Pending>> = Mutex::new(Vec::new());

static LET_GO: AtomicU64 = AtomicU64::new(0);
static GROUPS: AtomicU64 = AtomicU64::new(0);
static STILL_HELD: AtomicU64 = AtomicU64::new(0);
static CAME_BACK: AtomicU64 = AtomicU64::new(0);
static STAY: AtomicU64 = AtomicU64::new(0);
/// Made again: by the thread, and by draws that could not wait. How many,
/// the time of all and of the longest, in µs.
static AGAIN: [[AtomicU64; 3]; 2] = [const { [const { AtomicU64::new(0) }; 3] }; 2];
static FAILED: AtomicU64 = AtomicU64::new(0);

pub(super) fn enabled() -> bool {
    settings().is_some()
}

/// A pipeline is kept from now on, and is in the list of all of them.
pub(super) fn kept(p: &'static Pending) {
    NEW.lock().unwrap_or_else(|e| e.into_inner()).push(p);
}

/// Once a second while frames are drawn (`crate::hostmem::second`).
pub(crate) fn second() {
    let Some(settings) = settings() else { return };
    TICK.fetch_add(1, Ordering::Relaxed);
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        tracing::info!(idle_s = settings.idle, "shader room: on, shaders not used for this long make room for others");
        if let Err(e) = std::thread::Builder::new().name("larp-shader-room".into()).spawn(|| run(settings)) {
            tracing::warn!(error = %e, "shader room: no thread, shaders stay on the card");
        }
    });
}

fn run(settings: &'static Settings) {
    // SAFETY: a plain call on our own thread.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    let mut room = Room { idle: settings.idle, said: Instant::now(), ..Default::default() };
    let mut last = 0;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let tick = TICK.load(Ordering::Relaxed);
        if tick == last {
            continue;
        }
        last = tick;
        room.list(std::mem::take(&mut *NEW.lock().unwrap_or_else(|e| e.into_inner())));
        room.free_later(tick);
        let over = crate::cardmem::fresh_figures().is_some_and(|f| f.budget != 0 && f.used > f.base_target());
        if over && !startup_active() && !bulk_building() {
            room.sweep(tick);
        }
        room.say(tick);
    }
}

fn host(p: &'static Pending) -> Option<&'static HostPipeline> {
    p.made.get()?.as_ref()
}

struct Room {
    idle: u32,
    all: Vec<&'static Pending>,
    /// Which of [`Room::all`] cannot be made again from the disk.
    stays: Vec<bool>,
    /// The pipelines of [`Room::all`] that hold each shader
    /// ([`Pending::stage_keys`]).
    holders: HashMap<usize, Vec<u32>>,
    at: usize,
    /// Taken out while a draw came for them, with the tick of it.
    later: Vec<(NonNull<LivePso>, u32)>,
    said: Instant,
    said_let_go: u64,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            idle: 0,
            all: Vec::new(),
            stays: Vec::new(),
            holders: HashMap::new(),
            at: 0,
            later: Vec::new(),
            said: Instant::now(),
            said_let_go: 0,
        }
    }
}

impl Room {
    fn list(&mut self, new: Vec<&'static Pending>) {
        for p in new {
            let i = self.all.len() as u32;
            for (key, _) in p.stage_keys() {
                let holders = self.holders.entry(key).or_default();
                if holders.last() != Some(&i) {
                    holders.push(i);
                }
            }
            self.all.push(p);
            self.stays.push(false);
        }
    }

    /// The pipelines to let go for the one at `i`, if its last shader (the
    /// pixel shader where there is one, the largest) can go.
    fn group(&self, i: u32, tick: u32) -> Option<Vec<u32>> {
        let programs = |i: u32| self.all[i as usize].stage_keys().map(|(key, _)| key).collect::<Vec<_>>();
        let idle = |i: u32| !self.stays[i as usize] && host(self.all[i as usize]).is_some_and(|p| p.live.idle(tick, self.idle));
        group(i, &self.holders, programs, idle)
    }

    fn sweep(&mut self, tick: u32) {
        let began = Instant::now();
        for _ in 0..self.all.len() {
            self.at = (self.at + 1) % self.all.len();
            let i = self.at as u32;
            let bound = host(self.all[self.at])
                .is_some_and(|p| p.live.idle(tick, self.idle) && p.live.peek().is_some_and(|live| live.first_bind.done()));
            if !bound || self.stays[self.at] {
                continue;
            }
            if let Some(group) = self.group(i, tick) {
                self.swap(&group, tick);
                if began.elapsed() >= EACH_SECOND {
                    return;
                }
            }
        }
    }

    /// Lets the pipelines of `group` go and makes them again.
    fn swap(&mut self, group: &[u32], tick: u32) {
        // Nothing is let go that would not come back the same.
        for &i in group {
            let owner = self.all[i as usize];
            let Some(old) = host(owner) else { return };
            if let Some(why) = owner.not_again(old) {
                self.stays[i as usize] = true;
                if STAY.fetch_add(1, Ordering::Relaxed) < SAID_EACH {
                    tracing::info!(why, shaders = %old.name, "shader room: a pipeline stays, it would not come back the same");
                }
                return;
            }
        }
        let group: Vec<_> = group.iter().filter_map(|&i| host(self.all[i as usize])).collect();
        let taken: Vec<_> = group.iter().map(|p| p.live.take()).collect();
        // Looked at again now that they are out: see `Kept`.
        if group.iter().any(|p| !p.live.idle(tick, self.idle)) {
            CAME_BACK.fetch_add(1, Ordering::Relaxed);
            for (p, old) in group.iter().zip(taken) {
                self.later.extend(old.and_then(|old| p.live.put_back(old)).map(|old| (old, tick)));
            }
            return;
        }
        for old in taken.into_iter().flatten() {
            // SAFETY: made by `Box::into_raw`, out of its cell, and unused.
            if release(*unsafe { Box::from_raw(old.as_ptr()) }) {
                STILL_HELD.fetch_add(1, Ordering::Relaxed);
            }
        }
        GROUPS.fetch_add(1, Ordering::Relaxed);
        LET_GO.fetch_add(group.len() as u64, Ordering::Relaxed);
        for p in group {
            let _ = again(p, 0);
        }
    }

    fn free_later(&mut self, tick: u32) {
        let idle = self.idle;
        self.later.retain(|&(old, since)| {
            let keep = tick.wrapping_sub(since) < idle;
            if !keep {
                // SAFETY: made by `Box::into_raw`, out of its cell for the idle time.
                drop(unsafe { Box::from_raw(old.as_ptr()) });
            }
            keep
        });
    }

    fn say(&mut self, tick: u32) {
        let let_go = LET_GO.load(Ordering::Relaxed);
        if self.said.elapsed() < SAID_EVERY || let_go == self.said_let_go {
            return;
        }
        (self.said, self.said_let_go) = (Instant::now(), let_go);
        let on_card = || self.all.iter().filter_map(|p| host(p)).filter(|p| p.live.peek().is_some_and(|l| l.first_bind.done()));
        let [thread, draws] = [0, 1].map(|by: usize| AGAIN[by].each_ref().map(|n| n.load(Ordering::Relaxed)));
        let [binds, bind_us, bind_worst_us] = super::super::host::first_binds();
        tracing::info!(
            let_go,
            shaders = GROUPS.load(Ordering::Relaxed),
            made_again_ms = thread[1] / 1000,
            worst_us = thread[2],
            made_again_by_draws = draws[0],
            draws_waited_ms = draws[1] / 1000,
            draws_worst_us = draws[2],
            failed = FAILED.load(Ordering::Relaxed),
            came_back = CAME_BACK.load(Ordering::Relaxed),
            still_held = STILL_HELD.load(Ordering::Relaxed),
            stay = STAY.load(Ordering::Relaxed),
            kept = self.all.len(),
            on_card = on_card().count(),
            on_card_idle = on_card().filter(|p| p.live.idle(tick, self.idle)).count(),
            first_binds = binds,
            first_binds_ms = bind_us / 1000,
            first_bind_worst_us = bind_worst_us,
            "shader room: shaders not used for minutes were let go for others"
        );
    }
}

/// The pipelines that go together so that the last shader of `i` leaves the
/// card: all that hold it, and, up to [`MOST`], all that hold another shader of
/// theirs. `None` if one that holds it is in use, or too many do.
fn group(
    i: u32,
    holders: &HashMap<usize, Vec<u32>>,
    programs: impl Fn(u32) -> Vec<usize>,
    idle: impl Fn(u32) -> bool,
) -> Option<Vec<u32>> {
    let first = *programs(i).last()?;
    let mut group = Vec::new();
    let mut seen = Vec::new();
    let add = |key: usize, group: &mut Vec<u32>| {
        let all = holders.get(&key).map_or(&[][..], Vec::as_slice);
        if all.len() + group.len() > MOST || !all.iter().all(|&h| idle(h)) {
            return false;
        }
        group.extend_from_slice(all);
        group.sort_unstable();
        group.dedup();
        true
    };
    if !add(first, &mut group) || group.is_empty() {
        return None;
    }
    seen.push(first);
    for member in group.clone() {
        for key in programs(member) {
            if !seen.contains(&key) {
                seen.push(key);
                add(key, &mut group);
            }
        }
    }
    Some(group)
}

/// Lets a pipeline's object go; whether something else holds it still (a list
/// that has not been reset), so that its shaders stay for now.
fn release(live: LivePso) -> bool {
    let LivePso { pso, unk, .. } = live;
    drop(unk);
    let raw = pso.into_raw();
    // SAFETY: a live COM object, and the one reference `into_raw` gave us.
    unsafe {
        let table = *raw.cast::<*const windows::core::IUnknown_Vtbl>();
        ((*table).Release)(raw) != 0
    }
}

/// What is wrong with `fresh`, made to take the place of `old`'s object. The
/// bind goes by the old one's root signature and stages.
pub(super) fn unlike(fresh: Option<&HostPipeline>, old: &HostPipeline) -> Option<&'static str> {
    match fresh {
        None => Some("not made"),
        Some(fresh) if !fresh.same_layout(old) => Some("other bindings"),
        Some(_) => None,
    }
}

/// The object of a pipeline that was let go, made again from its blob: by the
/// thread that let it go (`by` 0), or by a draw that needs it now (1).
pub(crate) fn again(p: &HostPipeline, by: usize) -> Option<&LivePso> {
    let owner = p.owner?;
    let began = Instant::now();
    let mut made = false;
    let live = p.live.get_or_make(TICK.load(Ordering::Relaxed), || {
        made = true;
        let fresh = owner.build_host();
        super::forget_described();
        if let Some(why) = unlike(fresh.as_ref(), p) {
            if FAILED.fetch_add(1, Ordering::Relaxed) < SAID_EACH {
                tracing::warn!(why, shaders = %p.name, "shader room: a pipeline was not made again, its draws are left out until it is");
            }
            return None;
        }
        fresh?.into_live()
    });
    if made {
        let us = began.elapsed().as_micros() as u64;
        AGAIN[by][0].fetch_add(1, Ordering::Relaxed);
        AGAIN[by][1].fetch_add(us, Ordering::Relaxed);
        AGAIN[by][2].fetch_max(us, Ordering::Relaxed);
    }
    live
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_asked_for() {
        for on in [None, Some(""), Some("0"), Some("yes")] {
            assert!(parse(on, Some("60")).is_none(), "{on:?}");
        }
        assert_eq!(parse(Some(" 1 "), None).unwrap().idle, 120);
        assert_eq!(parse(Some("1"), Some("300")).unwrap().idle, 300);
        assert_eq!(parse(Some("1"), Some("1")).unwrap().idle, 10);
        assert_eq!(parse(Some("1"), Some("soon")).unwrap().idle, 120);
    }

    /// Pipelines by their shaders, and who holds each.
    fn table(all: &[&[usize]]) -> HashMap<usize, Vec<u32>> {
        let mut holders: HashMap<usize, Vec<u32>> = HashMap::new();
        for (i, keys) in all.iter().enumerate() {
            for &key in *keys {
                holders.entry(key).or_default().push(i as u32);
            }
        }
        holders
    }

    #[test]
    fn a_shaders_pipelines_go_together_or_not_at_all() {
        // Vertex 1 and 2, pixel 10, 11 and 12.
        let all: [&[usize]; 5] = [&[1, 10], &[1, 10], &[1, 11], &[2, 12], &[2]];
        let holders = table(&all);
        let programs = |i: u32| all[i as usize].to_vec();
        // Pixel 10 goes with both of its pipelines, and vertex 1 with it, so
        // the one that holds pixel 11 comes too.
        assert_eq!(group(0, &holders, programs, |_| true), Some(vec![0, 1, 2]));
        // Vertex 1 is in use by pipeline 2: pixel 10 goes alone.
        assert_eq!(group(0, &holders, programs, |i| i != 2), Some(vec![0, 1]));
        // Pixel 10 is in use by its other pipeline: nothing to win.
        assert_eq!(group(0, &holders, programs, |i| i != 1), None);
        // A depth pass has its vertex shader alone.
        assert_eq!(group(4, &holders, programs, |_| true), Some(vec![3, 4]));
        assert_eq!(group(4, &holders, programs, |i| i != 3), None);
    }

    #[test]
    fn a_shader_too_many_hold_stays() {
        let wide: Vec<Vec<usize>> = (0..=MOST).map(|i| vec![1, 100 + i]).collect();
        let all: Vec<&[usize]> = wide.iter().map(Vec::as_slice).collect();
        let holders = table(&all);
        let programs = |i: u32| all[i as usize].to_vec();
        // Its own pixel shader goes, the vertex shader all share does not.
        assert_eq!(group(3, &holders, programs, |_| true), Some(vec![3]));
        let depth: Vec<&[usize]> = vec![&[1]; MOST + 1];
        assert_eq!(group(3, &table(&depth), |_| vec![1], |_| true), None);
    }

    #[test]
    fn a_kept_object_is_idle_only_after_ticks_without_a_bind() {
        let kept = Kept::new(7);
        assert_eq!(kept.get_at(5), Some(&7));
        assert!(!kept.idle(14, 10));
        assert!(kept.idle(15, 10));
        assert_eq!(kept.get_at(15), Some(&7));
        assert!(!kept.idle(15, 10));
    }

    #[test]
    fn a_draw_that_comes_meanwhile_makes_its_own_or_gets_the_old_one_back() {
        let kept = Kept::new(1);
        let old = kept.take().unwrap();
        assert!(kept.take().is_none());
        // Nobody made another: it is put back.
        assert_eq!(kept.get_at(3), None);
        assert!(!kept.idle(3, 10));
        assert!(kept.put_back(old).is_none());
        assert_eq!(kept.get_at(3), Some(&1));
        // A draw did: the old one is handed back to be freed later.
        let old = kept.take().unwrap();
        assert_eq!(kept.get_or_make(4, || Some(2)), Some(&2));
        let old = kept.put_back(old).unwrap();
        assert_eq!(kept.get_at(4), Some(&2));
        // SAFETY: made by `Box::into_raw` and out of its cell.
        assert_eq!(*unsafe { Box::from_raw(old.as_ptr()) }, 1);
        assert_eq!(kept.into_inner(), Some(2));
    }

    #[test]
    fn a_failed_make_is_tried_again_a_second_later() {
        let kept = Kept::new(1);
        // SAFETY: made by `Box::into_raw` and out of its cell.
        drop(unsafe { Box::from_raw(kept.take().unwrap().as_ptr()) });
        assert_eq!(kept.get_or_make(8, || None), None);
        assert_eq!(kept.get_or_make(8, || panic!("a second try in the same second")), None);
        assert_eq!(kept.get_or_make(9, || Some(5)), Some(&5));
        assert_eq!(kept.get_or_make(9, || panic!("made already")), Some(&5));
    }

    #[test]
    fn draws_find_an_object_whatever_the_taker_does_and_none_is_lost() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;
        let one = Arc::new(());
        let kept = Kept::new(one.clone());
        let stop = AtomicBool::new(false);
        let mut handed_back = Vec::new();
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    while !stop.load(Ordering::Relaxed) {
                        assert!(kept.get_at(7).or_else(|| kept.get_or_make(7, || Some(one.clone()))).is_some());
                    }
                });
            }
            for _ in 0..20_000 {
                // In use all along, so whatever is taken is put back.
                if let Some(old) = kept.take() {
                    handed_back.extend(kept.put_back(old));
                }
            }
            stop.store(true, Ordering::Relaxed);
        });
        assert_eq!(Arc::strong_count(&one), 2 + handed_back.len());
        for old in handed_back {
            // SAFETY: made by `Box::into_raw`, out of its cell, no reader left.
            drop(unsafe { Box::from_raw(old.as_ptr()) });
        }
        drop(kept);
        assert_eq!(Arc::strong_count(&one), 1);
    }
}