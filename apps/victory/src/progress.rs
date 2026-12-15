//! How far a preload is, for the one who waits: a bar in this window, redrawn
//! in place, and the same in `preload-progress.txt` in the settings folder
//! (`VICTORY_HOME`, else `%LOCALAPPDATA%\victory`), which the launcher reads
//! to draw its own. Only `victory preload` turns it on ([`start`]); a step's
//! own `warm` and `shaders` commands print as they did.
//!
//! The file holds one `name value` pair a line: `step` and `steps`, the
//! step's `title`, `done` and `total` (its own units), `detail` (what the
//! numbers are, for people), `elapsed` (seconds into the step) and `updated`
//! (seconds since 1970), so a reader can tell a file a stopped preload left.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The steps of a preload.
pub const STEPS: u32 = 3;
/// The file's name in the settings folder.
pub const FILE: &str = "preload-progress.txt";
/// At most this often the file and the bar are redrawn.
const EVERY: Duration = Duration::from_millis(500);

struct Step {
    n: u32,
    title: &'static str,
    began: Instant,
    drawn: Option<Instant>,
    /// The console line holds a bar (ended with a new line before other text).
    bar_shown: bool,
}

static NOW: Mutex<Option<Step>> = Mutex::new(None);
static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn file() -> Option<PathBuf> {
    let home = match victory_core::config::home_override() {
        Some(home) => home,
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("victory"),
    };
    Some(home.join(FILE))
}

/// Turns the bar and the file on for this process (`victory preload`).
pub fn start() {
    ON.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Step `n` of [`STEPS`] begins.
pub fn begin(n: u32, title: &'static str) {
    if !ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    end_bar(&mut now);
    println!("Step {n} of {STEPS}: {title}");
    *now = Some(Step { n, title, began: Instant::now(), drawn: None, bar_shown: false });
}

/// How far the step is: `done` of `total`; `detail` says what they count.
/// Drawn at most every half second, and always when it reaches the total.
pub fn update(done: u64, total: u64, detail: &str) {
    if !ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    let Some(step) = now.as_mut() else { return };
    if step.drawn.is_some_and(|d| d.elapsed() < EVERY) && done < total {
        return;
    }
    step.drawn = Some(Instant::now());
    let elapsed = step.began.elapsed().as_secs_f64();
    // Spaces over what a longer line left (a console without escape codes:
    // the preload's showed them as text), and no wider than the console's
    // usual 120 columns, where a wrapped line is not drawn over in place.
    let line: String = bar_line(done, total, detail, elapsed).chars().take(118).collect();
    print!("\r{line:<118}");
    let _ = std::io::stdout().flush();
    step.bar_shown = true;
    if let Some(path) = file() {
        let updated = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let text = format!(
            "step {}\nsteps {STEPS}\ntitle {}\ndone {done}\ntotal {total}\ndetail {detail}\nelapsed {:.0}\nupdated {updated}\n",
            step.n, step.title, elapsed
        );
        // Written whole beside it, then put in its place: a reader never sees half.
        let part = path.with_extension("part");
        if std::fs::write(&part, text).is_ok() {
            let _ = std::fs::rename(&part, &path);
        }
    }
}

/// Whether the bar is on ([`start`]).
pub fn on() -> bool {
    ON.load(std::sync::atomic::Ordering::Relaxed)
}

/// Text that is not the bar is about to be printed: the bar's line is ended.
pub fn before_text() {
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    end_bar(&mut now);
}

/// A line of its own, under the bar's (which is drawn again below it).
pub fn say(line: &str) {
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    end_bar(&mut now);
    println!("{line}");
}

fn end_bar(now: &mut Option<Step>) {
    if let Some(step) = now.as_mut()
        && step.bar_shown
    {
        println!();
        step.bar_shown = false;
        step.drawn = None;
    }
}

/// The preload is over (done or not): the bar's line is ended and the file removed.
pub fn finish() {
    if !ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    end_bar(&mut now);
    *now = None;
    if let Some(path) = file() {
        let _ = std::fs::remove_file(path);
    }
}

/// `[#######-------------]  35%  1,234 of 3,456 pipelines  about 4 min left`.
fn bar_line(done: u64, total: u64, detail: &str, elapsed: f64) -> String {
    const WIDTH: usize = 30;
    let share = if total == 0 { 0.0 } else { (done as f64 / total as f64).clamp(0.0, 1.0) };
    let filled = (share * WIDTH as f64).round() as usize;
    let left = time_left(done, total, elapsed).map_or_else(String::new, |s| format!("  {}", said(s)));
    format!(
        "[{}{}] {:>3.0}%  {detail}{left}",
        "#".repeat(filled),
        "-".repeat(WIDTH - filled),
        share * 100.0
    )
}

/// Seconds left at the step's pace so far, once there is a pace to go by.
pub fn time_left(done: u64, total: u64, elapsed: f64) -> Option<f64> {
    (done > 0 && done < total && elapsed >= 5.0).then(|| elapsed * (total - done) as f64 / done as f64)
}

/// "about 4 min left", "under a minute left", "about 1 h 20 min left".
pub fn said(secs: f64) -> String {
    if secs < 45.0 {
        return "under a minute left".to_owned();
    }
    let min = ((secs / 60.0).round() as u64).max(1);
    match min {
        1..=59 => format!("about {min} min left"),
        _ => format!("about {} h {} min left", min / 60, min % 60),
    }
}

/// `1234567` as `1,234,567`.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_fills_with_the_share_done_and_says_the_time_left() {
        let line = bar_line(50, 100, "50 of 100 pipelines", 60.0);
        assert!(line.starts_with(&format!("[{}{}]", "#".repeat(15), "-".repeat(15))), "{line}");
        assert!(line.contains(" 50%") && line.ends_with("about 1 min left"), "{line}");
        assert!(bar_line(0, 0, "x", 0.0).starts_with(&format!("[{}]   0%", "-".repeat(30))));
    }

    #[test]
    fn time_left_waits_for_a_pace() {
        assert_eq!(time_left(0, 10, 100.0), None);
        assert_eq!(time_left(5, 10, 2.0), None);
        assert_eq!(time_left(10, 10, 100.0), None);
        assert_eq!(time_left(25, 100, 60.0), Some(180.0));
        assert_eq!(said(20.0), "under a minute left");
        assert_eq!(said(4000.0), "about 1 h 7 min left");
    }

    #[test]
    fn thousands_are_grouped() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(1234), "1,234");
        assert_eq!(thousands(1234567), "1,234,567");
    }
}
