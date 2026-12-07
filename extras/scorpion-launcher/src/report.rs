//! "Report a problem": the newest play log with the user's name and PC name taken out,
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

fn newest_log(home: &Path) -> Option<PathBuf> {
    std::fs::read_dir(home.join("logs"))
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "log"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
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
    let file = dir.join(format!("scorpion-report-{stamp}.txt"));
    let pc = scrub(pc_info);
    std::fs::write(&file, format!("{pc}\n---- play log ----\n{clean}")).map_err(|e| e.to_string())?;

    let errors: Vec<&str> = clean.lines().filter(|l| l.contains("ERROR") || l.contains(" WARN ") || l.contains("panicked")).collect();
    let mut shown = String::new();
    for l in errors.iter().rev().take(25).rev() {
        let l: String = l.chars().take(220).collect();
        shown.push_str(&l);
        shown.push('\n');
    }
    let body = format!(
        "**What happened** (crash, what drew wrong, where):\n\n\n**PC and settings**\n```\n{pc}```\n**Last errors in the log**\n```\n{}```\n\n_The full log is in the file the launcher showed you (user and PC names taken out): drag it into this box._\n",
        if shown.is_empty() { "(none found)\n" } else { &shown }
    );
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
        Some(_) => format!("Report ready: a GitHub issue opened in your browser (sign in to post it). Drag {} into it.", file.display()),
        None => "No play log yet (start the game once). A GitHub issue opened with your PC info.".into(),
    })
}
