//! One-click install of a mod or script from its GitHub release: the latest
//! release's file is downloaded, checked against the SHA-256 GitHub gives for
//! it, unpacked, and its files put where the emulator loads them:
//!
//! * a `mods` folder in the archive (larp's and VODKA's layout): its contents
//!   into our mods folder (`%LOCALAPPDATA%\victory\mods`);
//! * VISE itself (`xinput1_4.dll` with `vise_core.dll`): beside `victory.exe`,
//!   a `vise.ini` already there kept;
//! * a VISE plugin or script pack (`plugins`, `scripts` folders, or a mod that
//!   says it is a VISE plugin): into VISE's folders beside `victory.exe`;
//! * `.dll` and `.asi` files (ViceHook and its scripts, most mods): into the
//!   mods folder, with their own folders and settings beside them; a proxy
//!   DLL (`xinput1_4.dll`, `winmm.dll`, `dxgi.dll`, `version.dll`,
//!   `dinput8.dll`) beside `victory.exe`;
//! * `.luau` scripts: VISE's `scripts` folder;
//! * a release that is only a program or a setup: downloaded, checked and
//!   started, as the mod's own installer.
//!
//! Every file written is listed in `installed\<id>.txt`, and a file it
//! replaced is kept, so Remove takes the mod out and puts back what was there.

use crate::mods::json;
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const AGENT: &str = "User-Agent: ScorpionAIOLauncher";
const NO_WINDOW: u32 = 0x0800_0000;
/// The largest download taken.
const MAX_BYTES: u64 = 400 << 20;
/// DLL names Windows loads from beside `victory.exe` by itself.
const PROXIES: [&str; 5] = ["xinput1_4.dll", "winmm.dll", "dxgi.dll", "version.dll", "dinput8.dll"];

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Lowercase hex, from GitHub's digest of the file.
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A zip to unpack and place.
    Archive(Asset),
    /// Loose files to place (`.asi`, `.dll`, `.luau` and their settings).
    Files(Vec<Asset>),
    /// Only a program or a setup: started once downloaded.
    Program(Asset),
}

/// What Install will do: the release and the files it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub id: String,
    pub tag: String,
    pub page: String,
    pub kind: Kind,
    /// The mod says it is a VISE plugin or script.
    pub vise: bool,
    /// The release's notes, read for what the mod needs.
    pub body: String,
    /// What it needs that is missing or too old, installed first, in order: a line for the
    /// confirmation and the requirement's own plan.
    pub before: Vec<(String, Plan)>,
    /// About its other needs: met (`true`), or not met from here (`false`, a warning).
    pub notes: Vec<(bool, String)>,
}

impl Plan {
    fn assets(&self) -> Vec<&Asset> {
        match &self.kind {
            Kind::Archive(a) | Kind::Program(a) => vec![a],
            Kind::Files(v) => v.iter().collect(),
        }
    }

    /// "name.zip (5.7 MB)", for the confirmation.
    pub fn summary(&self) -> String {
        let assets = self.assets();
        let size: u64 = assets.iter().map(|a| a.size).sum();
        let names: Vec<&str> = assets.iter().map(|a| a.name.as_str()).collect();
        format!("{} ({:.1} MB)", names.join(", "), size as f64 / 1_048_576.0)
    }

    pub fn is_program(&self) -> bool {
        matches!(self.kind, Kind::Program(_))
    }
}

fn base() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ScorpionLauncher")
}

fn manifest(id: &str) -> PathBuf {
    base().join("installed").join(format!("{id}.txt"))
}

fn system32(exe: &str) -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from).join("System32").join(exe)
}

/// "owner/repo" of a GitHub link.
pub fn repo_of(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let (owner, repo) = (parts.next()?, parts.next()?.trim_end_matches(".git"));
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    (ok(owner) && ok(repo)).then(|| format!("{owner}/{repo}"))
}

/// Whether `text` names VISE as a word.
fn says_vise(text: &str) -> bool {
    text.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "vise")
}

/// Asks GitHub for the mod's latest release and picks what to install.
pub fn plan(id: &str, repo_url: &str, name: &str, description: &str) -> Result<Plan, String> {
    let repo = repo_of(repo_url).ok_or("only mods published on GitHub install from here: open its page")?;
    let api = format!("https://api.github.com/repos/{repo}/releases/latest");
    let out = Command::new(system32("curl.exe"))
        .args(["-s", "-L", "--fail", "-m", "20", "-H", "Accept: application/vnd.github+json", "-H", AGENT, &api])
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| format!("could not run curl ({e})"))?;
    if !out.status.success() {
        return Err("it has no release on GitHub to install (or GitHub did not answer): open its page".into());
    }
    let mut p = parse_plan(id, &String::from_utf8_lossy(&out.stdout))?;
    p.vise = says_vise(&format!("{name} {description}"));
    Ok(p)
}

/// Reads GitHub's answer for a release into a plan.
pub fn parse_plan(id: &str, text: &str) -> Result<Plan, String> {
    let v = json::parse(text).ok_or("GitHub's answer could not be read")?;
    let tag = v.get("tag_name").and_then(json::Json::str).unwrap_or("").to_string();
    let page = v.get("html_url").and_then(json::Json::str).unwrap_or("").to_string();
    let assets: Vec<Asset> = v
        .get("assets")
        .map(json::Json::arr)
        .unwrap_or_default()
        .iter()
        .filter_map(|a| {
            let name = a.get("name")?.str()?.to_string();
            let url = a.get("browser_download_url")?.str()?.to_string();
            if !url.starts_with("https://github.com/") && !url.starts_with("https://objects.githubusercontent.com/") {
                return None;
            }
            let size = a.get("size").and_then(json::Json::num).unwrap_or(0.0).max(0.0) as u64;
            let sha256 = a
                .get("digest")
                .and_then(json::Json::str)
                .and_then(|d| d.strip_prefix("sha256:"))
                .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(str::to_ascii_lowercase);
            Some(Asset { name, url, size, sha256 })
        })
        .collect();
    let kind = choose(assets).ok_or("its latest release has no file this launcher can install: open its page")?;
    let body = v.get("body").and_then(json::Json::str).unwrap_or("").chars().take(20_000).collect();
    Ok(Plan { id: id.to_string(), tag, page, kind, vise: false, body, before: Vec::new(), notes: Vec::new() })
}

// ---------------------------------------------------------------- what a mod needs

/// The repository's read-me, as GitHub serves it (empty when there is none).
fn readme(repo: &str) -> String {
    let api = format!("https://api.github.com/repos/{repo}/readme");
    Command::new(system32("curl.exe"))
        .args(["-s", "-L", "--fail", "-m", "20", "--max-filesize", "1000000", "-H", "Accept: application/vnd.github.raw", "-H", AGENT, &api])
        .creation_flags(NO_WINDOW)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).chars().take(200_000).collect())
        .unwrap_or_default()
}

/// The first version number in `s` ("v0.6.0", "VISE-0.5", "1.3.1"): up to three parts.
pub fn version(s: &str) -> Option<[u32; 3]> {
    let start = s.find(|c: char| c.is_ascii_digit())?;
    let run: String = s[start..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let mut v = [0u32; 3];
    for (i, part) in run.trim_end_matches('.').split('.').take(3).enumerate() {
        v[i] = part.parse().ok()?;
    }
    Some(v)
}

fn show(v: [u32; 3]) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

/// Words with which mod authors say what a mod needs, in a sentence...
const NEED_WORDS: [&str; 11] =
    ["needs", "requires", "required", "require", "requirement", "requirements", "prerequisite", "prerequisites", "depends on", "you need", "you will need"];
/// ... or as the heading of a list.
const NEED_HEADINGS: [&str; 8] = ["requirement", "prerequisite", "dependencies", "you need", "you will need", "you'll need", "before you start", "what you need"];

/// The places in `text` where its author says what the mod needs: the rest of a sentence
/// after a word of [`NEED_WORDS`], or each line of a list under a heading of [`NEED_HEADINGS`].
fn need_spans(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        let bare = line.trim_start_matches(['#', '*', '-', '>', ' ']).trim_end_matches(['*', ' ']).trim().to_lowercase();
        // A heading: "## Requirements", "Before you start you need:", "**Prerequisites**".
        let heading = line.starts_with('#') || bare.ends_with(':') || NEED_HEADINGS.iter().any(|h| bare == *h || bare == format!("{h}s"));
        if heading && !bare.is_empty() && bare.len() < 60 && NEED_HEADINGS.iter().any(|h| bare.contains(h)) {
            // A heading: its list, up to the next heading or the gap after it.
            let tail = bare.split_once(':').map(|(_, t)| t.trim()).unwrap_or("");
            if !tail.is_empty() {
                out.push(line.split_once(':').map(|(_, t)| t.trim()).unwrap_or("").to_string());
            }
            let mut items = 0;
            for next in lines.iter().skip(i + 1).take(12) {
                let t = next.trim();
                if t.starts_with('#') || (t.is_empty() && items > 0) {
                    break;
                }
                if !t.is_empty() {
                    out.push(t.trim_start_matches(['-', '*', '+', ' ']).trim().to_string());
                    items += 1;
                }
                i += 1;
            }
        } else {
            // ASCII only, so that its byte positions are the line's.
            let low = line.to_ascii_lowercase();
            for w in NEED_WORDS {
                let mut from = 0;
                while let Some(at) = low[from..].find(w).map(|a| a + from) {
                    from = at + w.len();
                    let word_start = at == 0 || !low[..at].ends_with(|c: char| c.is_alphanumeric());
                    let word_end = !low[from..].starts_with(|c: char| c.is_alphanumeric());
                    // "needs to be closed" says nothing about another mod.
                    if !word_start || !word_end || low[from..].trim_start().starts_with("to ") {
                        continue;
                    }
                    let rest = line[from..].trim_start_matches([':', ' ']);
                    let end = rest.find(". ").or_else(|| rest.find(['!', '?', ';'])).unwrap_or(rest.len());
                    let span: String = rest[..end].trim_end_matches('.').chars().take(160).collect();
                    if !span.trim().is_empty() {
                        out.push(span.trim().to_string());
                    }
                }
            }
        }
        i += 1;
    }
    out.dedup();
    out
}

/// What the author of mod `own` says it needs, by the catalogue's `names` (id, name): each id
/// once, with the highest version asked for. Also the places that named nothing in the
/// catalogue, as written (a game build, another emulator, a save...).
pub fn find_needs(text: &str, names: &[(String, String)], own: &str) -> (Vec<(String, Option<[u32; 3]>)>, Vec<String>) {
    let mut names: Vec<&(String, String)> = names.iter().filter(|(id, n)| id != own && n.trim().chars().count() >= 3).collect();
    names.sort_by_key(|(_, n)| std::cmp::Reverse(n.len()));
    let (mut found, mut other): (Vec<(String, Option<[u32; 3]>)>, Vec<String>) = (Vec::new(), Vec::new());
    for span in need_spans(text) {
        let mut matched = false;
        let mut skip_to = 0;
        for (pos, c) in span.char_indices() {
            // A name starts a word, with a capital or a digit (a proper name, not "the radio").
            if pos < skip_to || !(c.is_uppercase() || c.is_ascii_digit()) || span[..pos].ends_with(|p: char| p.is_alphanumeric()) {
                continue;
            }
            let Some((id, n)) = names.iter().find(|(_, n)| {
                span.get(pos..pos + n.len()).is_some_and(|s| s.eq_ignore_ascii_case(n)) && !span[pos + n.len()..].starts_with(|c: char| c.is_alphanumeric())
            }) else {
                continue;
            };
            matched = true;
            skip_to = pos + n.len();
            // A version right after the name: "VISE 0.5.0", "VISE v0.5+", "**VISE** 0.5.0 or
            // newer", "[VISE](link) 0.6+".
            let mut rest = &span[skip_to..];
            if rest.starts_with("](")
                && let Some(close) = rest.find(')')
            {
                rest = &rest[close + 1..];
            }
            let after = rest.trim_start_matches([' ', ':', 'v', 'V', '>', '=', '*']);
            let min = (rest.len() - after.len() <= 4).then_some(after).filter(|a| a.starts_with(|c: char| c.is_ascii_digit())).and_then(version);
            match found.iter_mut().find(|(f, _)| f == id) {
                Some((_, m)) => *m = (*m).max(min),
                None => found.push((id.clone(), min)),
            }
        }
        if !matched && !other.contains(&span) {
            other.push(span);
        }
    }
    (found, other)
}

/// Whether requirement `id` is beside `emu` already, and its version when known: installed
/// from here, or VISE put in by hand (its `vise-bundle.json` says its version).
fn present(id: &str, emu: Option<&Path>) -> Option<Option<[u32; 3]>> {
    if let Some(tag) = installed().get(id) {
        return Some(version(tag));
    }
    let emu = emu?;
    if id == "vise" && emu.join("vise_core.dll").is_file() {
        let bundle = std::fs::read_to_string(emu.join("vise-bundle.json")).unwrap_or_default();
        let v = bundle.split_once("\"version\"").and_then(|(_, rest)| version(rest.split(',').next().unwrap_or("")));
        return Some(v);
    }
    None
}

/// The mod's plan with what it needs: the requirements missing or too old planned first
/// (theirs before them), the rest as notes. Read: the catalogue's text, the repository's
/// description, its read-me and the release's notes.
pub fn plan_all(m: &crate::mods::Mod, catalogue: &[crate::mods::Mod], emu: Option<&Path>) -> Result<Plan, String> {
    let mut p = plan(&m.id, &m.repo_url, &m.name, &format!("{} {}", m.description, m.about))?;
    let (mut before, mut notes, mut seen) = (Vec::new(), Vec::new(), vec![m.id.clone()]);
    needs_of(m, &p, catalogue, emu, 0, &mut seen, &mut before, &mut notes);
    p.before = before;
    p.notes = notes;
    Ok(p)
}

#[allow(clippy::too_many_arguments)]
fn needs_of(
    m: &crate::mods::Mod,
    p: &Plan,
    catalogue: &[crate::mods::Mod],
    emu: Option<&Path>,
    depth: u32,
    seen: &mut Vec<String>,
    before: &mut Vec<(String, Plan)>,
    notes: &mut Vec<(bool, String)>,
) {
    let read_me = repo_of(&m.repo_url).map(|r| readme(&r)).unwrap_or_default();
    let text = format!("{}\n{}\n{}\n{}", m.description, m.about, p.body, read_me);
    let names: Vec<(String, String)> = catalogue.iter().map(|c| (c.id.clone(), c.name.clone())).collect();
    let (found, other) = find_needs(&text, &names, &m.id);
    if depth == 0 {
        for o in other.into_iter().take(4) {
            notes.push((false, format!("Its author also says it needs: {o}")));
        }
    }
    for (id, min) in found {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id.clone());
        let Some(r) = catalogue.iter().find(|c| c.id == id) else { continue };
        let want = min.map(|v| format!(" {} or newer", show(v))).unwrap_or_default();
        let have = present(&id, emu);
        let why = match (have, min) {
            (Some(Some(v)), Some(min)) if v >= min => {
                notes.push((true, format!("Needs {}{want}: {} is installed.", r.name, show(v))));
                continue;
            }
            (Some(Some(v)), None) => {
                notes.push((true, format!("Needs {}: {} is installed.", r.name, show(v))));
                continue;
            }
            (Some(None), _) => {
                notes.push((true, format!("Needs {}{want}: it is installed (its version could not be read).", r.name)));
                continue;
            }
            (Some(Some(v)), Some(_)) => format!("you have {}", show(v)),
            (None, _) => "not installed yet".to_string(),
        };
        match plan(&r.id, &r.repo_url, &r.name, &format!("{} {}", r.description, r.about)) {
            Ok(rp) => {
                if depth < 2 {
                    needs_of(r, &rp, catalogue, emu, depth + 1, seen, before, notes);
                }
                if let (Some(min), Some(got)) = (min, version(&rp.tag))
                    && got < min
                {
                    notes.push((false, format!("{}'s newest release is {}, older than the {} it asks for.", r.name, rp.tag, show(min))));
                }
                before.push((format!("{} {} (it needs {}{want}; {why}): {}", r.name, rp.tag, r.name, rp.summary()), rp));
            }
            Err(e) => notes.push((false, format!("It needs {}{want}, which can't be installed from here: {e}.", r.name))),
        }
    }
}

fn ext(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The release's file to install: the best Windows zip, else its loose mod
/// files, else its program or setup.
pub fn choose(assets: Vec<Asset>) -> Option<Kind> {
    const NOT: [&str; 18] = [
        "source", "-src", "_src", "linux", "macos", "darwin", "aarch64", "arm64", "ps5", "sdk", "developer", "server", "sha256",
        ".sig", "trailer", "symbols", "corresponding", "debug",
    ];
    let usable: Vec<Asset> = assets
        .into_iter()
        .filter(|a| a.size <= MAX_BYTES)
        .filter(|a| {
            let n = a.name.to_lowercase();
            !NOT.iter().any(|w| n.contains(w)) && ext(&n) != "pdb"
        })
        .collect();
    let score = |n: &str| -> i32 {
        let n = n.to_lowercase();
        let mut s = 0;
        if n.contains("victory") {
            s += 4;
        }
        if ["win", "x64", "windows"].iter().any(|w| n.contains(w)) {
            s += 2;
        }
        if n.contains("larp") || n.contains("vodka") {
            s -= 1;
        }
        if n.contains("setup") || n.contains("standalone") {
            s -= 2;
        }
        s
    };
    if let Some(best) = usable.iter().filter(|a| ext(&a.name) == "zip").max_by_key(|a| score(&a.name)) {
        return Some(Kind::Archive(best.clone()));
    }
    let main = |a: &&Asset| matches!(ext(&a.name).as_str(), "asi" | "dll" | "luau");
    if usable.iter().any(|a| main(&a)) {
        let side = |a: &&Asset| matches!(ext(&a.name).as_str(), "asi" | "dll" | "luau" | "ini" | "toml" | "json" | "cfg" | "bin");
        let mut files: Vec<Asset> = usable.iter().filter(side).cloned().collect();
        // A DLL with the same name as an .asi is the same mod built twice: the .asi is kept.
        let asis: Vec<String> = files.iter().filter(|a| ext(&a.name) == "asi").map(|a| a.name[..a.name.len() - 4].to_lowercase()).collect();
        files.retain(|a| !(ext(&a.name) == "dll" && asis.contains(&a.name[..a.name.len() - 4].to_lowercase())));
        return Some(Kind::Files(files));
    }
    usable.iter().filter(|a| ext(&a.name) == "exe").max_by_key(|a| score(&a.name)).cloned().map(Kind::Program)
}

/// A file name safe to write: no folders, no odd characters.
fn safe_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || " ._-+()".contains(c) { c } else { '_' }).collect();
    let n = n.trim_matches(['.', ' ']).to_string();
    if n.is_empty() { "download".into() } else { n }
}

fn download(a: &Asset, dir: &Path) -> Result<PathBuf, String> {
    let file = dir.join(safe_name(&a.name));
    let f = file.to_string_lossy().into_owned();
    let max = MAX_BYTES.to_string();
    let ok = Command::new(system32("curl.exe"))
        .args(["-L", "--fail", "-s", "-S", "-m", "900", "--max-filesize", &max, "-H", AGENT, "-o", &f, &a.url])
        .creation_flags(NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        let _ = std::fs::remove_file(&file);
        return Err(format!("{} did not download (try again, or open its page)", a.name));
    }
    match &a.sha256 {
        Some(want) => match crate::sha256(&file) {
            Some(got) if got.eq_ignore_ascii_case(want) => Ok(file),
            _ => {
                let _ = std::fs::remove_file(&file);
                Err(format!("{} is not the file GitHub lists (its SHA-256 differs): deleted, nothing installed", a.name))
            }
        },
        None => Ok(file),
    }
}

/// Unpacks a zip with Windows' own tar, then checks nothing landed outside `to`.
fn unzip(zip: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let ok = Command::new(system32("tar.exe"))
        .arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(to)
        .creation_flags(NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return Err("the archive could not be unpacked".into());
    }
    let root = to.canonicalize().map_err(|e| e.to_string())?;
    for f in walk(to) {
        let meta = std::fs::symlink_metadata(&f).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() || !f.canonicalize().is_ok_and(|c| c.starts_with(&root)) {
            return Err("the archive holds a link or a path outside its folder: not installed".into());
        }
    }
    Ok(())
}

/// Every file under `dir`, sorted.
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(p),
                Ok(_) => out.push(p),
                Err(_) => {}
            }
        }
    }
    out.sort();
    out
}

fn lower_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Read-me, licence, checksum and installer-script files: not installed.
fn is_extra(p: &Path) -> bool {
    let n = lower_name(p);
    ["readme", "license", "licence", "changelog", "third_party", "third-party", "notice", "sha256sums"].iter().any(|w| n.starts_with(w))
        || matches!(ext(&n).as_str(), "md" | "bat" | "cmd" | "ps1" | "sh" | "pdb" | "sha256" | "url" | "lnk")
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}

/// The folder the files start in: down through folders that hold one folder
/// and nothing else but read-mes.
fn descend(root: &Path) -> PathBuf {
    let mut root = root.to_path_buf();
    for _ in 0..4 {
        let kept: Vec<PathBuf> = entries(&root).into_iter().filter(|p| !(p.is_file() && is_extra(p))).collect();
        match kept.as_slice() {
            [only] if only.is_dir() => root = only.clone(),
            _ => break,
        }
    }
    root
}

/// A folder named `name` (any case) under `root`, at most `depth` deep, the shallowest first.
fn find_dir(root: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    let mut level = vec![root.to_path_buf()];
    for _ in 0..depth {
        let mut next = Vec::new();
        for d in level {
            for p in entries(&d).into_iter().filter(|p| p.is_dir() && !["source", "src", "docs", "doc", "tools", "examples", "sdk"].contains(&lower_name(p).as_str())) {
                if lower_name(&p) == name {
                    return Some(p);
                }
                next.push(p);
            }
        }
        level = next;
    }
    None
}

/// `src`'s files (extras left out) to the same places under `dst`.
fn tree(src: &Path, dst: &Path, out: &mut Vec<(PathBuf, PathBuf)>) {
    for f in walk(src).into_iter().filter(|f| !is_extra(f)) {
        if let Ok(rel) = f.strip_prefix(src) {
            out.push((f.clone(), dst.join(rel)));
        }
    }
}

/// Where each unpacked file goes (see the module's notes): `mods` is our mods
/// folder, `emu` the folder of `victory.exe`; `vise`: the mod says it is a
/// VISE plugin.
pub fn layout(unpacked: &Path, mods: &Path, emu: &Path, vise: bool) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let root = descend(unpacked);
    let mut out = Vec::new();
    let top: Vec<PathBuf> = entries(&root).into_iter().filter(|p| p.is_file() && !is_extra(p)).collect();
    let has = |n: &str| top.iter().any(|p| lower_name(p) == n);
    let code = |p: &PathBuf| matches!(ext(&lower_name(p)).as_str(), "dll" | "asi");
    let vise_dirs = ["plugins", "scripts", "profiles"];
    if has("xinput1_4.dll") && has("vise_core.dll") {
        // VISE itself.
        tree(&root, emu, &mut out);
        out.retain(|(_, d)| !(lower_name(d) == "vise.ini" && d.is_file()));
    } else if let Some(m) = find_dir(&root, "mods", 3) {
        tree(&m, mods, &mut out);
        for d in vise_dirs {
            if let Some(v) = find_dir(&root, d, 3).filter(|v| !v.starts_with(&m)) {
                tree(&v, &emu.join(d), &mut out);
            }
        }
    } else if top.iter().any(code) {
        let to = if vise { emu.join("plugins") } else { mods.to_path_buf() };
        for f in walk(&root).into_iter().filter(|f| !is_extra(f)) {
            let Ok(rel) = f.strip_prefix(&root) else { continue };
            let n = lower_name(&f);
            let at_top = rel.components().count() == 1;
            if at_top && PROXIES.contains(&n.as_str()) {
                out.push((f.clone(), emu.join(rel)));
            } else if at_top && ext(&n) == "luau" {
                out.push((f.clone(), emu.join("scripts").join(rel)));
            } else {
                out.push((f.clone(), to.join(rel)));
            }
        }
    } else if vise_dirs.iter().any(|d| find_dir(&root, d, 3).is_some()) {
        // A VISE plugin or script pack, at the top or in a folder such as `bin`.
        for d in vise_dirs {
            if let Some(v) = find_dir(&root, d, 3) {
                tree(&v, &emu.join(d), &mut out);
            }
        }
    } else if top.iter().any(|p| ext(&lower_name(p)) == "luau") {
        tree(&root, &emu.join("scripts"), &mut out);
    } else {
        return Err("its files are not mods this launcher knows where to put: open its page for how to install it".into());
    }
    if out.is_empty() {
        return Err("its release holds no files to install".into());
    }
    Ok(out)
}

/// The mods installed from here: id and release tag.
pub fn installed() -> HashMap<String, String> {
    let dir = base().join("installed");
    let mut m = HashMap::new();
    for p in entries(&dir).into_iter().filter(|p| ext(&lower_name(p)) == "txt") {
        let id = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let tag = std::fs::read_to_string(&p).ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("tag=").map(str::to_string))).unwrap_or_default();
        m.insert(id, tag);
    }
    m
}

/// Downloads, checks and installs a plan; or, for a program, starts it.
/// `Ok`: what was done, for the log.
pub fn install(plan: &Plan, mods: &Path, emu: &Path) -> Result<String, String> {
    let dir = base().join("downloads").join(safe_name(&plan.id));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    let files: Vec<PathBuf> = plan.assets().into_iter().map(|a| download(a, &dir)).collect::<Result<_, _>>()?;
    let unchecked = plan.assets().iter().filter(|a| a.sha256.is_none()).count();
    let note = if unchecked > 0 { " (GitHub gives no SHA-256 for it, so it could not be checked)" } else { ", SHA-256 checked" };
    if let Kind::Program(_) = plan.kind {
        let exe = &files[0];
        Command::new(exe).current_dir(&dir).spawn().map_err(|e| format!("could not start {}: {e}", exe.display()))?;
        return Ok(format!("downloaded{note}; started {} (it installs itself)", exe.display()));
    }
    let unpacked = match plan.kind {
        Kind::Archive(_) => {
            let to = dir.join("unpacked");
            unzip(&files[0], &to)?;
            to
        }
        _ => {
            let to = dir.join("files");
            std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
            for f in &files {
                std::fs::rename(f, to.join(f.file_name().unwrap_or_default())).map_err(|e| e.to_string())?;
            }
            to
        }
    };
    let copies = layout(&unpacked, mods, emu, plan.vise)?;
    // A version installed before comes out first.
    if manifest(&plan.id).is_file() {
        remove(&plan.id)?;
    }
    let backups = base().join("installed").join(format!("{}-backup", safe_name(&plan.id)));
    let mut lines = vec![format!("tag={}", plan.tag)];
    for (i, (src, dst)) in copies.iter().enumerate() {
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
        }
        if dst.is_file() && std::fs::read(dst).ok() != std::fs::read(src).ok() {
            std::fs::create_dir_all(&backups).map_err(|e| e.to_string())?;
            let bak = backups.join(format!("{i}-{}", lower_name(dst)));
            std::fs::copy(dst, &bak).map_err(|e| format!("could not keep {}: {e}", dst.display()))?;
            lines.push(format!("backup={}|{}", dst.display(), bak.display()));
        }
        std::fs::copy(src, dst).map_err(|e| format!("could not write {} (is the game running?): {e}", dst.display()))?;
        lines.push(format!("file={}", dst.display()));
    }
    std::fs::create_dir_all(base().join("installed")).map_err(|e| e.to_string())?;
    std::fs::write(manifest(&plan.id), lines.join("\r\n") + "\r\n").map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&dir);
    let for_vise = copies.iter().any(|(_, d)| d.starts_with(emu.join("plugins")) || d.starts_with(emu.join("scripts")));
    let vise_note = if for_vise && !emu.join("vise_core.dll").is_file() {
        ". It runs on VISE, which is not beside victory.exe yet: install VISE too (Scripts section)".to_string()
    } else {
        // Also after VISE itself, for script packs installed before it.
        let tuned = tune_vise_ini(emu);
        if tuned.is_empty() { String::new() } else { format!("; vise.ini: {}", tuned.join(", ")) }
    };
    let places: Vec<String> = {
        let mut p: Vec<String> = copies.iter().filter_map(|(_, d)| d.parent().map(|x| x.display().to_string())).collect();
        p.sort();
        p.dedup();
        p.into_iter().take(3).collect()
    };
    Ok(format!("downloaded{note}; {} file(s) installed in {}{vise_note}", copies.len(), places.join(", ")))
}

/// The settings VISE's scripts need, in `vise.ini` beside `victory.exe` (left alone when VISE
/// is not there or no script is): a script slot for each script (`max_scripts`, 32 unless set,
/// 64 at most), room for the biggest script (`max_source_bytes`, raised to 256 KiB), and the
/// overlay on so scripts can draw. Limits are only ever raised; the first change keeps a copy
/// of the file as `vise.ini.before-scorpion`. Returns what changed, for the log.
fn tune_vise_ini(emu: &Path) -> Vec<String> {
    let ini = emu.join("vise.ini");
    let Ok(before) = std::fs::read_to_string(&ini) else { return Vec::new() };
    let scripts = emu.join("scripts");
    let luau = |p: &PathBuf| p.is_file() && ext(&lower_name(p)) == "luau";
    let count = entries(&scripts).iter().filter(|p| luau(p)).count() as u64;
    if count == 0 {
        return Vec::new();
    }
    let biggest = walk(&scripts).iter().filter(|p| luau(p)).filter_map(|p| p.metadata().ok()).map(|m| m.len()).max().unwrap_or(0);
    let nl = if before.contains("\r\n") || before.is_empty() { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = before.lines().map(str::to_string).collect();
    let mut said = Vec::new();
    // The line setting `key` (not a comment), and its number.
    let find = |lines: &[String], key: &str| {
        lines.iter().position(|l| l.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key)))
    };
    let number = |l: &str| l.split_once('=').and_then(|(_, v)| v.trim().parse::<u64>().ok());
    // Adds `line` under `[vise]` (made at the top when missing).
    let add = |lines: &mut Vec<String>, line: String| match lines.iter().position(|l| l.trim().eq_ignore_ascii_case("[vise]")) {
        Some(i) => lines.insert(i + 1, line),
        None => {
            lines.insert(0, line);
            lines.insert(0, "[vise]".into());
        }
    };
    let slots = count.clamp(32, 64);
    match find(&lines, "max_scripts") {
        Some(i) => {
            if let Some(n) = number(&lines[i]).filter(|&n| n < count) {
                lines[i] = format!("max_scripts = {slots}");
                said.push(format!("max_scripts {n} -> {slots}"));
            }
        }
        None if count > 32 => {
            add(&mut lines, format!("max_scripts = {slots}"));
            said.push(format!("max_scripts set to {slots}"));
        }
        None => {}
    }
    if count > 64 {
        said.push(format!("{count} scripts, but VISE loads 64 at most: move the ones you don't use out of {}", scripts.display()));
    }
    let room = biggest.max(256 * 1024);
    match find(&lines, "max_source_bytes") {
        Some(i) => {
            if let Some(n) = number(&lines[i]).filter(|&n| n < biggest) {
                lines[i] = format!("max_source_bytes = {room}");
                said.push(format!("max_source_bytes {n} -> {room}"));
            }
        }
        None if biggest > 64 * 1024 => {
            add(&mut lines, format!("max_source_bytes = {room}"));
            said.push(format!("max_source_bytes set to {room}"));
        }
        None => {}
    }
    let on = |l: &str| l.split_once('=').is_some_and(|(_, v)| ["true", "1", "on", "yes"].contains(&v.trim().to_ascii_lowercase().as_str()));
    let overlay = |l: &str| l.trim_start().trim_start_matches([';', '#']).split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("enable_overlay"));
    let set_on = find(&lines, "enable_overlay").is_some_and(|i| on(&lines[i]));
    if !set_on {
        match lines.iter().position(|l| overlay(l)) {
            Some(i) => lines[i] = "enable_overlay = true".into(),
            None => add(&mut lines, "enable_overlay = true".into()),
        }
        said.push("overlay on".into());
    }
    if !said.is_empty() {
        let copy = emu.join("vise.ini.before-scorpion");
        if !copy.is_file() {
            let _ = std::fs::copy(&ini, &copy);
        }
        let mut text = lines.join(nl);
        text.push_str(nl);
        if let Err(e) = std::fs::write(&ini, text) {
            return vec![format!("could not change vise.ini: {e}")];
        }
    }
    said
}

/// Takes out what Install put in, and puts back the files it replaced.
pub fn remove(id: &str) -> Result<String, String> {
    let m = manifest(id);
    let text = std::fs::read_to_string(&m).map_err(|_| "it was not installed from here".to_string())?;
    let mut n = 0;
    for l in text.lines() {
        if let Some(f) = l.strip_prefix("file=") {
            if std::fs::remove_file(f).is_ok() {
                n += 1;
            }
        }
    }
    for l in text.lines() {
        if let Some((dst, bak)) = l.strip_prefix("backup=").and_then(|b| b.split_once('|')) {
            std::fs::copy(bak, dst).map_err(|e| format!("could not put back {dst}: {e} (is the game running?)"))?;
        }
    }
    let _ = std::fs::remove_file(&m);
    let _ = std::fs::remove_dir_all(base().join("installed").join(format!("{}-backup", safe_name(id))));
    Ok(format!("{n} file(s) removed, and any it had replaced put back"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(name: &str) -> Asset {
        Asset { name: name.into(), url: format!("https://github.com/x/y/releases/download/v1/{name}"), size: 1000, sha256: None }
    }

    #[test]
    fn picks_the_windows_zip_for_victory_then_loose_files_then_a_program() {
        let k = choose(vec![a("Kerosene-0.12.1-alpha-larp.zip"), a("Kerosene-0.12.1-alpha-victory-darner.zip"), a("Kerosene-SHA256SUMS.txt")]);
        assert_eq!(k, Some(Kind::Archive(a("Kerosene-0.12.1-alpha-victory-darner.zip"))));
        let k = choose(vec![a("VISE-Developer-SDK-0.6.0-windows-x64.zip"), a("VISE-Linux-Runner-Bundle-0.6.0-linux-x64.tar.gz"), a("VISE-Runner-Bundle-0.6.0-windows-x64.zip")]);
        assert_eq!(k, Some(Kind::Archive(a("VISE-Runner-Bundle-0.6.0-windows-x64.zip"))));
        let k = choose(vec![a("SHA256SUMS.txt"), a("vi_radio.asi"), a("vi_radio.dll"), a("vi_radio.pdb"), a("insidefm.ini")]);
        assert_eq!(k, Some(Kind::Files(vec![a("vi_radio.asi"), a("insidefm.ini")])));
        assert_eq!(choose(vec![a("SixM-Setup-v0.2.38.exe"), a("SixM-Setup-v0.2.38.exe.sha256")]), Some(Kind::Program(a("SixM-Setup-v0.2.38.exe"))));
        assert_eq!(choose(vec![a("notes.txt")]), None);
    }

    #[test]
    fn reads_a_release_with_its_digests() {
        let text = r#"{"tag_name":"v1.1.0","html_url":"https://github.com/o/r/releases/tag/v1.1.0","assets":[
            {"name":"ViceNativeELS.asi","size":157000,"digest":"sha256:ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
             "browser_download_url":"https://github.com/o/r/releases/download/v1.1.0/ViceNativeELS.asi"},
            {"name":"evil.asi","size":1,"browser_download_url":"https://example.com/evil.asi"}]}"#;
        let p = parse_plan("els", text).unwrap();
        assert_eq!(p.tag, "v1.1.0");
        let Kind::Files(f) = &p.kind else { panic!("files") };
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].sha256.as_deref(), Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"));
        assert_eq!(repo_of("https://github.com/letilav0/VISE"), Some("letilav0/VISE".into()));
        assert_eq!(repo_of("https://codeberg.org/a/b"), None);
    }

    fn files(root: &Path, names: &[&str]) {
        for n in names {
            let p = root.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, n.as_bytes()).unwrap();
        }
    }

    fn catalogue() -> Vec<(String, String)> {
        [("vise", "VISE"), ("vise-street-scene", "VISE Street Scene"), ("kerosene", "Kerosene"), ("vicehustling", "VICEHUSTLING"), ("radio", "Radio")]
            .iter()
            .map(|(i, n)| (i.to_string(), n.to_string()))
            .collect()
    }

    #[test]
    fn finds_what_a_mod_needs_with_the_highest_version_asked() {
        // A catalogue line, then a read-me's list under a heading.
        let text = "VICEHUSTLING: a mod for story mode. Needs VISE 0.3.2+ on game build 1.0.2.1. Beta.\n\
                    Before you start you need:\n  - The game (build 1.0.2.1) that already plays through its runner.\n  \
                    - VISE 0.5.0 or newer installed in the runner's folder.\n\nInstall:\n  1. Close the game.\n\
                    You need to close the game first. Turn the radio on if you like.";
        let (found, other) = find_needs(text, &catalogue(), "vicehustling");
        assert_eq!(found, [("vise".to_string(), Some([0, 5, 0]))]);
        assert_eq!(other, ["The game (build 1.0.2.1) that already plays through its runner."]);
    }

    #[test]
    fn reads_requirement_headings_links_and_sentences() {
        let text = "# Mod\n## Requirements\n- VISE Street Scene\n- [VISE](https://github.com/x/VISE) v0.6+\n\n## Install\nCopy it.\n\
                    Requires: Kerosene. This also needs a save past the first mission.\n**Prerequisites**\n- **VISE** 0.7.1\n";
        let (found, other) = find_needs(text, &catalogue(), "mod");
        assert_eq!(found, [("vise-street-scene".to_string(), None), ("vise".to_string(), Some([0, 7, 1])), ("kerosene".to_string(), None)]);
        assert_eq!(other, ["a save past the first mission"]);
        // Its own name is not a requirement, and a plain word is not a name.
        assert!(find_needs("Requires VICEHUSTLING and the radio.", &catalogue(), "vicehustling").0.is_empty());
    }

    #[test]
    fn reads_versions() {
        assert_eq!(version("v0.6.0"), Some([0, 6, 0]));
        assert_eq!(version("VISE-0.5"), Some([0, 5, 0]));
        assert_eq!(version("1.3.1-beta"), Some([1, 3, 1]));
        assert_eq!(version("12"), Some([12, 0, 0]));
        assert_eq!(version("none"), None);
        assert!(version("0.5.0") < version("0.6"));
    }

    #[test]
    fn vise_ini_gets_room_for_big_scripts_and_the_overlay() {
        let t = std::env::temp_dir().join(format!("scorpion-vise-ini-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("scripts/lib")).unwrap();
        // No vise.ini (VISE not installed): nothing done.
        std::fs::write(t.join("scripts/a.luau"), vec![b'-'; 70_000]).unwrap();
        assert!(tune_vise_ini(&t).is_empty());
        std::fs::write(t.join("scripts/b.luau"), "x").unwrap();
        std::fs::write(t.join("scripts/lib/m.luau"), "x").unwrap();
        std::fs::write(t.join("vise.ini"), "[vise]\r\nmax_scripts = 32\r\nmax_source_bytes = 65536\r\n; enable_overlay = false\r\n").unwrap();
        let said = tune_vise_ini(&t);
        assert_eq!(said, ["max_source_bytes 65536 -> 262144", "overlay on"]);
        let text = std::fs::read_to_string(t.join("vise.ini")).unwrap();
        assert_eq!(text, "[vise]\r\nmax_scripts = 32\r\nmax_source_bytes = 262144\r\nenable_overlay = true\r\n");
        assert!(t.join("vise.ini.before-scorpion").is_file());
        // Again: nothing more to change.
        assert!(tune_vise_ini(&t).is_empty());
        // Missing settings are added under [vise].
        std::fs::write(t.join("vise.ini"), "[other]\nx = 1\n").unwrap();
        assert_eq!(tune_vise_ini(&t), ["max_source_bytes set to 262144", "overlay on"]);
        assert_eq!(std::fs::read_to_string(t.join("vise.ini")).unwrap(), "[vise]\nenable_overlay = true\nmax_source_bytes = 262144\n[other]\nx = 1\n");
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn places_vicehustlings_layout() {
        // bin\plugins and bin\scripts beside source, tools and docs; read-mes and installers stay out.
        let got = placed(
            &[
                "VH-1.3.1/START HERE.txt",
                "VH-1.3.1/Install.bat",
                "VH-1.3.1/bin/plugins/drug-inv.asi",
                "VH-1.3.1/bin/scripts/drug_cook.luau",
                "VH-1.3.1/bin/scripts/lib/drug_turf.luau",
                "VH-1.3.1/bin/scripts/drug_sounds/call.wav",
                "VH-1.3.1/source/plugin/drug_inv.c",
                "VH-1.3.1/tools/install.ps1",
                "VH-1.3.1/tools/ViseLoader.dll",
            ],
            false,
        )
        .unwrap();
        assert_eq!(got, ["E/plugins/drug-inv.asi", "E/scripts/drug_cook.luau", "E/scripts/drug_sounds/call.wav", "E/scripts/lib/drug_turf.luau"]);
    }

    fn placed(names: &[&str], vise: bool) -> Result<Vec<String>, String> {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let t = std::env::temp_dir().join(format!("scorpion-install-test-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&t);
        let (src, mods, emu) = (t.join("u"), t.join("M"), t.join("E"));
        files(&src, names);
        let out = layout(&src, &mods, &emu, vise);
        let _ = std::fs::remove_dir_all(&t);
        Ok(out?
            .into_iter()
            .map(|(_, d)| {
                let (head, rel) = if let Ok(r) = d.strip_prefix(&mods) { ("M", r) } else { ("E", d.strip_prefix(&emu).unwrap()) };
                format!("{head}/{}", rel.to_string_lossy().replace('\\', "/"))
            })
            .collect())
    }

    #[test]
    fn files_go_where_the_emulator_loads_them() {
        // ViceHook and its scripts, in a folder of their own in the zip.
        assert_eq!(
            placed(&["ViceMenu-1.0/ViceHook.dll", "ViceMenu-1.0/ViceMenu.asi", "ViceMenu-1.0/README.md", "ViceMenu-1.0/install.bat", "ViceMenu-1.0/scripts/garage/main.lua"], false).unwrap(),
            ["M/ViceHook.dll", "M/ViceMenu.asi", "M/scripts/garage/main.lua"]
        );
        // larp's layout: a mods folder.
        assert_eq!(placed(&["Larp/bin/mods/Bodyguard.asi", "Larp/bin/mods/Bodyguard/cfg.ini", "README.txt"], false).unwrap(), ["M/Bodyguard/cfg.ini", "M/Bodyguard.asi"]);
        // VISE itself, beside victory.exe.
        assert_eq!(
            placed(&["xinput1_4.dll", "vise_core.dll", "vise.ini", "plugins/vise-luau.asi", "LICENSE"], false).unwrap(),
            ["E/plugins/vise-luau.asi", "E/vise.ini", "E/vise_core.dll", "E/xinput1_4.dll"]
        );
        // A VISE plugin pack, and a mod that says it is a VISE plugin.
        assert_eq!(placed(&["plugins/skate.asi", "scripts/skate.luau"], false).unwrap(), ["E/plugins/skate.asi", "E/scripts/skate.luau"]);
        assert_eq!(placed(&["vault-open.asi", "vault-open.ini"], true).unwrap(), ["E/plugins/vault-open.asi", "E/plugins/vault-open.ini"]);
        // A proxy DLL goes beside victory.exe; a lone script to VISE's scripts.
        assert_eq!(placed(&["dxgi.dll", "Menu.asi"], false).unwrap(), ["M/Menu.asi", "E/dxgi.dll"]);
        assert_eq!(placed(&["lightbar.luau"], false).unwrap(), ["E/scripts/lightbar.luau"]);
        // VICEHUSTLING's layout: VISE's folders inside bin, with source and tools beside.
        assert_eq!(
            placed(&["V/bin/plugins/drug-inv.asi", "V/bin/scripts/drug_cook.luau", "V/bin/scripts/lib/drug_turf.luau", "V/source/scripts/x.luau", "V/tools/ViseLoader.dll", "V/Install.bat", "V/README.txt"], false).unwrap(),
            ["E/plugins/drug-inv.asi", "E/scripts/drug_cook.luau", "E/scripts/lib/drug_turf.luau"]
        );
        assert!(placed(&["lt_ui.bin", "readme.txt"], false).is_err());
    }

    #[test]
    fn vise_named_as_a_word_only() {
        assert!(says_vise("A VISE plugin that keeps the vault open"));
        assert!(!says_vise("revised and advised"));
    }
}
