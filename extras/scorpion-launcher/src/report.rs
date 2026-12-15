//! "Report a problem": the newest Dev launch log with the user's name and PC name taken out,
//! saved as a file to attach, and a GitHub issue opened with the PC info and the log's
//! errors filled in. Nothing is sent by the launcher itself: the user posts it.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Takes the Windows user name, the user folder and the PC name out of `text`.
pub fn scrub(text: &str) -> String {
    let mut t = text.to_string();
    let mut pairs: Vec<(String, &str)> = Vec::new();
    if let Some(p) = std::env::var_os("USERPROFILE") {
        pairs.push((p.to_string_lossy().into_owned(), "C:\\Users\\USER"));
    }
    for (var, with) in [("USERNAME", "USER"), ("COMPUTERNAME", "PC")] {
        if let Some(v) = std::env::var_os(var).map(|v| v.to_string_lossy().into_owned()).filter(|v| v.len() >= 3) {
            pairs.push((v, with));
        }
    }
    for (from, to) in pairs {
        // Case-insensitive replace.
        let lower = t.to_lowercase();
        let f = from.to_lowercase();
        let mut out = String::with_capacity(t.len());
        let mut last = 0;
        for (i, _) in lower.match_indices(&f) {
            if i >= last && t.is_char_boundary(i) && t.is_char_boundary(i + f.len()) {
                out.push_str(&t[last..i]);
                out.push_str(to);
                last = i + f.len();
            }
        }
        out.push_str(&t[last..]);
        t = out;
    }
    t
}

/// The newest log in `home`'s logs folder that has something to tell: a start for playing
/// ([`crate::PLAY_LOG`] among the switches in its first line) logs errors alone.
fn newest_log(home: &Path) -> Option<PathBuf> {
    let mut logs: Vec<_> = std::fs::read_dir(home.join("logs"))
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "log"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    logs.sort_by(|a, b| b.0.cmp(&a.0));
    logs.into_iter().map(|(_, p)| p).find(|p| !for_playing(p))
}

/// Whether log `p` is of a start for playing.
fn for_playing(p: &Path) -> bool {
    use std::io::BufRead;
    let mut first = Vec::new();
    let read = std::fs::File::open(p).and_then(|f| std::io::BufReader::new(f).read_until(b'\n', &mut first));
    read.is_ok() && String::from_utf8_lossy(&first).split_whitespace().any(|s| s == crate::PLAY_LOG)
}

fn url_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// The issue's text: what happened (for the user to fill in), the PC and its
/// settings, and where the log is (`file`, to attach), with how many errors and
/// warnings it holds. No lines of the log itself.
fn body(pc: &str, file: Option<&str>, errors: usize) -> String {
    let log = match file {
        Some(name) => format!(
            "**Log:** attach **{name}**: drag it from the folder the launcher opened into this box \
             (GitHub uploads it as a file). It holds {errors} error and warning lines, the last ones at the top. \
             Your user and PC names are taken out."
        ),
        None => "**Log:** none yet (the game has not been started with Dev launch).".to_owned(),
    };
    format!("**What happened** (crash, what drew wrong, where):\n\n\n**PC and settings**\n```\n{pc}```\n{log}\n")
}

/// Makes the report file and opens the issue page. Returns what to tell the user.
pub fn make(home: &Path, pc_info: &str, repo: &str) -> Result<String, String> {
    let log = newest_log(home);
    let text = log.as_ref().and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    // The last 5 MB is plenty and fits GitHub's attachment limit.
    let tail = if text.len() > 5_000_000 {
        let mut i = text.len() - 5_000_000;
        while !text.is_char_boundary(i) {
            i += 1;
        }
        &text[i..]
    } else {
        &text[..]
    };
    let clean = scrub(tail);
    let dir = std::env::temp_dir().join("ScorpionReport");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let name = format!("scorpion-log-{stamp}.txt");
    let file = dir.join(&name);
    let pc = scrub(pc_info);
    // The log goes in the file only: pasted into the issue it was cut off at the
    // address's length, and a long one does not fit in a post at all. Its errors
    // come first in the file, the whole log after them.
    let errors: Vec<&str> = clean.lines().filter(|l| l.contains("ERROR") || l.contains(" WARN ") || l.contains("panicked")).collect();
    let last: Vec<&str> = errors.iter().rev().take(60).rev().copied().collect();
    std::fs::write(
        &file,
        format!(
            "{pc}\n---- last errors and warnings ({} of {}) ----\n{}\n---- play log ----\n{clean}",
            last.len(),
            errors.len(),
            last.join("\n")
        ),
    )
    .map_err(|e| e.to_string())?;
    let body = body(&pc, log.is_some().then_some(name.as_str()), errors.len());
    let mut body_enc = url_encode(&body);
    if body_enc.len() > 7000 {
        body_enc.truncate(7000);
        while body_enc.ends_with('%') || body_enc.as_bytes().get(body_enc.len().wrapping_sub(2)) == Some(&b'%') {
            body_enc.pop();
        }
    }
    let url = format!("{repo}/issues/new?title={}&body={body_enc}", url_encode("[bug] Launcher report: "));
    let _ = Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", &url]).spawn();
    let _ = Command::new("explorer.exe").arg(format!("/select,{}", file.display())).spawn();
    Ok(match log {
        Some(_) => format!("Report ready: a GitHub issue opened in your browser (sign in to post it). Attach the log: drag {} from the folder that opened into the issue.", file.display()),
        None => "No debug log yet (start the game once with Dev launch). A GitHub issue opened with your PC info.".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_issue_names_the_log_file_and_holds_none_of_it() {
        let b = body("GPU: X\n", Some("scorpion-log-1.txt"), 12);
        assert!(b.contains("scorpion-log-1.txt") && b.contains("12 error and warning lines"));
        assert!(b.contains("GPU: X"));
        assert!(body("GPU: X\n", None, 0).contains("none yet"));
    }

    #[test]
    fn a_report_takes_the_last_debug_log_and_passes_over_play_ones() {
        let home = std::env::temp_dir().join(format!("scorpion-report-test-{}", std::process::id()));
        let logs = home.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let put = |name: &str, switches: &str, age: u64| {
            let p = logs.join(name);
            std::fs::write(&p, format!("# console=series-s build=release switches: VICTORY_A=1 {switches} VICTORY_Z=1\nline\n")).unwrap();
            let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(when).unwrap();
            p
        };
        put("play.log", crate::PLAY_LOG, 0);
        assert_eq!(newest_log(&home), None, "a start for playing has nothing to report");
        let dev = put("dev.log", "VICTORY_LOG=debug", 60);
        put("older.log", "", 120);
        assert_eq!(newest_log(&home), Some(dev));
        let _ = std::fs::remove_dir_all(&home);
    }
}