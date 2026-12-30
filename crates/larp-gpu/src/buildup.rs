//! What builds up in a long drive (`LARP_LOG_BUILDUP`, off unless set).
//!
//! In some long drives a frame takes the card ever longer for the same number
//! of draws, in others it does not. To tell the title's doing from ours, this
//! says at a fixed pace, once a minute unless the switch gives other seconds:
//!
//! - where the card's time goes, by what ran ([`crate::cardzones`]), measured
//!   over [`OPEN_FOR`] and not all the time: taking timestamps at every change
//!   of pipeline costs both processors, and that would be in the drive. Work
//!   whose time grows from one report to the next is what slows down.
//! - what the title asked of ray tracing meanwhile, and how the structures
//!   that stand now were made ([`crate::rt::standing`]). One updated in place
//!   keeps the tree of its last full build, whose boxes fit its triangles
//!   worse with each update that moved them, and rays take longer in it.
//!
//! The same work asked for and a longer time for it is ours to look at; more
//! work asked for is the title's.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long the card's time is taken for at a time.
const OPEN_FOR: Duration = Duration::from_secs(4);

/// From the last frame measured to the report: the frames on their way have
/// landed by then.
const LAND_FOR: Duration = Duration::from_secs(2);

/// The seconds from one report to the next that `LARP_LOG_BUILDUP` asks for:
/// `None` where it is unset, empty, 0 or no number; 1 is a minute. At least
/// 20, so that most of the time nothing is measured.
fn every(value: Option<&str>) -> Option<Duration> {
    match value?.trim().parse::<u64>().ok()? {
        0 => None,
        1 => Some(Duration::from_secs(60)),
        s => Some(Duration::from_secs(s.clamp(20, 3600))),
    }
}

/// What a frame brings ([`Turns::step`]).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Step {
    Nothing,
    /// The card's time is taken from here on.
    Open,
    /// No longer.
    Shut,
    /// All of it has landed: the report.
    Say,
}

#[derive(Clone, Copy)]
enum Turn {
    Waiting,
    Open,
    Landing,
}

/// Whose turn it is, and since when.
struct Turns {
    every: Duration,
    turn: Turn,
    since: Instant,
}

impl Turns {
    fn step(&mut self, now: Instant) -> Step {
        let gone = now.saturating_duration_since(self.since);
        let (most, next, step) = match self.turn {
            Turn::Waiting => (self.every.saturating_sub(OPEN_FOR + LAND_FOR), Turn::Open, Step::Open),
            Turn::Open => (OPEN_FOR, Turn::Landing, Step::Shut),
            Turn::Landing => (LAND_FOR, Turn::Waiting, Step::Say),
        };
        if gone < most {
            return Step::Nothing;
        }
        (self.turn, self.since) = (next, now);
        step
    }
}

struct Running {
    turns: Turns,
    /// Since the last report: frames, and what stood at it.
    frames: u64,
    drawn: u64,
    asked: crate::rt::Asked,
}

/// At each frame presented, on the thread that presents.
pub(crate) fn frame(now: Instant) {
    static EVERY: OnceLock<Option<Duration>> = OnceLock::new();
    static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
    let Some(every) = *EVERY.get_or_init(|| every(std::env::var("LARP_LOG_BUILDUP").ok().as_deref())) else {
        return;
    };
    let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    let r = running.get_or_insert_with(|| {
        crate::cardzones::window(false);
        tracing::info!(every_s = every.as_secs(), "what builds up is said at this pace (LARP_LOG_BUILDUP)");
        Running {
            turns: Turns { every, turn: Turn::Waiting, since: now },
            frames: 0,
            drawn: crate::draw::drawn(),
            asked: crate::rt::asked(),
        }
    });
    r.frames += 1;
    match r.turns.step(now) {
        Step::Nothing => {}
        Step::Open => crate::cardzones::window(true),
        Step::Shut => crate::cardzones::window(false),
        Step::Say => {
            crate::cardzones::window_said();
            let (drawn, asked) = (crate::draw::drawn(), crate::rt::asked());
            say(r.frames, drawn.saturating_sub(r.drawn), &asked.since(&r.asked));
            (r.frames, r.drawn, r.asked) = (0, drawn, asked);
        }
    }
}

fn say(frames: u64, drawn: u64, asked: &crate::rt::Asked) {
    let per = |n: u64| n as f64 / frames.max(1) as f64;
    let Some(standing) = crate::rt::standing() else {
        tracing::info!(frames, "what builds up: draws a frame {:.0}, no ray tracing structures", per(drawn));
        return;
    };
    let crate::rt::Standing { bottoms, tops } = standing;
    tracing::info!(
        "what builds up, per frame over {frames} frames: draws {:.0}; ray tracing asked for: full builds {:.2}, updates \
         {:.2}, top levels {:.2} with {:.0} instances each, prebuilt ones {:.2}, copies {:.2}; standing now: bottom \
         levels {} ({:.1} MB), of them updated since their last full build {}, {:.0} times on average, {} at most, \
         100 times or more {}, 1,000 or more {}, 10,000 or more {}; top levels {} ({:.1} MB), updated at most {} times",
        per(drawn),
        per(asked.builds),
        per(asked.updates),
        per(asked.tops),
        asked.instances as f64 / asked.tops.max(1) as f64,
        per(asked.rehydrates),
        per(asked.copies),
        bottoms.count,
        mb(bottoms.bytes),
        bottoms.updated,
        bottoms.updates as f64 / bottoms.updated.max(1) as f64,
        bottoms.most,
        bottoms.often[0],
        bottoms.often[1],
        bottoms.often[2],
        tops.count,
        mb(tops.bytes),
        tops.most,
    );
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / (1 << 20) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reads_off_a_minute_and_seconds() {
        for off in [None, Some(""), Some("0"), Some("no")] {
            assert_eq!(every(off), None, "{off:?}");
        }
        for (value, s) in [("1", 60), (" 60 ", 60), ("30", 30), ("5", 20), ("99999", 3600)] {
            assert_eq!(every(Some(value)), Some(Duration::from_secs(s)), "{value}");
        }
    }

    #[test]
    fn a_minute_holds_one_window_and_one_report_after_it_landed() {
        let start = Instant::now();
        let mut turns = Turns { every: Duration::from_secs(60), turn: Turn::Waiting, since: start };
        let mut seen = Vec::new();
        // Two minutes at 20 frames a second.
        for frame in 0..=2400u64 {
            let ms = frame * 50;
            let step = turns.step(start + Duration::from_millis(ms));
            if step != Step::Nothing {
                seen.push((ms / 1000, step));
            }
        }
        assert_eq!(
            seen,
            [
                (54, Step::Open),
                (58, Step::Shut),
                (60, Step::Say),
                (114, Step::Open),
                (118, Step::Shut),
                (120, Step::Say),
            ]
        );
    }

    #[test]
    fn a_long_stop_takes_one_step_a_frame() {
        let start = Instant::now();
        let mut turns = Turns { every: Duration::from_secs(20), turn: Turn::Waiting, since: start };
        let late = start + Duration::from_secs(500);
        assert_eq!(turns.step(late), Step::Open);
        // The window is not cut short by the time before it.
        assert_eq!(turns.step(late + Duration::from_millis(50)), Step::Nothing);
        assert_eq!(turns.step(late + Duration::from_secs(600)), Step::Shut);
        assert_eq!(turns.step(late + Duration::from_secs(1200)), Step::Say);
    }
}
