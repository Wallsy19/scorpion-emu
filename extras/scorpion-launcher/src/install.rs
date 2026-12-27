//! One-click install of a mod or script from its GitHub release: the latest release's file is
//! downloaded, checked against the SHA-256 GitHub gives for it, unpacked, and its files put where
//! the engine loads them, all in the folder of `vodka.exe`:
//!
//! * mods that load by themselves (`.dll`, `.asi`): `mods`, the one place the engine loads them
//!   from, with their own folders and settings beside them;
//! * VISE's plugins (told by what the file offers, `vise_plugin_init`, not by its name): `plugins`;
//!   `.luau` scripts: `scripts`;
//! * VISE itself (`xinput1_4.dll` with `vise_core.dll`): beside the program. A mod that brings VISE
//!   along gets it recorded as VISE's own, and never replaces a newer one;
//! * a DLL that Windows loads from beside the program ([`PROXIES`]): there;
//! * a package's folder beside `mods` or `plugins`: beside them again;
//! * a release that is only a program or a setup: downloaded, checked and started, as the mod's
//!   own installer.
//!
//! What was put in is listed in `scorpion-mods\<id>.txt` in that folder, by places in it, so the
//! folder can be moved. A file replaced that was not put in from here is kept there too, so Remove
//! brings it back. The user's settings files are never replaced, listed or removed. The mods of the
//! launcher's earlier engine, and their records, are left alone.

use crate::mods::json;
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const AGENT: &str = "User-Agent: ScorpionAIOLauncher";
const NO_WINDOW: u32 = 0x0800_0000;
/// The largest download taken.
const MAX_BYTES: u64 = 1 << 30;
/// DLL names Windows loads from beside `vodka.exe` by itself: it, or the SDL3 it comes with, asks for them.
const PROXIES: [&str; 4] = ["xinput1_4.dll", "winmm.dll", "dxgi.dll", "version.dll"];
/// The folder of the records, in the engine's.
const RECORDS: &str = "scorpion-mods";
/// The engine's own folders: no mod writes there.
const ENGINE_DIRS: [&str; 7] = ["d3d12", "dlss", "fsr", "shader-replace", "ultrawide", "licenses", RECORDS];
/// The folders a package has where the engine has them: beside the program.
const PLACES: [&str; 4] = ["mods", "plugins", "scripts", "profiles"];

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

fn downloads() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ScorpionLauncher").join("downloads")
}

/// The folder in the engine's (`engine`: the folder of `vodka.exe`) it loads mods from.
pub fn mods_dir(engine: &Path) -> PathBuf {
    engine.join("mods")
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
    words(text).iter().any(|w| w == "vise")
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
    let repo = repo_of(&page).unwrap_or_default();
    let kind = choose(assets, &[id, repo.split('/').nth(1).unwrap_or("")]).ok_or("its latest release has no file this launcher can install: open its page")?;
    let body = v.get("body").and_then(json::Json::str).unwrap_or("").chars().take(20_000).collect();
    let mut p = Plan { id: id.to_string(), tag, page, kind, vise: false, body, before: Vec::new(), notes: Vec::new() };
    let size: u64 = p.assets().iter().map(|a| a.size).sum();
    if size > MAX_BYTES {
        return Err(format!("its file is too big for this launcher ({} MB): open its page", size >> 20));
    }
    if p.assets().iter().all(|a| made_for(&a.name) == Some(Engine::Other)) {
        p.notes.push((false, format!("Its release has only files made for another engine ({}): it may not work on this one.", p.assets()[0].name)));
    }
    Ok(p)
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

/// VISE's version in `dir`, by the list it comes with.
fn vise_version(dir: &Path) -> Option<[u32; 3]> {
    let text = std::fs::read_to_string(dir.join("vise-bundle.json")).ok()?;
    json::parse(text.trim_start_matches('\u{feff}'))?.get("version")?.str().and_then(version)
}

/// Letters and digits only, lowercase: "Phone-Mod_v7" is "phonemodv7".
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// [`plain`] without a version at the end: "phonemod".
fn plain_name(s: &str) -> String {
    let p = plain(s);
    let cut = p.trim_end_matches(|c: char| c.is_ascii_digit());
    cut.strip_suffix('v').filter(|c| cut.len() < p.len() && !c.is_empty()).map(str::to_string).unwrap_or(p)
}

/// Whether the mod `id` called `name` is in the engine's folder already, and its version when known:
/// installed from here, or put in by hand (VISE by its core, another by a file or folder of its name).
fn present(id: &str, name: &str, emu: Option<&Path>) -> Option<Option<[u32; 3]>> {
    let emu = emu?;
    let record = Record::read(emu, id);
    if id == "vise" {
        // What VISE says of itself counts: it can be newer than the one installed from here.
        return emu.join("vise_core.dll").is_file().then(|| vise_version(emu).or_else(|| record.and_then(|r| version(&r.tag))));
    }
    if let Some(r) = record
        && (r.files.is_empty() || r.files.iter().any(|f| emu.join(f).is_file()))
    {
        return Some(version(&r.tag));
    }
    let names = [plain_name(id), plain_name(name)];
    let ours = |p: &Path| names.contains(&plain_name(&stem(p)));
    let file = |dir: &str, kinds: &[&str]| entries(&emu.join(dir)).iter().any(|p| p.is_file() && kinds.contains(&ext(&lower_name(p)).as_str()) && ours(p));
    let folder = || entries(emu).iter().any(|p| p.is_dir() && !ENGINE_DIRS.contains(&lower_name(p).as_str()) && !PLACES.contains(&lower_name(p).as_str()) && ours(p));
    (file("mods", &["dll", "asi"]) || file("plugins", &["asi"]) || file("scripts", &["luau"]) || folder()).then_some(None)
}

/// The mod's plan with what it needs: the requirements missing or too old planned first
/// (theirs before them), the rest as notes. Read: the catalogue's text, the repository's
/// description, its read-me and the release's notes.
pub fn plan_all(m: &crate::mods::Mod, catalogue: &[crate::mods::Mod], emu: Option<&Path>) -> Result<Plan, String> {
    let mut p = plan(&m.id, &m.repo_url, &m.name, &format!("{} {}", m.description, m.about))?;
    let (mut before, mut notes, mut seen) = (Vec::new(), std::mem::take(&mut p.notes), vec![m.id.clone()]);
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
        let have = present(&id, &r.name, emu);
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
                notes.extend(rp.notes.iter().map(|(ok, n)| (*ok, format!("{}: {n}", r.name))));
                before.push((format!("{} {} (it needs {}{want}; {why}): {}", r.name, rp.tag, r.name, rp.summary()), rp));
            }
            Err(e) => notes.push((false, format!("It needs {}{want}, which can't be installed from here: {e}.", r.name))),
        }
    }
}

// ---------------------------------------------------------------- which of a release's files

fn ext(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The words of a file's name, lowercase.
fn words(name: &str) -> Vec<String> {
    name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// The engine a file is made for, by its name; the later, the better for ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Engine {
    Other,
    Any,
    /// The project VODKA grew out of: its mods load in ours.
    Larp,
    Vodka,
}

/// Engines whose builds of a mod do not (always) work in ours.
const OTHER_ENGINES: [&str; 13] =
    ["victory", "darner", "pengvin", "kelvaroq", "revive", "jaxe", "whiskey", "xmem", "bogdy", "scarlett", "gimmzy", "gimzzy", "justcity"];

fn engine_word(w: &str) -> Option<Engine> {
    match w {
        "vodka" => Some(Engine::Vodka),
        "larp" | "larpcity" => Some(Engine::Larp),
        _ => OTHER_ENGINES.contains(&w).then_some(Engine::Other),
    }
}

/// `None`: not for a Windows PC, or not a mod at all (source code, a server...).
fn made_for(name: &str) -> Option<Engine> {
    let w = words(name);
    let never = |w: &String| {
        ["linux", "macos", "darwin", "osx", "ubuntu", "android", "ps4", "ps5", "sha256", "source"].iter().any(|n| w.starts_with(n))
            || ["src", "sdk", "devkit", "developer", "server", "symbols", "debug", "pdb", "corresponding", "trailer", "aarch64", "arm64"].contains(&w.as_str())
    };
    if w.iter().any(never) {
        return None;
    }
    Some(w.iter().filter_map(|w| engine_word(w)).fold(None, |best: Option<Engine>, e| best.filter(|b| *b >= e).or(Some(e))).unwrap_or(Engine::Any))
}

/// How much a file looks like the mod itself, whole, for this PC; `known`: the mod's names, [`plain`].
fn score(name: &str, known: &[String]) -> i32 {
    let mut s = 0;
    for w in words(name) {
        s += match w.as_str() {
            // Only a part of it, or something beside it.
            "update" | "upgrade" | "patch" | "hotfix" | "only" => -6,
            "example" | "examples" | "hello" | "sample" | "template" | "package" | "importer" | "relay" | "runtimes" | "model" | "symbol" => -6,
            "manager" | "installer" | "setup" | "easysetup" | "tool" | "tools" | "launcher" | "loader" | "workshop" | "manual" | "optional" => -4,
            "lite" | "mini" | "demo" | "online" | "standalone" | "experimental" | "nightly" => -2,
            "with" | "vicehook" => -1,
            "full" | "complete" | "allinone" => 2,
            "mod" => 2,
            // VISE is in the catalogue, so its build of a mod can always be made to run.
            "vise" | "windows" | "win" | "win64" | "x64" | "nvidia" | "rtx" => 1,
            "amd" | "radeon" | "rdna" | "intel" => -3,
            "en" | "english" => 1,
            "br" | "pt" | "fr" | "french" | "de" | "es" | "ru" | "cn" | "zh" | "turkce" => -1,
            _ => 0,
        };
    }
    // Its title: up to the version, which is no part of what the mod is called.
    let numbered = |w: &String| w.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit());
    let w = words(&stem(Path::new(name)));
    let p = plain_name(&w.iter().enumerate().take_while(|(i, w)| *i == 0 || !numbered(w)).map(|(_, w)| w.as_str()).collect::<String>());
    if known.iter().any(|k| p.contains(k.as_str()) || (p.len() >= 6 && k.contains(&p))) {
        s += 4;
    }
    s
}

/// The release's file to install: its best Windows zip or its loose mod files, whichever is the mod,
/// else its program or setup. Files for our engine come first, those for others only when there is
/// nothing else. `names`: what the mod is called.
pub fn choose(assets: Vec<Asset>, names: &[&str]) -> Option<Kind> {
    let known: Vec<String> = names.iter().map(|n| plain(n)).filter(|n| n.len() >= 4).collect();
    let usable: Vec<(Engine, i32, Asset)> = assets.into_iter().filter_map(|a| Some((made_for(&a.name)?, score(&a.name, &known), a))).collect();
    let worth = |(e, s, a): &(Engine, i32, Asset), bonus: i32| {
        let has = |list: &[&str]| words(&a.name).iter().any(|w| list.contains(&w.as_str()));
        let more = match ext(&a.name).as_str() {
            // One that does not fit the limit gives way to a smaller one, but not to an update alone.
            _ if a.size > MAX_BYTES => -9,
            // A launcher in a zip has nothing the engine loads: its setup, if there is one.
            "zip" if has(&["launcher"]) => -150,
            "exe" if has(&["setup", "installer"]) => 8,
            _ => 0,
        };
        s + bonus
            + more
            + match e {
                Engine::Other => -1000,
                Engine::Any => 0,
                Engine::Larp => 20,
                Engine::Vodka => 40,
            }
    };
    let best = |kinds: &[&str], bonus: i32| {
        // Among equals, the plainest name.
        let i = (0..usable.len()).filter(|&i| kinds.contains(&ext(&usable[i].2.name).as_str())).max_by_key(|&i| (worth(&usable[i], bonus), std::cmp::Reverse(usable[i].2.name.len())))?;
        Some((worth(&usable[i], bonus), i))
    };
    let zip = best(&["zip"], 2);
    let code = best(&["asi", "dll", "luau"], 0);
    let exe = best(&["exe"], -100);
    let (_, pick) = [exe, code, zip].into_iter().flatten().max_by_key(|(w, _)| *w)?;
    let first = usable[pick].clone();
    match ext(&first.2.name).as_str() {
        "zip" => Some(Kind::Archive(first.2)),
        "exe" => Some(Kind::Program(first.2)),
        _ => Some(Kind::Files(loose(usable, &first))),
    }
}

/// The loose files of the mod `best` is a part of: its code, one build of each, and what lies beside it.
fn loose(usable: Vec<(Engine, i32, Asset)>, best: &(Engine, i32, Asset)) -> Vec<Asset> {
    // The name without the engine's, so that one mod's builds count as one.
    let bare = |n: &str| words(&stem(Path::new(n))).into_iter().filter(|w| engine_word(w).is_none()).collect::<String>();
    let code = |a: &Asset| matches!(ext(&a.name).as_str(), "asi" | "dll" | "luau");
    let side = |a: &Asset| {
        let listing = ["latest", "manifest", "version", "versions", "update", "release", "metadata", "package"];
        matches!(ext(&a.name).as_str(), "ini" | "toml" | "json" | "cfg" | "bin" | "dat" | "pak" | "ztd") && !words(&a.name).iter().any(|w| listing.contains(&w.as_str()))
    };
    let mut out: Vec<(Engine, Asset)> = Vec::new();
    for (e, s, a) in usable {
        if (code(&a) && (s >= 0 || s + 4 > best.1) && (e != Engine::Other || best.0 == Engine::Other)) || side(&a) {
            // Another engine's build of the same file, or a DLL and an .asi of one mod: one is kept.
            let twin = out.iter().position(|(_, o)| code(o) && code(&a) && bare(&o.name) == bare(&a.name) && (ext(&o.name) == "luau") == (ext(&a.name) == "luau"));
            match twin {
                Some(i) if (e, ext(&a.name) == "asi") > (out[i].0, ext(&out[i].1.name) == "asi") => out[i] = (e, a),
                Some(_) => {}
                None => out.push((e, a)),
            }
        }
    }
    out.into_iter().map(|(_, a)| a).collect()
}

// ---------------------------------------------------------------- the download and what is in it

/// A file name safe to write: no folders, no odd characters.
fn safe_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || " ._-+()".contains(c) { c } else { '_' }).collect();
    let n = n.trim_matches(['.', ' ']).to_string();
    if n.is_empty() { "download".into() } else { n }
}

/// Whether `place` (its parts separated by `\`) stays in the folder it is joined to.
fn inside(place: &str) -> bool {
    let device = |p: &str| {
        let n = p.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
        ["con", "prn", "aux", "nul"].contains(&n.as_str()) || (n.len() == 4 && (n.starts_with("com") || n.starts_with("lpt")) && n.ends_with(|c: char| c.is_ascii_digit()))
    };
    let good = |p: &str| {
        !p.is_empty() && !p.ends_with(['.', ' ']) && !device(p) && !p.contains(|c: char| c.is_control() || "/:*?\"<>|".contains(c))
    };
    place.split('\\').all(good)
}

fn download(a: &Asset, dir: &Path) -> Result<PathBuf, String> {
    let file = dir.join(safe_name(&a.name));
    let f = file.to_string_lossy().into_owned();
    let max = MAX_BYTES.to_string();
    let ok = Command::new(system32("curl.exe"))
        .args(["-L", "--fail", "-s", "-S", "-m", "3600", "--max-filesize", &max, "-H", AGENT, "-o", &f, &a.url])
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

/// Unpacks a zip with Windows' own tar: not at all if a name in it leads out of `to`, and checked
/// again once unpacked.
fn unzip(zip: &Path, to: &Path) -> Result<(), String> {
    const OUT: &str = "the archive holds a link or a path outside its folder: not installed";
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let list = Command::new(system32("tar.exe")).arg("-tf").arg(zip).creation_flags(NO_WINDOW).output().map_err(|e| format!("could not run tar ({e})"))?;
    if !list.status.success() {
        return Err("the archive could not be read".into());
    }
    let leaves = |n: &str| n.starts_with(['/', '\\']) || n.as_bytes().get(1) == Some(&b':') || n.split(['/', '\\']).any(|p| p == "..");
    if String::from_utf8_lossy(&list.stdout).lines().any(leaves) {
        return Err(OUT.into());
    }
    let ok = Command::new(system32("tar.exe")).arg("-xf").arg(zip).arg("-C").arg(to).creation_flags(NO_WINDOW).status().is_ok_and(|s| s.success());
    if !ok {
        return Err("the archive could not be unpacked".into());
    }
    let root = to.canonicalize().map_err(|e| e.to_string())?;
    for f in walk(to) {
        let meta = std::fs::symlink_metadata(&f).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() || !f.canonicalize().is_ok_and(|c| c.starts_with(&root)) {
            return Err(OUT.into());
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

fn stem(p: &Path) -> String {
    p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn is_code(p: &Path) -> bool {
    matches!(ext(&lower_name(p)).as_str(), "dll" | "asi")
}

/// Read-me, licence, checksum and installer files: not installed.
fn is_extra(p: &Path) -> bool {
    let n = lower_name(p);
    let kind = ext(&n);
    let paper = ["readme", "read me", "license", "licence", "changelog", "credits", "third_party", "third-party", "notice", "sha256sums", "start here"];
    (matches!(kind.as_str(), "" | "txt" | "htm" | "html" | "pdf" | "rtf") && paper.iter().any(|w| n.starts_with(w)))
        || (["install", "uninstall", "setup"].iter().any(|w| n.starts_with(w)) && matches!(kind.as_str(), "exe" | "msi" | "txt" | "py"))
        || matches!(kind.as_str(), "md" | "bat" | "cmd" | "ps1" | "sh" | "pdb" | "lib" | "exp" | "sha256" | "url" | "lnk")
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}

/// The folder the files start in: down through folders that hold one folder and nothing else but
/// read-mes, up to one the engine has too.
fn descend(root: &Path) -> PathBuf {
    let mut root = root.to_path_buf();
    for _ in 0..4 {
        let kept: Vec<PathBuf> = entries(&root).into_iter().filter(|p| !(p.is_file() && is_extra(p))).collect();
        match kept.as_slice() {
            [only] if only.is_dir() && !PLACES.contains(&lower_name(only).as_str()) => root = only.clone(),
            _ => break,
        }
    }
    root
}

// ---------------------------------------------------------------- what a program file says of itself

/// Reads bytes of a program file: from where, how many; `None` past its end.
type Bytes<'a> = &'a dyn Fn(usize, usize) -> Option<Vec<u8>>;

/// The functions a 64-bit DLL offers and the DLLs it loads with.
#[derive(Default)]
struct Pe {
    exports: Vec<String>,
    /// Lowercase.
    imports: Vec<String>,
}

impl Pe {
    fn read(file: &Path) -> Option<Pe> {
        use std::io::{Read, Seek, SeekFrom};
        // Only the parts asked for: some mods are hundreds of MB.
        let file = std::fs::File::open(file).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        Pe::parse(&|at, n| {
            let mut b = vec![0; n.min(len.checked_sub(at)?)];
            (&file).seek(SeekFrom::Start(at as u64)).ok()?;
            (&file).read_exact(&mut b).ok()?;
            Some(b)
        })
    }

    fn offers(&self, name: &str) -> bool {
        self.exports.iter().any(|e| e == name)
    }

    fn uses(&self, dll: &str) -> bool {
        self.imports.iter().any(|i| i == dll)
    }

    /// A plugin VISE starts (it calls `vise_plugin_init`), not a mod that starts by itself.
    fn is_plugin(&self) -> bool {
        self.offers("vise_plugin_init") || self.uses("vise_core.dll")
    }

    /// Reads the headers only. `bytes` may give fewer than asked for at the end of the file.
    fn parse(bytes: Bytes) -> Option<Pe> {
        let u16_at = |o: usize| Some(usize::from(u16::from_le_bytes(bytes(o, 2)?.try_into().ok()?)));
        let u32_at = |o: usize| Some(u32::from_le_bytes(bytes(o, 4)?.try_into().ok()?) as usize);
        let head = u32_at(0x3C)?;
        if bytes(0, 2)? != b"MZ" || bytes(head, 4)? != b"PE\0\0" || u16_at(head + 4)? != 0x8664 {
            return None;
        }
        let (sections, opt) = (u16_at(head + 6)?, head + 24);
        let table = opt + u16_at(head + 20)?;
        if u16_at(opt)? != 0x20B {
            return None;
        }
        // Where the file holds the byte that lies at `rva` once loaded.
        let at = |rva: usize| {
            (0..sections).find_map(|i| {
                let s = table + 40 * i;
                let (start, len, raw) = (u32_at(s + 12)?, u32_at(s + 16)?, u32_at(s + 20)?);
                (rva >= start && rva - start < len).then(|| raw + (rva - start))
            })
        };
        let text = |rva: usize| {
            let s = bytes(at(rva)?, 512)?;
            Some(String::from_utf8_lossy(&s[..s.iter().position(|&c| c == 0)?]).into_owned())
        };
        let dirs = u32_at(opt + 108)?;
        let dir = |i: usize| if i < dirs { u32_at(opt + 112 + 8 * i).filter(|&r| r != 0) } else { None };
        let mut pe = Pe::default();
        if let Some(e) = dir(0).and_then(at) {
            let (count, names) = (u32_at(e + 24)?, u32_at(e + 32)?);
            pe.exports = (0..count.min(20_000)).map_while(|i| text(u32_at(at(names + 4 * i)?)?)).collect();
        }
        // The DLLs it loads with, then those it loads when first used: a list each, its end a zero.
        for (i, size, name) in [(1, 20, 12), (13, 32, 4)] {
            let Some(list) = dir(i).and_then(at) else { continue };
            let found = (0..1000).map_while(|n| text(u32_at(list + n * size + name).filter(|&r| r != 0)?));
            pe.imports.extend(found.map(|n| n.to_lowercase()));
        }
        Some(pe)
    }
}

// ---------------------------------------------------------------- where each file goes

/// A file and its place in the engine's folder, the parts separated by `\`.
type Placed = (PathBuf, String);

/// Where a release's files go.
#[derive(Default, Debug)]
struct Layout {
    files: Vec<Placed>,
    /// VISE's own files the mod brought along and that are wanted, and the version they are of.
    vise: Vec<Placed>,
    vise_tag: String,
    /// What the user should know, a sentence each.
    notes: Vec<String>,
}

/// Packages whose own installer puts files elsewhere than their folders say: the plugin they are
/// told by, the place as unpacked and the place it wants.
const MOVES: [(&str, &str, &str); 2] = [
    ("plugins\\leonidaexchange.asi", "scripts\\lib\\lx_", "LeonidaExchange\\lib\\lx_"),
    ("plugins\\leonidaexchange.asi", "scripts\\leonida_exchange.luau", "LeonidaExchange\\leonida_exchange.luau"),
];

/// `rel` under `dst` ("" is the engine's folder itself).
fn under(dst: &str, rel: &Path) -> String {
    let parts = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
    std::iter::once(dst.to_string()).filter(|d| !d.is_empty()).chain(parts).collect::<Vec<_>>().join("\\")
}

/// `src`'s files (extras left out) to the same places under `dst`.
fn tree(src: &Path, dst: &str, out: &mut Vec<Placed>) {
    for f in walk(src).into_iter().filter(|f| !is_extra(f)) {
        if let Ok(rel) = f.strip_prefix(src) {
            let place = under(dst, rel);
            out.push((f, place));
        }
    }
}

/// Whether folder `d` of a release can hold what is installed: not its source, papers or tools, and
/// not another engine's or system's build (`others`: that engine's too).
fn wanted(d: &Path, others: bool) -> bool {
    let n = lower_name(d);
    let not = ["docs", "doc", "tools", "examples", "example", "optional", "licenses", "license", "licences", "licence", "__macosx", "include"];
    !not.contains(&n.as_str()) && !n.starts_with('.') && made_for(&n).is_some_and(|e| others || e != Engine::Other)
}

/// `root` and the folders in it, the outermost first and ours before others among equals.
fn folders(root: &Path, others: bool) -> Vec<PathBuf> {
    let mut out = vec![root.to_path_buf()];
    let mut level = out.clone();
    for _ in 0..4 {
        level = level.iter().flat_map(|d| entries(d)).filter(|p| p.is_dir() && wanted(p, others)).collect();
        level.sort_by_key(|p| std::cmp::Reverse(made_for(&lower_name(p))));
        out.extend(level.iter().cloned());
    }
    out
}

/// Whether `dir` holds a file that is installed, of one of `kinds` (none given: any).
fn holds(dir: &Path, kinds: &[&str]) -> bool {
    walk(dir).iter().any(|f| !is_extra(f) && (kinds.is_empty() || kinds.contains(&ext(&lower_name(f)).as_str())))
}

/// The build for our engine in a release that has one folder for each: VODKA's, else larp's.
fn variant(root: PathBuf) -> PathBuf {
    let mut builds: Vec<PathBuf> = entries(&root).into_iter().filter(|d| d.is_dir() && made_for(&lower_name(d)) >= Some(Engine::Larp) && holds(d, &["dll", "asi", "luau"])).collect();
    builds.sort_by_key(|d| std::cmp::Reverse(made_for(&lower_name(d))));
    builds.first().map_or(root, |d| descend(d))
}

/// Each file's place by the release's own folders: `mods`, `plugins`, `scripts` and `profiles` as
/// the engine has them, wherever they are, with what lies beside them; else its loose files.
/// `others`: another engine's build too. Second: the folder of the VISE it brings. Third: its code
/// lay loose, not in a folder that says what it is.
fn arrange(root: &Path, others: bool) -> (Vec<Placed>, Option<PathBuf>, bool) {
    let all = folders(root, others);
    let named = |c: &Path| PLACES.contains(&lower_name(c).as_str());
    // Not one inside another: a mod's own `scripts`.
    let free = |d: &Path| !d.ancestors().skip(1).take_while(|a| *a != root && a.starts_with(root)).any(named);
    let find = |name: &str, kinds: &[&str]| all.iter().skip(1).find(|d| lower_name(d) == name && free(d) && holds(d, kinds)).cloned();
    let (mods, plugins, profiles) = (find("mods", &[]), find("plugins", &[]), find("profiles", &["json"]));
    let scripts = find("scripts", &["luau"]);
    // ViceHook's scripts lie beside it.
    let lua = if scripts.is_none() { find("scripts", &["lua"]) } else { None };
    let core = all.iter().find(|d| d.join("vise_core.dll").is_file() && d.join("xinput1_4.dll").is_file()).cloned();
    let top = |d: &Path, kinds: &[&str]| entries(d).iter().any(|f| f.is_file() && !is_extra(f) && kinds.contains(&ext(&lower_name(f)).as_str()));
    let code = ["dll", "asi"];

    let mut out = Vec::new();
    if let Some(m) = &mods {
        tree(m, "mods", &mut out);
    }
    if let Some(p) = &plugins {
        let says: Vec<Option<bool>> = entries(p).iter().filter(|f| f.is_file() && is_code(f)).map(|f| Pe::read(f).map(|pe| pe.is_plugin())).collect();
        // Some call the folder of mods that load by themselves "plugins" too.
        let native = !says.is_empty() && says.iter().all(|s| *s == Some(false));
        tree(p, if native { "mods" } else { "plugins" }, &mut out);
    }
    for (dir, to) in [(&scripts, "scripts"), (&lua, "mods\\scripts"), (&profiles, "profiles")] {
        if let Some(d) = dir {
            tree(d, to, &mut out);
        }
    }
    let above = |d: &Option<PathBuf>| d.as_deref().and_then(Path::parent).map(Path::to_path_buf);
    let mut bases: Vec<PathBuf> = [above(&mods), above(&plugins), core.clone()].into_iter().flatten().collect();
    // Beside `mods` or `plugins` the release is laid out as the engine's folder is.
    let mut mirror = !bases.is_empty();
    if bases.is_empty()
        && let Some(b) = above(&scripts).or_else(|| above(&lua))
    {
        mirror = !top(&b, &code);
        bases.push(b);
    }
    if bases.is_empty() {
        let loose = |kinds: &[&str]| all.iter().find(|d| (*d == root || (!named(d) && free(d))) && top(d, kinds)).cloned();
        if let Some(d) = loose(&code) {
            bases.push(d);
        } else if let Some(d) = loose(&["luau"]) {
            tree(&d, "scripts", &mut out);
        }
    }
    bases.dedup();
    let taken: Vec<PathBuf> = [&mods, &plugins, &scripts, &lua, &profiles].into_iter().flatten().chain(&bases).cloned().collect();
    for b in &bases {
        beside(b, mirror, others, &taken, &mut out);
    }
    (out, core, mods.is_none() && plugins.is_none() && !mirror)
}

/// The loose files and other folders of `dir`: beside the program too if `mirror`, else its code to
/// `mods` with the rest beside it. Folders in `taken` have their place already.
fn beside(dir: &Path, mirror: bool, others: bool, taken: &[PathBuf], out: &mut Vec<Placed>) {
    let has_core = dir.join("vise_core.dll").is_file();
    let (dirs, files): (Vec<PathBuf>, Vec<PathBuf>) = entries(dir).into_iter().filter(|p| p.is_dir() || !is_extra(p)).partition(|p| p.is_dir());
    let home = |n: &str| match n {
        _ if PROXIES.contains(&n) || n == "vise_core.dll" || (has_core && n == "vicehook.dll") => "",
        _ if n.starts_with("vise-") => "plugins",
        _ => "mods",
    };
    let homes: Vec<(String, &str)> = files.iter().filter(|f| is_code(f)).map(|f| (plain(&stem(f)), home(&lower_name(f)))).collect();
    let usual = if !mirror && homes.iter().any(|(_, h)| *h == "mods") { "mods" } else { "" };
    // What is not code goes beside the code of its name.
    let near = |f: &Path| {
        let p = plain(&stem(f));
        homes.iter().find(|(s, _)| p.len() >= 3 && s.len() >= 3 && (p.starts_with(s.as_str()) || s.starts_with(&p))).map_or(usual, |(_, h)| h)
    };
    for f in files {
        let n = lower_name(&f);
        let to = match ext(&n).as_str() {
            "dll" | "asi" => home(&n),
            "luau" => "scripts",
            _ if has_core && ["vise.ini", "vise-bundle.json", "vicehook.ini"].contains(&n.as_str()) => "",
            "ini" | "toml" | "cfg" | "dat" | "bin" | "pak" | "db" => near(&f),
            _ if mirror => continue,
            _ => near(&f),
        };
        let place = under(to, Path::new(f.file_name().unwrap_or_default()));
        out.push((f, place));
    }
    let pictures = ["screenshots", "screenshot", "preview", "previews", "images", "media", "pictures"];
    for d in dirs {
        let n = lower_name(&d);
        if taken.iter().any(|t| t.starts_with(&d)) || !wanted(&d, others) || (mirror && pictures.contains(&n.as_str())) {
            continue;
        }
        let name = d.file_name().unwrap_or_default().to_string_lossy().into_owned();
        tree(&d, &under(if mirror { "" } else { near(&d) }, Path::new(&name)), out);
    }
}

/// The file's name if it lies right in the engine's folder `dir`.
fn right_in<'a>(place: &'a str, dir: &str) -> Option<&'a str> {
    let (d, name) = place.split_once('\\')?;
    (d.eq_ignore_ascii_case(dir) && !name.contains('\\')).then_some(name)
}

/// Sends each mod in `mods` where it is started, by what the file says of itself: VISE's plugins to
/// `plugins` with what is theirs, the others stay. A mod for ViceHook stays if ViceHook is there, and
/// goes to VISE if that can stand in for it. `loose`: the release did not say, so `vise` (its text
/// names VISE) decides for a file that cannot be read.
fn settle(files: &mut [Placed], engine: &Path, loose: bool, vise: bool, notes: &mut Vec<String>) {
    let read: Vec<Option<Pe>> = files.iter().map(|(f, _)| is_code(f).then(|| Pe::read(f)).flatten()).collect();
    let hook = |p: &str| files.iter().any(|(_, r)| r.eq_ignore_ascii_case(p));
    let host = hook("mods\\ViceHook.dll") || engine.join("mods\\ViceHook.dll").is_file();
    let stands_in = |f: &Path| Pe::read(f).is_some_and(|p| p.offers("vise_compat_vicehook_init"));
    let bridge = files.iter().find(|(_, r)| r.eq_ignore_ascii_case("ViceHook.dll")).map_or_else(|| stands_in(&engine.join("ViceHook.dll")), |(f, _)| stands_in(f));
    let (mut go, mut stay, mut no_hook) = (Vec::new(), Vec::new(), false);
    for ((f, place), pe) in files.iter().zip(&read) {
        let Some(name) = right_in(place, "mods").filter(|_| is_code(f)) else { continue };
        let moves = match pe {
            Some(p) if p.is_plugin() => true,
            Some(p) if p.uses("vicehook.dll") && !host => {
                no_hook |= !bridge;
                bridge
            }
            Some(_) => false,
            None => name.to_lowercase().starts_with("vise-") || (loose && vise),
        };
        if moves { &mut go } else { &mut stay }.push(plain(&stem(Path::new(name))));
    }
    if no_hook {
        notes.push(format!(
            "It runs on ViceHook, which is missing: put ViceHook.dll in {}, or install VISE from this list and then this mod again (VISE's own ViceHook.dll can run it)",
            mods_dir(engine).display()
        ));
    }
    for (_, place) in files.iter_mut() {
        let Some((_, rest)) = place.split_once('\\').filter(|(d, _)| *d == "mods") else { continue };
        let first = plain(&stem(Path::new(rest.split('\\').next().unwrap_or(""))));
        let of = |list: &[String]| list.iter().any(|s| first == *s) || (first.len() >= 3 && list.iter().any(|s| s.len() >= 3 && (first.starts_with(s.as_str()) || s.starts_with(&first))));
        if (of(&go) && !stay.contains(&first)) || (loose && !go.is_empty() && stay.is_empty()) {
            *place = format!("plugins\\{rest}");
        }
    }
    // The engine loads `mods` in the order of the names and looks for what a file needs beside the
    // program: a DLL that another of the mod's files needs before its turn has to lie there.
    let asks: Vec<(String, Vec<String>)> = files.iter().zip(read).filter_map(|((_, r), p)| Some((r.clone(), p?.imports))).collect();
    for (_, place) in files.iter_mut() {
        let Some(name) = right_in(place, "mods").map(str::to_string).filter(|n| !n.eq_ignore_ascii_case("ViceHook.dll")) else { continue };
        let low = name.to_lowercase();
        if asks.iter().any(|(who, dlls)| dlls.contains(&low) && right_in(who, "mods").is_none_or(|w| w < name.as_str())) {
            *place = name;
        }
    }
    let low: Vec<String> = files.iter().map(|(_, r)| r.to_lowercase()).collect();
    for (told_by, from, to) in MOVES {
        if low.iter().any(|r| r == told_by) {
            for (_, place) in files.iter_mut().filter(|(_, r)| r.to_lowercase().starts_with(from)) {
                *place = format!("{to}{}", &place[from.len()..]);
            }
        }
    }
}

/// Whether `place` is one of VISE's own files. Other mods' plugins are called vise-something too.
fn is_vise_file(place: &str) -> bool {
    let p = place.to_lowercase();
    ["xinput1_4.dll", "vise_core.dll", "vise-bundle.json", "vise.ini", "vicehook.dll", "vicehook.ini"].contains(&p.as_str())
        || ["plugins\\.disabled\\", "plugins\\locales\\", "profiles\\"].iter().any(|d| p.starts_with(d))
        || right_in(&p, "plugins").is_some_and(|n| ["vise-luau", "vise-menu", "vise-menu-settings", "vise-mnk", "vise-vfs", "vise-console"].contains(&stem(Path::new(n)).as_str()))
}

/// Where each unpacked file goes (see the module's notes); `id`: the mod, `vise`: its text names VISE.
fn layout(unpacked: &Path, engine: &Path, id: &str, vise: bool) -> Result<Layout, String> {
    let root = variant(descend(unpacked));
    let mut l = Layout::default();
    let (mut files, mut core, mut loose) = arrange(&root, false);
    if files.is_empty() {
        (files, core, loose) = arrange(&root, true);
        if !files.is_empty() {
            l.notes.push("It is made for another engine: it may not work on this one".into());
        }
    }
    if files.is_empty() {
        return Err("its files are not mods this launcher knows where to put: open its page for how to install it".into());
    }
    settle(&mut files, engine, loose, vise, &mut l.notes);
    // One file for each place, none in the engine's own folders and no program beside its own.
    let mut seen = Vec::new();
    let mut left = Vec::new();
    files.retain(|(_, place)| {
        let p = place.to_lowercase();
        let first = p.split('\\').next().unwrap_or("").to_string();
        if ENGINE_DIRS.contains(&first.as_str()) {
            left.push(first);
            return false;
        }
        // VISE comes with a folder of sample scripts.
        let ok = !seen.contains(&p) && (p.contains('\\') || ext(&p) != "exe") && !p.starts_with("scripts\\examples\\");
        seen.push(p);
        ok
    });
    left.dedup();
    if !left.is_empty() {
        l.notes.push(format!("Left out: what it has for the engine's own folder ({})", left.join(", ")));
    }
    if let Some((_, bad)) = files.iter().find(|(_, p)| !inside(p)) {
        return Err(format!("it holds a file with a place that is not allowed ({bad}): not installed"));
    }
    if files.is_empty() {
        return Err("its release holds no files to install".into());
    }

    let there = engine.join("vise_core.dll").is_file();
    let is_proxy = |p: &str| p.eq_ignore_ascii_case("xinput1_4.dll");
    // Another mod's loader under the name of VISE's.
    let foreign = |f: &Path| core.is_none() && !Pe::read(f).is_some_and(|p| p.offers("vise_xinput_proxy_marker"));
    if there && files.iter().any(|(f, p)| is_proxy(p) && foreign(f)) {
        return Err("it brings its own xinput1_4.dll, which would replace VISE's and stop every plugin and script that runs on VISE: not installed".into());
    }
    let (has, brings) = (vise_version(engine), core.as_deref().and_then(vise_version));
    if core.is_some() && !there && engine.join("xinput1_4.dll").is_file() && !Pe::read(&engine.join("xinput1_4.dll")).is_some_and(|p| p.offers("vise_xinput_proxy_marker")) {
        return Err("VISE needs the name xinput1_4.dll, and another mod's file of that name is beside the program: take that mod out first".into());
    }
    let newer = there && brings > has && has.is_some();
    // A plugin of VISE's the user turned off stays off.
    let off = |place: &str| {
        let name = place.rsplit('\\').next().unwrap_or(place);
        right_in(place, "plugins").is_some() && !engine.join(place).is_file() && (engine.join("plugins\\.disabled").join(name).is_file() || engine.join(format!("{place}.disabled")).is_file())
    };
    if id == "vise" {
        if let (true, Some(h), Some(b)) = (there, has, brings)
            && h > b
        {
            return Err(format!("VISE {} is there already, newer than this release ({}): left as it is", show(h), show(b)));
        }
        files.retain(|(_, p)| !off(p));
        l.files = files;
        return Ok(l);
    }
    if core.is_none() {
        // Single parts of VISE it brings are not put over those there.
        let own = Record::read(engine, id).unwrap_or_default();
        files.retain(|(_, p)| !(there && is_vise_file(p) && engine.join(p).is_file() && !own.lists(p)));
        if files.is_empty() {
            return Err("its release holds only parts of VISE, and they are there already".into());
        }
        l.files = files;
        return Ok(l);
    }
    // VISE's own files are VISE's in the records too, so taking this mod out does not take them from
    // the others that run on it.
    let (own, rest): (Vec<Placed>, Vec<Placed>) = files.into_iter().partition(|(_, p)| is_vise_file(p));
    if rest.is_empty() {
        return Err("its release holds nothing but VISE: install VISE itself from the list".into());
    }
    l.vise_tag = if there && !newer { has } else { brings }.map(|v| format!("v{}", show(v))).unwrap_or_default();
    let lua = rest.iter().any(|(_, p)| p.to_lowercase().starts_with("scripts\\") && p.ends_with(".luau"));
    let assets = rest.iter().any(|(_, p)| p.to_lowercase().starts_with("mods\\stream\\")) || (rest.iter().any(|(_, p)| p.starts_with("mods\\")) && !rest.iter().any(|(f, p)| right_in(p, "mods").is_some() && is_code(f)));
    let hooks = rest.iter().any(|(f, p)| p.starts_with("plugins\\") && is_code(f) && Pe::read(f).is_some_and(|pe| pe.uses("vicehook.dll")));
    let mut extras = Vec::new();
    for (f, place) in own {
        let low = place.to_lowercase();
        let name = low.rsplit('\\').next().unwrap_or("").to_string();
        let exists = engine.join(&place).is_file();
        let take = if !there || (newer && exists) {
            true
        } else if exists || off(&place) {
            false
        } else if low.starts_with("plugins\\") {
            let need = (lua && name == "vise-luau.asi") || (assets && name == "vise-vfs.asi");
            if !need && low.matches('\\').count() == 1 && is_code(&f) {
                extras.push(name);
            }
            need
        } else {
            // Its description of a VISE that is not the one there would be wrong.
            newer || (hooks && low == "vicehook.dll") || !matches!(low.as_str(), "vise-bundle.json" | "vicehook.dll" | "vicehook.ini")
        };
        if take {
            l.vise.push((f, place));
        }
    }
    match (has, brings) {
        (_, Some(b)) if !there => l.notes.push(format!("VISE {} came with it", show(b))),
        (Some(h), Some(b)) if newer => l.notes.push(format!("VISE updated from {} to {}, which it brings", show(h), show(b))),
        (Some(h), Some(b)) if h > b => l.notes.push(format!("VISE {} kept: the mod brings an older one ({})", show(h), show(b))),
        _ => {}
    }
    if !extras.is_empty() {
        l.notes.push(format!("Not added: {}, extras of VISE's that you don't have (install VISE from the list for them)", extras.join(", ")));
    }
    l.files = rest;
    Ok(l)
}

// ---------------------------------------------------------------- what was put in

/// What was put in for one mod: `scorpion-mods\<id>.txt` in the engine's folder, its places from
/// there. Lines: `tag=`, `file=` each file, `backup=` a file that was there before and where it is kept.
#[derive(Default, Clone, Debug, PartialEq)]
struct Record {
    tag: String,
    files: Vec<String>,
    backups: Vec<(String, String)>,
}

fn same_place(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Record {
    fn file(engine: &Path, id: &str) -> PathBuf {
        engine.join(RECORDS).join(format!("{}.txt", safe_name(id)))
    }

    /// A line that leads out of the engine's folder is passed over: nothing there is ever touched.
    fn read(engine: &Path, id: &str) -> Option<Record> {
        let text = std::fs::read_to_string(Record::file(engine, id)).ok()?;
        let mut r = Record::default();
        for l in text.lines() {
            if let Some(tag) = l.strip_prefix("tag=") {
                r.tag = tag.to_string();
            } else if let Some(f) = l.strip_prefix("file=").filter(|f| inside(f)) {
                r.files.push(f.to_string());
            } else if let Some((to, kept)) = l.strip_prefix("backup=").and_then(|b| b.split_once('|'))
                && inside(to)
                && inside(kept)
                && kept.starts_with(RECORDS)
            {
                r.backups.push((to.to_string(), kept.to_string()));
            }
        }
        Some(r)
    }

    fn write(&self, engine: &Path, id: &str) -> Result<(), String> {
        let mut text = format!("tag={}\r\n", self.tag.replace(['\r', '\n'], " "));
        self.files.iter().for_each(|f| text += &format!("file={f}\r\n"));
        self.backups.iter().for_each(|(to, kept)| text += &format!("backup={to}|{kept}\r\n"));
        let file = Record::file(engine, id);
        let part = file.with_extension("part");
        let done = std::fs::create_dir_all(engine.join(RECORDS)).and_then(|()| std::fs::write(&part, text)).and_then(|()| std::fs::rename(&part, &file));
        done.map_err(|e| format!("could not write {}: {e}", file.display()))
    }

    fn backup(&self, place: &str) -> Option<&str> {
        self.backups.iter().find(|(to, _)| same_place(to, place)).map(|(_, kept)| kept.as_str())
    }

    fn lists(&self, place: &str) -> bool {
        self.files.iter().any(|f| same_place(f, place))
    }
}

/// The names of the records in the engine's folder.
fn records(engine: &Path) -> Vec<String> {
    entries(&engine.join(RECORDS)).iter().filter(|p| p.is_file() && ext(&lower_name(p)) == "txt").map(|p| stem(p)).collect()
}

/// The places other mods than `id` have files in (lowercase), and whose they are.
fn used_by_others(engine: &Path, id: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for other in records(engine).into_iter().filter(|o| !same_place(o, &safe_name(id))) {
        for f in Record::read(engine, &other).unwrap_or_default().files {
            m.insert(f.to_lowercase(), other.clone());
        }
    }
    m
}

/// The mods installed from here into the engine's folder: id and release tag.
pub fn installed(engine: Option<&Path>) -> HashMap<String, String> {
    let Some(engine) = engine else { return HashMap::new() };
    records(engine).into_iter().map(|id| (Record::read(engine, &id).unwrap_or_default().tag, id)).map(|(tag, id)| (id, tag)).collect()
}

/// Whether `place` is a file of settings, the user's own from the moment it is there: by its kind, or
/// by its name. `code`: the names of the mod's program files, [`plain`].
fn is_settings(place: &str, code: &[String]) -> bool {
    let p = place.to_lowercase();
    let name = stem(Path::new(&p));
    // What VISE lists as the user's.
    if p == "plugins\\vise-menu-settings.json" || p.starts_with("plugins\\locales\\") {
        return true;
    }
    // A mod's translations come with it, often as .ini files: kept, an update would lack its new texts.
    let texts = ["locales", "locale", "lang", "langs", "language", "languages", "i18n", "l10n", "localization", "translations"];
    if p.split('\\').rev().skip(1).any(|d| texts.contains(&d)) {
        return false;
    }
    let w = words(&name);
    let describes = ["manifest", "package", "plugin", "info", "version"].iter().any(|n| w.iter().any(|w| w == n)) || name == "mod";
    match ext(&p).as_str() {
        "ini" | "cfg" | "conf" => true,
        "toml" | "yaml" | "yml" => !describes,
        "json" | "txt" | "xml" => {
            let says = ["settings", "setting", "config", "configuration", "cfg", "prefs", "preferences", "options", "favorites", "favourites", "history", "keybinds", "bindings", "hotkeys", "user", "save", "saves"];
            !describes && !p.starts_with("profiles\\") && (w.iter().any(|w| says.contains(&w.as_str())) || code.contains(&plain(&name)))
        }
        "history" | "sav" | "save" => true,
        _ => false,
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let open = |p: &Path| std::fs::File::open(p).and_then(|f| Ok((f.metadata()?.len(), f)));
    let (Ok((la, mut fa)), Ok((lb, mut fb))) = (open(a), open(b)) else { return false };
    let (mut ba, mut bb) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    let mut left = la;
    while la == lb && left > 0 {
        let n = left.min(1 << 20) as usize;
        if fa.read_exact(&mut ba[..n]).is_err() || fb.read_exact(&mut bb[..n]).is_err() || ba[..n] != bb[..n] {
            return false;
        }
        left -= n as u64;
    }
    la == lb
}

/// Copies a file, over a write-protected one too, and leaves it writable.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let open = |p: &Path| {
        if let Ok(m) = p.metadata()
            && m.permissions().readonly()
        {
            let mut rights = m.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            rights.set_readonly(false);
            let _ = std::fs::set_permissions(p, rights);
        }
    };
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("could not make {}: {e}", d.display()))?;
    }
    open(to);
    std::fs::copy(from, to).map_err(|e| format!("could not write {} (is the game running?): {e}", to.display()))?;
    open(to);
    Ok(())
}

/// Whether the ViceHook in `new` is older than the one in `old`: it lacks functions that one offers.
fn older_hook(new: &Path, old: &Path) -> bool {
    matches!((Pe::read(new), Pe::read(old)), (Some(n), Some(o)) if o.exports.iter().any(|e| !n.offers(e)))
}

/// Removes the folders around `place` that it left empty, but not the engine's own.
fn tidy(engine: &Path, place: &str) {
    let mut d = Path::new(place).parent();
    while let Some(p) = d.filter(|p| !p.as_os_str().is_empty() && !(p.components().count() == 1 && PLACES.contains(&lower_name(p).as_str()))) {
        if std::fs::remove_dir(engine.join(p)).is_err() {
            break;
        }
        d = p.parent();
    }
}

/// Puts `files` in the engine's folder for the mod `id` and records them; `add`: to what its record
/// has, instead of in place of it. All of them, or none: when one cannot be written, what was there
/// is put back. Only then the files that just the earlier version had go. Returns how many it has
/// there and what the user should know.
fn place(engine: &Path, id: &str, tag: &str, files: &[Placed], add: bool) -> Result<(usize, Vec<String>), String> {
    let old = Record::read(engine, id).unwrap_or_default();
    let others = used_by_others(engine, id);
    let code: Vec<String> = files.iter().filter(|(f, _)| is_code(f)).map(|(f, _)| plain(&stem(f))).collect();
    let mut notes = Vec::new();

    // Looked at before anything is written.
    let home = engine.canonicalize().map_err(|e| format!("{}: {e}", engine.display()))?;
    for (src, rel) in files {
        let dst = engine.join(rel);
        let near = dst.ancestors().skip(1).find(|a| a.exists());
        let link = std::fs::symlink_metadata(&dst).is_ok_and(|m| m.file_type().is_symlink());
        if !inside(rel) || link || !near.and_then(|a| a.canonicalize().ok()).is_some_and(|a| a.starts_with(&home)) {
            return Err(format!("{rel} would land outside {}: not installed", engine.display()));
        }
        if PROXIES.contains(&rel.to_lowercase().as_str())
            && let Some(o) = others.get(&rel.to_lowercase())
            && !same_file(src, &dst)
        {
            return Err(format!("it brings its own {rel}, and so does {o}, which is installed: only one of them can be there. Remove {o} first"));
        }
    }

    let name = safe_name(id);
    let (backups, undo) = (format!("{RECORDS}\\{name}-backup"), engine.join(RECORDS).join(format!("{name}-undo")));
    let _ = std::fs::remove_dir_all(&undo);
    let mut new = if add { old.clone() } else { Record::default() };
    new.tag = tag.to_string();
    let (mut kept, mut over) = (Vec::new(), Vec::new());
    // Each file written, and the copy of the one it replaced.
    let mut done: Vec<(String, Option<PathBuf>)> = Vec::new();
    let mut fresh_backups = Vec::new();
    let mut put = || -> Result<(), String> {
        for (i, (src, rel)) in files.iter().enumerate() {
            let dst = engine.join(rel);
            let (exists, low) = (dst.is_file(), rel.to_lowercase());
            let file_name = lower_name(&dst);
            if is_settings(rel, &code) {
                if !exists {
                    // A mod that VISE runs now, or no longer: the user's settings go with it.
                    let was = rel.split_once('\\').and_then(|(d, r)| match d {
                        "plugins" => Some(engine.join("mods").join(r)),
                        "mods" => Some(engine.join("plugins").join(r)),
                        _ => None,
                    });
                    done.push((rel.clone(), None));
                    copy(was.as_deref().filter(|w| w.is_file()).unwrap_or(src), &dst)?;
                } else if !same_file(src, &dst) {
                    kept.push(file_name);
                }
                continue;
            }
            let (mine, other) = (old.lists(rel), others.get(&low));
            let known = mine || other.is_some();
            if exists && same_file(src, &dst) {
                if !known {
                    // The user put it there: it is not ours to take out.
                    continue;
                }
            } else {
                if exists && low == "mods\\vicehook.dll" && older_hook(src, &dst) {
                    notes.push("The newer ViceHook.dll that is there was kept".to_string());
                    if !known {
                        continue;
                    }
                } else if exists && !known && !low.contains('\\') && id != "vise" && !PROXIES.contains(&low.as_str()) {
                    // Beside the program lie the engine's own files.
                    notes.push(format!("The {rel} beside the program was left as it is"));
                    continue;
                } else {
                    let mut before = None;
                    if exists {
                        let to = if known {
                            undo.join(format!("{i}-{file_name}"))
                        } else {
                            // Not from here: Remove puts it back.
                            let free = (0..).map(|n| format!("{backups}\\{n}-{file_name}")).find(|b| !engine.join(b).exists()).unwrap_or_default();
                            fresh_backups.push((rel.clone(), free.clone()));
                            engine.join(free)
                        };
                        copy(&dst, &to)?;
                        before = Some(to);
                    }
                    if let Some(o) = other.filter(|_| exists && !mine) {
                        over.push(format!("{file_name} (of {o})"));
                    }
                    done.push((rel.clone(), before));
                    copy(src, &dst)?;
                }
            }
            if !new.lists(rel) {
                new.files.push(rel.clone());
            }
            if let Some(b) = old.backup(rel).filter(|_| new.backup(rel).is_none()) {
                new.backups.push((rel.clone(), b.to_string()));
            }
        }
        Ok(())
    };
    let mut result = put();
    new.backups.extend(fresh_backups.iter().cloned());
    if result.is_ok() {
        result = new.write(engine, id);
    }
    if let Err(e) = result {
        for (rel, before) in done.iter().rev() {
            let dst = engine.join(rel);
            let back = match before {
                Some(b) => same_file(b, &dst) || copy(b, &dst).is_ok(),
                None => std::fs::remove_file(&dst).is_ok() || !dst.exists(),
            };
            if !back {
                notes.push(rel.clone());
            }
            tidy(engine, rel);
        }
        fresh_backups.iter().filter(|(rel, _)| !notes.contains(rel)).for_each(|(_, b)| {
            let _ = std::fs::remove_file(engine.join(b));
        });
        let _ = std::fs::remove_dir_all(&undo);
        let _ = std::fs::remove_dir(engine.join(&backups));
        let _ = std::fs::remove_dir(engine.join(RECORDS));
        return Err(if old.tag.is_empty() { format!("{e}. Nothing was installed") } else { format!("{e}. Version {} is still there", old.tag) });
    }
    let _ = std::fs::remove_dir_all(&undo);

    // The files only the earlier version had.
    let mut stuck = false;
    for rel in old.files.iter().filter(|f| !new.lists(f)).cloned().collect::<Vec<_>>() {
        if let Err(e) = take_out(engine, &rel, old.backup(&rel), &others) {
            notes.push(format!("{rel}, of the earlier version, could not be removed ({e})"));
            new.files.push(rel.clone());
            new.backups.extend(old.backup(&rel).map(|b| (rel, b.to_string())));
            stuck = true;
        }
    }
    if stuck {
        new.write(engine, id)?;
    }
    let _ = std::fs::remove_dir(engine.join(&backups));
    let some = |v: &[String]| if v.len() > 3 { format!("{} and {} more", v[..3].join(", "), v.len() - 3) } else { v.join(", ") };
    if !over.is_empty() {
        notes.push(format!("Replaced with its own: {}", some(&over)));
    }
    if !kept.is_empty() {
        notes.push(format!("Your settings were kept ({})", some(&kept)));
    }
    Ok((files.len(), notes))
}

/// Takes a file of a record out, or puts back what it replaced (`backup`). One that another mod
/// lists too stays, and that mod gets the backup; settings stay. `Ok(true)`: it is gone.
fn take_out(engine: &Path, rel: &str, backup: Option<&str>, others: &HashMap<String, String>) -> Result<bool, String> {
    if is_settings(rel, &[]) {
        return Ok(false);
    }
    if let Some(o) = others.get(&rel.to_lowercase()) {
        if let Some(b) = backup
            && let Some(mut r) = Record::read(engine, o)
            && r.backup(rel).is_none()
        {
            r.backups.push((rel.to_string(), b.to_string()));
            r.write(engine, o)?;
        }
        return Ok(false);
    }
    let file = engine.join(rel);
    match backup.map(|b| engine.join(b)).filter(|b| b.is_file()) {
        Some(b) => {
            copy(&b, &file)?;
            let _ = std::fs::remove_file(&b);
            b.parent().map(std::fs::remove_dir);
        }
        None => match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("could not remove {} (is the game running?): {e}", file.display())),
            _ => tidy(engine, rel),
        },
    }
    Ok(true)
}

/// Downloads, checks and installs a plan into the engine's folder; or, for a program, starts it.
/// `Ok`: what was done, for the log.
pub fn install(plan: &Plan, engine: &Path) -> Result<String, String> {
    if !engine.is_dir() {
        return Err(format!("the emulator's folder is not there ({}): start the emulator once, or see Game and emulator", engine.display()));
    }
    let dir = downloads().join(safe_name(&plan.id));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    // Room for the file and what is in it (0: Windows did not say).
    let size: u64 = plan.assets().iter().map(|a| a.size).sum();
    let free = crate::engine::free(&dir);
    if free > 0 && free < size * 3 {
        return Err(format!("not enough free room to download and unpack it in {} ({} MB, {} MB needed)", dir.display(), free >> 20, (size * 3) >> 20));
    }
    let r = fetch_and_put(plan, &dir, engine);
    // A program was started from there.
    if !plan.is_program() || r.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    r
}

fn fetch_and_put(plan: &Plan, dir: &Path, engine: &Path) -> Result<String, String> {
    let files: Vec<PathBuf> = plan.assets().into_iter().map(|a| download(a, dir)).collect::<Result<_, _>>()?;
    let unchecked = plan.assets().iter().any(|a| a.sha256.is_none());
    let note = if unchecked { " (GitHub gives no SHA-256 for it, so it could not be checked)" } else { ", SHA-256 checked" };
    if let Kind::Program(_) = plan.kind {
        let exe = &files[0];
        Command::new(exe).current_dir(dir).spawn().map_err(|e| format!("could not start {}: {e}", exe.display()))?;
        return Ok(format!("downloaded{note}; started {} (it installs itself)", exe.display()));
    }
    let unpacked = dir.join("unpacked");
    if let Kind::Archive(_) = plan.kind {
        unzip(&files[0], &unpacked)?;
    } else {
        std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
        for f in &files {
            std::fs::rename(f, unpacked.join(f.file_name().unwrap_or_default())).map_err(|e| e.to_string())?;
        }
    }
    Ok(format!("downloaded{note}; {}", put_in(plan, &unpacked, engine)?))
}

/// Installs a plan's unpacked files. `Ok`: what was done.
fn put_in(plan: &Plan, unpacked: &Path, engine: &Path) -> Result<String, String> {
    let l = layout(unpacked, engine, &plan.id, plan.vise)?;
    if !l.vise.is_empty() {
        place(engine, "vise", &l.vise_tag, &l.vise, true)?;
    }
    let (n, mut notes) = place(engine, &plan.id, &plan.tag, &l.files, false)?;
    notes.splice(0..0, l.notes);
    let on_vise = l.files.iter().any(|(_, p)| p.starts_with("plugins\\") || p.starts_with("scripts\\"));
    if engine.join("vise_core.dll").is_file() {
        // Also after VISE itself, for scripts installed before it.
        notes.extend(tune_vise_ini(engine));
    } else if on_vise {
        notes.insert(0, "It runs on VISE, which is not there yet: install VISE too (Scripts section)".into());
    }
    let twice = |(f, p): &&Placed| is_code(f) && [("plugins", "mods"), ("mods", "plugins")].iter().any(|(a, b)| right_in(p, a).is_some_and(|n| engine.join(b).join(n).is_file()));
    if let Some((_, p)) = l.files.iter().find(twice) {
        notes.push(format!("The same file is in both mods and plugins ({}): take the one put in by hand out, or it runs twice", p.rsplit('\\').next().unwrap_or(p)));
    }
    let mut places: Vec<&str> = l.files.iter().map(|(_, p)| p.split_once('\\').map_or("beside the program", |(d, _)| d)).collect();
    places.sort_unstable();
    places.dedup();
    notes.insert(0, format!("{n} file(s) installed in {} ({})", engine.display(), places.join(", ")));
    Ok(notes.join(". "))
}

/// Takes out what Install put in, and puts back the files it replaced. Settings, files another mod
/// uses, and what was there before stay.
pub fn remove(id: &str, engine: &Path) -> Result<String, String> {
    let mut r = Record::read(engine, id).ok_or("it was not installed from here")?;
    let others = used_by_others(engine, id);
    if r.files.is_empty() {
        std::fs::remove_file(Record::file(engine, id)).map_err(|e| format!("could not remove its record: {e}"))?;
        let _ = std::fs::remove_dir(engine.join(RECORDS));
        return Ok(format!("nothing removed: all its files were in {} before it was installed from here", engine.display()));
    }
    let (mut gone, mut back, mut shared, mut failed) = (0, 0, 0, None);
    for rel in std::mem::take(&mut r.files) {
        match take_out(engine, &rel, r.backup(&rel), &others) {
            Ok(true) if r.backup(&rel).is_some() => back += 1,
            Ok(true) => gone += 1,
            Ok(false) => shared += usize::from(others.contains_key(&rel.to_lowercase())),
            Err(e) => {
                failed = Some(e);
                r.files.push(rel);
            }
        }
    }
    if let Some(e) = failed {
        // What is left stays recorded, for the next try.
        let left = r.files.clone();
        r.backups.retain(|(to, _)| left.iter().any(|f| same_place(f, to)));
        r.write(engine, id)?;
        return Err(e);
    }
    std::fs::remove_file(Record::file(engine, id)).map_err(|e| format!("could not remove its record: {e}"))?;
    let _ = std::fs::remove_dir(engine.join(RECORDS));
    let mut said = format!("{gone} file(s) removed; its settings stay");
    if back > 0 {
        said += &format!("; {back} file(s) that were there before it was installed from here are back");
    }
    if shared > 0 {
        said += &format!("; {shared} file(s) stay for another mod that uses them");
    }
    if id == "vise" && !engine.join("vise_core.dll").is_file() && others.keys().any(|p| p.starts_with("plugins\\") || p.starts_with("scripts\\")) {
        said += ". The plugins and scripts of other mods do nothing until VISE is installed again";
    }
    Ok(said)
}

/// Gives VISE's scripts the room they need in its `vise.ini`: a slot for each (`max_scripts`: 32
/// unless set, 64 at most) and the length of the biggest (`max_source_bytes`: 256 KiB unless set,
/// 1 MiB at most). Nothing is changed that is enough already, limits are only ever raised, and the
/// first change keeps a copy as `vise.ini.before-scorpion`. Returns what the user should know.
fn tune_vise_ini(engine: &Path) -> Vec<String> {
    let ini = engine.join("vise.ini");
    let Ok(before) = std::fs::read_to_string(&ini) else { return Vec::new() };
    let nl = if before.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = before.lines().map(str::to_string).collect();
    // The line that sets `key` in `section`, and its value without a remark after it.
    let find = |lines: &[String], section: &str, key: &str| {
        let (mut now, mut hit) = ("vise".to_string(), None);
        for (i, l) in lines.iter().enumerate() {
            let t = l.trim_start_matches('\u{feff}').trim();
            if let Some(s) = t.strip_prefix('[') {
                now = s.split(']').next().unwrap_or("").trim().to_lowercase();
            } else if now == section
                && !t.starts_with([';', '#'])
                && let Some((k, v)) = t.split_once('=')
                && k.trim().eq_ignore_ascii_case(key)
            {
                hit = Some((i, v.split([';', '#']).next().unwrap_or("").trim().to_string()));
            }
        }
        hit
    };
    let folder = find(&lines, "vise", "scripts_dir").map(|(_, v)| v.trim_matches('"').replace('/', "\\")).filter(|d| inside(d)).unwrap_or_else(|| "scripts".into());
    let scripts = engine.join(folder);
    let luau = |p: &Path| p.is_file() && ext(&lower_name(p)) == "luau";
    let count = entries(&scripts).iter().filter(|p| luau(p)).count() as u64;
    if count == 0 {
        return Vec::new();
    }
    let on = |p: &Path| !p.components().any(|c| c.as_os_str() == ".disabled");
    let biggest = walk(&scripts).iter().filter(|p| luau(p) && on(p)).filter_map(|p| p.metadata().ok()).map(|m| m.len()).max().unwrap_or(0);
    let mut said = Vec::new();
    let mut raise = |lines: &mut Vec<String>, key: &str, usual: u64, need: u64, to: u64| {
        // `[luau]` goes before `[vise]`.
        let set = find(lines, "luau", key).or_else(|| find(lines, "vise", key));
        let now = match &set {
            Some((_, v)) => v.parse().unwrap_or(u64::MAX),
            None => usual,
        };
        if now >= need.min(to) {
            return;
        }
        match set {
            Some((i, _)) => {
                let (k, v) = lines[i].split_once('=').unwrap_or((key, ""));
                let remark = v.find([';', '#']).map(|c| format!(" {}", &v[c..])).unwrap_or_default();
                lines[i] = format!("{k}= {to}{remark}");
            }
            None => match lines.iter().position(|l| l.trim_start_matches('\u{feff}').trim().to_lowercase().starts_with("[vise]")) {
                Some(i) => lines.insert(i + 1, format!("{key} = {to}")),
                None => {
                    lines.push("[vise]".into());
                    lines.push(format!("{key} = {to}"));
                }
            },
        }
        said.push(format!("vise.ini: {key} {now} -> {to}"));
    };
    raise(&mut lines, "max_scripts", 32, count, count.clamp(32, 64));
    raise(&mut lines, "max_source_bytes", 256 << 10, biggest, biggest.next_multiple_of(64 << 10).min(1 << 20));
    if !said.is_empty() {
        let keep = engine.join("vise.ini.before-scorpion");
        if !keep.is_file() {
            let _ = std::fs::copy(&ini, &keep);
        }
        if let Err(e) = std::fs::write(&ini, lines.join(nl) + nl) {
            return vec![format!("Could not change vise.ini: {e}")];
        }
    }
    if count > 64 {
        said.push(format!("{count} scripts, but VISE loads 64 at most: move the ones you don't use out of {}", scripts.display()));
    }
    if find(&lines, "vise", "enable_overlay").is_some_and(|(_, v)| ["false", "0", "off", "no"].contains(&v.to_lowercase().as_str())) {
        said.push("Scripts cannot draw: enable_overlay is off in vise.ini".into());
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn a(name: &str) -> Asset {
        Asset { name: name.into(), url: format!("https://github.com/x/y/releases/download/v1/{name}"), size: 1000, sha256: None }
    }

    /// What is picked of `files` for the mod `id`: the names, with " + " between.
    fn pick(id: &str, files: &[&str]) -> String {
        match choose(files.iter().map(|f| a(f)).collect(), &[id]) {
            None => String::new(),
            Some(Kind::Archive(a)) => a.name,
            Some(Kind::Program(a)) => format!("start {}", a.name),
            Some(Kind::Files(v)) => v.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(" + "),
        }
    }

    #[test]
    fn picks_the_file_for_this_engine_from_real_releases() {
        // (the mod, its release's files, what is taken)
        let cases: [(&str, &[&str], &str); 30] = [
            ("kerosene", &["Kerosene-0.15.0-alpha-larp.zip", "Kerosene-0.15.0-alpha-SHA256SUMS.txt", "Kerosene-0.15.0-alpha-victory-darner.zip"], "Kerosene-0.15.0-alpha-larp.zip"),
            ("riptide", &["Riptide-1.26.1-vodka.zip", "Riptide-1.26.1-larp.zip", "Riptide-1.26.1-darner.zip"], "Riptide-1.26.1-vodka.zip"),
            (
                "larpfpv",
                &["LarpFPV-v0.17.0-Windows-Larp-Vodka-x64.zip", "LarpFPV-v0.17.0-Linux-PengVIn-x86_64.zip", "LarpFPV-source-v0.17.0.zip"],
                "LarpFPV-v0.17.0-Windows-Larp-Vodka-x64.zip",
            ),
            (
                "leonida-voices",
                &["LeonidaVoices-v1.10.0-NVIDIA.zip", "LeonidaVoices-v1.10.0-other-cards-AMD.zip", "LeonidaVoices-Setup.exe"],
                "LeonidaVoices-v1.10.0-NVIDIA.zip",
            ),
            (
                "vise",
                &[
                    "VISE-Runner-Bundle-1.1.0-windows-x64.zip",
                    "VISE-Kelvaroq-1.1.0-windows-x64.zip",
                    "VISE-Linux-Runner-Bundle-1.1.0-linux-x64.tar.gz",
                    "VISE-Manager-1.1.0-windows-x64.zip",
                    "VISE-Developer-SDK-1.1.0-windows-x64.zip",
                ],
                "VISE-Runner-Bundle-1.1.0-windows-x64.zip",
            ),
            (
                "realistic-trunks",
                &["RealisticTrunks-1.0.2-overshee.zip", "RealisticTrunks.asi", "RealisticTrunks-1.0.2-vicehook.zip"],
                "RealisticTrunks-1.0.2-overshee.zip",
            ),
            (
                "ifruit-companion",
                &[
                    "iFruitCompanion.apk",
                    "ifruit-relay-linux-x86_64",
                    "ifruit-companion-vodka-standalone.zip",
                    "ifruit-companion-vodka-vise.zip",
                    "ifruit-companion-pengvin-linux-x86_64.tar.gz",
                    "ifruit-relay-windows-x86_64.exe",
                    "ifruit-relay.py",
                    "ifruit-companion-relay.zip",
                ],
                "ifruit-companion-vodka-vise.zip",
            ),
            ("qq-music-radio-qq", &["QQMusic-Vodka-3.7-Plugins.zip", "QQMusic-Vodka-3.7-Full.zip"], "QQMusic-Vodka-3.7-Full.zip"),
            ("vicex", &["ViceX-PengVIn-2.1.1.zip", "ViceX-2.1.1.zip"], "ViceX-2.1.1.zip"),
            (
                "gtm",
                &["GTM-Remote-Loader_v1.2.0.exe", "GTM_1002.elf", "GTM_PC_Installer.bat", "GTM_v1.0.0_PC-XBOX.zip", "GTM_v1.0.0_PS5-01.003.001.zip", "GTM_v1.0.0_PS5.zip"],
                "GTM_v1.0.0_PC-XBOX.zip",
            ),
            (
                "4-players-co-op",
                &["4PlayersCoop-v2.1.0-Corresponding-Source.zip", "4PlayersCoop-v2.1.0-Windows-x64.inventory.txt", "4PlayersCoop-v2.1.0-Windows-x64.zip", "PROVENANCE.json"],
                "4PlayersCoop-v2.1.0-Windows-x64.zip",
            ),
            ("maresia", &["maresia-3.0.0-pengvin-linux.zip", "maresia-3.0.0-windows-vicehook.zip"], "maresia-3.0.0-windows-vicehook.zip"),
            (
                "indonesia-localization",
                &["ANWindonesia_v1.2.1-AllInOne.zip", "ANWindonesia_v1.2.1-VODKA.zip", "ANWindonesia_v1.2.1-winmm.zip", "ANWindonesia_v1.2.1-ASI-LMB.zip"],
                "ANWindonesia_v1.2.1-VODKA.zip",
            ),
            ("vice-living", &["ViceLiving-ReVIve-loader.zip", "CharacterCreator.zip", "ViceLiving.zip"], "ViceLiving.zip"),
            ("octane", &["Octane-2.2.0-VISE.zip", "Octane-2.2.0.zip"], "Octane-2.2.0-VISE.zip"),
            ("redline-automotive-overhaul", &["Redline-Manager-1.0.0.exe", "Redline-1.0.7-FULL.zip", "Redline-1.0.7-update-only.zip"], "Redline-1.0.7-FULL.zip"),
            (
                "mimi-s-police-overhaul",
                &["Mimi-Police-Settings-1.7.2-Complete.zip", "Mimi-Police-Settings-1.7.2-Source.zip", "Mimi-Police-Settings-1.7.2-Update.zip"],
                "Mimi-Police-Settings-1.7.2-Complete.zip",
            ),
            (
                "menyoo-dx12",
                &["Menyoo-Online-v4.3.2-Windows-x64.zip", "Menyoo-DX12-v4.3.2-Windows-x64.zip", "menyoo-server-linux-x86_64"],
                "Menyoo-DX12-v4.3.2-Windows-x64.zip",
            ),
            ("patchbay", &["Patchbay-0.71.1.zip", "Patchbay-Kite-model-0.71.1.zip"], "Patchbay-0.71.1.zip"),
            ("vicepeds", &["VicePeds-Importer-1.0.6.zip", "VicePeds-Mod-1.0.6.zip"], "VicePeds-Mod-1.0.6.zip"),
            ("no-honor", &["NoHonor-1.1.1-EasySetup.zip", "NoHonor-1.1.1.zip"], "NoHonor-1.1.1.zip"),
            ("individual-accessories", &["Individual-Accessories-v1.2.0-PT-BR.zip", "Individual-Accessories-v1.2.0-EN.zip"], "Individual-Accessories-v1.2.0-EN.zip"),
            ("ifruit-store", &["control_lab.zip", "home_panel.zip", "iFruit-Devkit.zip", "ifruit_store.dll"], "ifruit_store.dll"),
            ("audacity-6-modloader", &["hello_mod-package.zip", "a6modloader.dll"], "a6modloader.dll"),
            ("youtube-music-radio", &["vi_radio.zip", "vi_radio.asi", "vi_radio.dll", "vi_radio.pdb"], "vi_radio.zip"),
            ("insidefm", &["SHA256SUMS.txt", "insidefm.asi", "insidefm.dll", "insidefm.pdb", "insidefm.ini"], "insidefm.asi + insidefm.ini"),
            // A launcher installs itself; nothing for a Windows PC is nothing.
            ("brokestar-mp", &["Brokestar-Launcher-1.7.7.zip", "Brokestar-Launcher-1.7.7-Setup.exe"], "start Brokestar-Launcher-1.7.7-Setup.exe"),
            ("yandex-radio", &["yandex-radio-0.4.0-linux-x86_64.zip"], ""),
            // Only another engine's: better than nothing. With one for any engine, not.
            ("some-menu", &["SomeMenu-victory.zip"], "SomeMenu-victory.zip"),
            ("some-menu", &["SomeMenu-victory.zip", "SomeMenu-darner.asi", "SomeMenu.asi"], "SomeMenu.asi"),
        ];
        for (id, files, want) in cases {
            assert_eq!(pick(id, files), want, "{id}");
        }
        // Whatever the order they are listed in.
        for (id, files, want) in cases.iter().filter(|c| !c.2.contains('+')) {
            assert_eq!(pick(id, &files.iter().rev().copied().collect::<Vec<_>>()), *want, "{id}, reversed");
        }
        // One over the limit gives way to a smaller whole one, not to an update.
        let big = |n: &str| Asset { size: MAX_BYTES + 1, ..a(n) };
        assert_eq!(choose(vec![big("Real-Overhaul-v3.zip"), a("Real-Overhaul-Lite-v3.zip")], &["real-overhaul"]), Some(Kind::Archive(a("Real-Overhaul-Lite-v3.zip"))));
        assert_eq!(choose(vec![big("Real-Overhaul-v3.zip"), a("Real-Overhaul-update-only.zip")], &["real-overhaul"]), Some(Kind::Archive(big("Real-Overhaul-v3.zip"))));
    }

    #[test]
    fn reads_a_release_with_its_digests() {
        let text = r#"{"tag_name":"v1.1.0","html_url":"https://github.com/o/r/releases/tag/v1.1.0","assets":[
            {"name":"ViceNativeELS.asi","size":157000,"digest":"sha256:ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
             "browser_download_url":"https://github.com/o/r/releases/download/v1.1.0/ViceNativeELS.asi"},
            {"name":"evil.asi","size":1,"browser_download_url":"https://example.com/evil.asi"}]}"#;
        let p = parse_plan("els", text).unwrap();
        assert_eq!(p.tag, "v1.1.0");
        assert!(p.notes.is_empty());
        let Kind::Files(f) = &p.kind else { panic!("files") };
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].sha256.as_deref(), Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"));
        assert_eq!(repo_of("https://github.com/letilav0/VISE"), Some("letilav0/VISE".into()));
        assert_eq!(repo_of("https://codeberg.org/a/b"), None);
        // Made for another engine only: said so. Too big: refused.
        let one = |name: &str, size: u64| {
            format!(r#"{{"tag_name":"v1","assets":[{{"name":"{name}","size":{size},"browser_download_url":"https://github.com/o/r/releases/download/v1/x"}}]}}"#)
        };
        let p = parse_plan("menu", &one("Menu-darner.zip", 5)).unwrap();
        assert!(!p.notes[0].0 && p.notes[0].1.contains("another engine"));
        assert!(parse_plan("menu", &one("Menu.zip", 5 << 30)).unwrap_err().contains("too big"));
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
    fn vise_named_as_a_word_only() {
        assert!(says_vise("A VISE plugin that keeps the vault open"));
        assert!(!says_vise("revised and advised"));
    }

    // ---- made-up releases and engine folders

    /// A folder of the test's own, gone when it ends: `new` to unpack in, `play` as the engine's.
    struct Lab(PathBuf);

    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Lab {
        fn new() -> Lab {
            static N: AtomicU32 = AtomicU32::new(0);
            let t = std::env::temp_dir().join(format!("scorpion-install-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&t);
            let lab = Lab(t);
            std::fs::create_dir_all(lab.play()).unwrap();
            lab.has("vodka.exe", b"the engine");
            lab
        }

        fn play(&self) -> PathBuf {
            self.0.join("play")
        }

        fn new_dir(&self) -> PathBuf {
            self.0.join("new")
        }

        /// A file in the engine's folder.
        fn has(&self, place: &str, bytes: &[u8]) -> &Lab {
            write(&self.play().join(place), bytes);
            self
        }

        /// The release unpacked: only `files`.
        fn release(&self, files: &[(&str, Vec<u8>)]) -> &Lab {
            let _ = std::fs::remove_dir_all(self.new_dir());
            files.iter().for_each(|(n, b)| write(&self.new_dir().join(n), b));
            self
        }

        fn install(&self, id: &str, tag: &str) -> Result<String, String> {
            let kind = Kind::Archive(a("x.zip"));
            let plan = Plan { id: id.into(), tag: tag.into(), page: String::new(), kind, vise: false, body: String::new(), before: vec![], notes: vec![] };
            put_in(&plan, &self.new_dir(), &self.play())
        }

        /// What the engine's folder holds beside `vodka.exe` and the records.
        fn all(&self) -> Vec<String> {
            let play = self.play();
            walk(&play).iter().map(|f| under("", f.strip_prefix(&play).unwrap()).replace('\\', "/")).filter(|f| f != "vodka.exe" && !f.starts_with(RECORDS)).collect()
        }

        fn text(&self, place: &str) -> String {
            String::from_utf8_lossy(&std::fs::read(self.play().join(place)).unwrap_or_default()).into_owned()
        }

        fn record(&self, id: &str) -> Record {
            Record::read(&self.play(), id).unwrap_or_default()
        }

        /// Where a release with `files` puts them.
        fn places(&self, files: &[(&str, Vec<u8>)], vise: bool) -> Result<Vec<String>, String> {
            self.release(files);
            let l = layout(&self.new_dir(), &self.play(), "mod", vise)?;
            let mut v: Vec<String> = l.files.iter().chain(&l.vise).map(|(_, p)| p.replace('\\', "/")).collect();
            v.sort();
            Ok(v)
        }
    }

    fn write(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    /// Files that hold their own names.
    fn plainly<'a>(names: &[&'a str]) -> Vec<(&'a str, Vec<u8>)> {
        names.iter().map(|n| (*n, n.as_bytes().to_vec())).collect()
    }

    /// The headers of a 64-bit DLL that offers and asks for these, and nothing else.
    fn dll(exports: &[&str], imports: &[&str]) -> Vec<u8> {
        const RVA: usize = 0x1000;
        let mut body = Vec::new();
        let mut names = |list: &[&str]| -> Vec<u32> {
            let mut at = Vec::new();
            for n in list {
                at.push((RVA + body.len()) as u32);
                body.extend(n.bytes().chain([0]));
            }
            at
        };
        let (offers, asks) = (names(exports), names(imports));
        let table = RVA + body.len();
        offers.iter().for_each(|n| body.extend(n.to_le_bytes()));
        let export_dir = RVA + body.len();
        body.extend([0; 24]);
        for v in [offers.len(), 0, table, 0] {
            body.extend((v as u32).to_le_bytes());
        }
        let import_dir = RVA + body.len();
        for n in asks {
            body.extend([0; 12]);
            body.extend(n.to_le_bytes());
            body.extend([0; 4]);
        }
        body.extend([0; 20]);
        let mut b = vec![0u8; 0x200];
        let mut set = |at: usize, bytes: &[u8]| b[at..at + bytes.len()].copy_from_slice(bytes);
        let long = |v: usize| (v as u32).to_le_bytes();
        set(0, b"MZ");
        set(0x3C, &long(0x40));
        set(0x40, b"PE\0\0");
        set(0x44, &[0x64, 0x86, 1, 0]);
        set(0x54, &240u16.to_le_bytes());
        set(0x58, &0x20Bu16.to_le_bytes());
        set(0x58 + 108, &long(16));
        set(0x58 + 112, &long(export_dir));
        set(0x58 + 120, &long(import_dir));
        for (at, v) in [(8, body.len()), (12, RVA), (16, body.len()), (20, 0x200)] {
            set(0x58 + 240 + at, &long(v));
        }
        b.extend(body);
        b
    }

    fn plugin() -> Vec<u8> {
        dll(&["vise_plugin_init"], &["KERNEL32.dll"])
    }

    fn native() -> Vec<u8> {
        dll(&["DllMain"], &["KERNEL32.dll"])
    }

    fn proxy() -> Vec<u8> {
        dll(&["XInputGetState", "vise_xinput_proxy_marker"], &[])
    }

    fn bundle(v: &str) -> Vec<u8> {
        format!(r#"{{"schema":"vise.bundle_manifest.v1","version":"{v}","abi":"1.1"}}"#).into_bytes()
    }

    /// VISE `v` as its own release has it, in `dir` ("" or "folder/").
    fn vise(dir: &'static str, v: &str) -> Vec<(&'static str, Vec<u8>)> {
        let at = |n: &str| -> &'static str { Box::leak(format!("{dir}{n}").into_boxed_str()) };
        vec![
            (at("xinput1_4.dll"), proxy()),
            (at("vise_core.dll"), format!("core {v}").into_bytes()),
            (at("vise-bundle.json"), bundle(v)),
            (at("vise.ini"), b"[vise]\r\ntick_hz = 60\r\n".to_vec()),
            (at("plugins/vise-luau.asi"), dll(&["vise_plugin_init"], &[&format!("luau{v}.dll")])),
            (at("plugins/vise-menu.asi"), dll(&["vise_plugin_init"], &[&format!("menu{v}.dll")])),
            (at("profiles/1.0.2.1.json"), format!("profile {v}").into_bytes()),
            (at("sdk/vise.d.luau"), b"types".to_vec()),
            (at("scripts/examples/sample.luau"), b"sample".to_vec()),
        ]
    }

    #[test]
    fn reads_what_a_program_file_offers_and_asks_for() {
        let whole = dll(&["vise_plugin_init", "other"], &["KERNEL32.dll", "ViceHook.dll"]);
        let read = |b: &[u8]| Pe::parse(&|at, n| Some(b.get(at..)?.iter().take(n).copied().collect()));
        let pe = read(&whole).unwrap();
        assert_eq!(pe.exports, ["vise_plugin_init", "other"]);
        assert_eq!(pe.imports, ["kernel32.dll", "vicehook.dll"]);
        assert!(pe.is_plugin() && pe.uses("vicehook.dll") && !pe.uses("vise_core.dll"));
        // Cut short anywhere, or with any byte of its headers wrong: no reading past the end.
        for n in 0..whole.len() {
            let _ = read(&whole[..n]);
            let mut bad = whole.clone();
            bad[n] = 0xFF;
            let _ = read(&bad);
        }
        assert!(read(b"MZ, a text").is_none());
        // From a file too.
        let lab = Lab::new();
        lab.has("x.asi", &whole);
        assert_eq!(Pe::read(&lab.play().join("x.asi")).unwrap().exports.len(), 2);
    }

    #[test]
    fn files_go_where_the_engine_loads_them() {
        let lab = Lab::new();
        let places = |names: &[&str], vise: bool| lab.places(&plainly(names), vise);
        // Loose mods, in a folder of their own in the zip: `mods`, what is theirs beside them.
        assert_eq!(
            places(&["Menu-1.0/Menu.asi", "Menu-1.0/Menu/font.ttf", "Menu-1.0/README.md", "Menu-1.0/install.bat"], false).unwrap(),
            ["mods/Menu.asi", "mods/Menu/font.ttf"]
        );
        // ViceHook and its Lua scripts.
        assert_eq!(
            places(&["V/ViceHook.dll", "V/ViceMenu.asi", "V/scripts/garage/main.lua"], false).unwrap(),
            ["mods/ViceHook.dll", "mods/ViceMenu.asi", "mods/scripts/garage/main.lua"]
        );
        // larp's and VODKA's layout: a mods folder, as deep as it lies.
        assert_eq!(places(&["Larp/bin/mods/Guard.asi", "Larp/bin/mods/Guard/a.png", "README.txt"], false).unwrap(), ["mods/Guard.asi", "mods/Guard/a.png"]);
        // VICEHUSTLING's: VISE's folders inside bin; read-mes, installers, source and tools stay out.
        assert_eq!(
            places(
                &[
                    "VH-1.3.1/START HERE.txt",
                    "VH-1.3.1/Install.bat",
                    "VH-1.3.1/bin/plugins/drug-inv.asi",
                    "VH-1.3.1/bin/scripts/drug_cook.luau",
                    "VH-1.3.1/bin/scripts/lib/drug_turf.luau",
                    "VH-1.3.1/bin/scripts/drug_sounds/call.wav",
                    "VH-1.3.1/source/plugin/drug_inv.c",
                    "VH-1.3.1/source/scripts/x.luau",
                    "VH-1.3.1/tools/install.ps1",
                    "VH-1.3.1/tools/ViseLoader.dll",
                ],
                false
            )
            .unwrap(),
            ["plugins/drug-inv.asi", "scripts/drug_cook.luau", "scripts/drug_sounds/call.wav", "scripts/lib/drug_turf.luau"]
        );
        // A paper is told by its kind as well as its name.
        assert_eq!(places(&["mods/a.asi", "mods/LICENSE", "mods/Notices.txt", "scripts/notice_board.luau"], false).unwrap(), ["mods/a.asi", "scripts/notice_board.luau"]);
        // A script alone; a DLL Windows loads from beside the program, one it does not ask for there.
        assert_eq!(places(&["lightbar.luau"], false).unwrap(), ["scripts/lightbar.luau"]);
        assert_eq!(places(&["dxgi.dll", "Menu.asi", "dxgi.ini"], false).unwrap(), ["dxgi.dll", "dxgi.ini", "mods/Menu.asi"]);
        assert_eq!(places(&["dinput8.dll"], false).unwrap(), ["mods/dinput8.dll"]);
        // One folder for each engine: VODKA's, else larp's; another's only when there is no other.
        assert_eq!(places(&["m/For VODKA/a.asi", "m/Larp/a.asi", "m/Victory/a.asi"], false).unwrap(), ["mods/a.asi"]);
        let l = layout(&lab.new_dir(), &lab.play(), "mod", false).unwrap();
        assert!(l.files[0].0.ends_with("For VODKA/a.asi") && l.notes.is_empty());
        lab.release(&plainly(&["m/darner/mods/b.asi", "m/larp/mods/a.asi"]));
        assert!(layout(&lab.new_dir(), &lab.play(), "mod", false).unwrap().files[0].0.ends_with("a.asi"));
        lab.release(&plainly(&["m/darner/b.asi", "m/notes.txt"]));
        let l = layout(&lab.new_dir(), &lab.play(), "mod", false).unwrap();
        assert!(l.files[0].1 == "mods\\b.asi" && l.notes[0].contains("another engine"));
        // Nothing that is a mod; the engine's own folders and program.
        assert!(places(&["lt_ui.bin", "readme.txt"], false).is_err());
        assert!(places(&["Manager.exe"], false).is_err());
        assert_eq!(places(&["mods/a.asi", "vodka.exe", "shader-replace/x.dxil", "D3D12/D3D12Core.dll"], false).unwrap(), ["mods/a.asi"]);
    }

    #[test]
    fn a_plugin_is_told_by_what_the_file_offers() {
        let lab = Lab::new();
        // Not by its text: VISE is named, the mod loads by itself, and the other way round.
        assert_eq!(lab.places(&[("a.asi", native()), ("a.ini", vec![1])], true).unwrap(), ["mods/a.asi", "mods/a.ini"]);
        assert_eq!(lab.places(&[("b.asi", plugin()), ("b.ini", vec![1]), ("data/x.png", vec![1])], false).unwrap(), ["plugins/b.asi", "plugins/b.ini", "plugins/data/x.png"]);
        assert_eq!(lab.places(&[("mods/b.asi", plugin()), ("mods/b.ini", vec![1]), ("mods/a.dll", native())], false).unwrap(), ["mods/a.dll", "plugins/b.asi", "plugins/b.ini"]);
        // A folder named "plugins" for mods that load by themselves.
        assert_eq!(lab.places(&[("plugins/a.asi", native()), ("plugins/a.ini", vec![1])], false).unwrap(), ["mods/a.asi", "mods/a.ini"]);
        // Not VISE's own only because its name begins like theirs; a part of VISE's own is not put over the one there.
        lab.has("vise_core.dll", b"core").has("plugins/vise-luau.asi", b"theirs");
        assert_eq!(lab.places(&[("vise-more-tiles.asi", plugin())], false).unwrap(), ["plugins/vise-more-tiles.asi"]);
        assert_eq!(lab.places(&[("plugins/c.asi", plugin()), ("plugins/vise-luau.asi", plugin()), ("plugins/vise-vfs.asi", plugin())], false).unwrap(), ["plugins/c.asi", "plugins/vise-vfs.asi"]);
        assert!(lab.places(&[("plugins/vise-luau.asi", plugin())], false).is_err());
        // The text decides only for a file that cannot be read.
        assert_eq!(lab.places(&plainly(&["c.asi", "c.ini"]), true).unwrap(), ["plugins/c.asi", "plugins/c.ini"]);
        assert_eq!(lab.places(&plainly(&["c.asi"]), false).unwrap(), ["mods/c.asi"]);
    }

    #[test]
    fn a_dll_a_mod_needs_is_found_when_its_turn_comes() {
        let lab = Lab::new();
        // `aid.dll` is loaded before `mod.asi`; `zip.dll` would come after it.
        let files = [("mod.asi", dll(&[], &["aid.dll", "zip.dll", "KERNEL32.dll"])), ("aid.dll", native()), ("zip.dll", native())];
        assert_eq!(lab.places(&files, false).unwrap(), ["mods/aid.dll", "mods/mod.asi", "zip.dll"]);
        // The engine's own DLL of that name stays.
        lab.has("zip.dll", b"the engine's");
        let said = lab.install("mod", "v1").unwrap();
        assert!(said.contains("zip.dll beside the program was left"), "{said}");
        assert_eq!(lab.text("zip.dll"), "the engine's");
        remove("mod", &lab.play()).unwrap();
        assert_eq!(lab.all(), ["zip.dll"]);
    }

    #[test]
    fn a_package_keeps_the_folders_beside_its_plugin() {
        let lab = Lab::new();
        assert_eq!(
            lab.places(&[("p/plugins/Shop.asi", plugin()), ("p/Shop/shop.luau", vec![1]), ("p/Shop/lib/a.luau", vec![1]), ("p/docs/a.txt", vec![1]), ("p/Screenshots/1.png", vec![1])], false).unwrap(),
            ["Shop/lib/a.luau", "Shop/shop.luau", "plugins/Shop.asi"]
        );
        // Leonida Exchange: its own installer puts its scripts in a folder of its own.
        lab.release(&[
            ("LX/runtime/plugins/LeonidaExchange.asi", plugin()),
            ("LX/runtime/vise-luau.asi", plugin()),
            ("LX/runtime/xinput1_4.dll", proxy()),
            ("LX/runtime/vise_core.dll", vec![1]),
            ("LX/runtime/vise-bundle.json", bundle("0.8.0")),
            ("LX/scripts/leonida_exchange.luau", vec![1]),
            ("LX/scripts/leonida_exchange/icon.png", vec![1]),
            ("LX/scripts/lib/lx_market.luau", vec![1]),
            ("LX/i18n/badges.csv", vec![1]),
        ]);
        lab.install("leonida-exchange", "v1.2.2").unwrap();
        assert_eq!(
            lab.all(),
            [
                "LeonidaExchange/leonida_exchange.luau",
                "LeonidaExchange/lib/lx_market.luau",
                "plugins/LeonidaExchange.asi",
                "plugins/vise-luau.asi",
                "scripts/leonida_exchange/icon.png",
                "vise-bundle.json",
                "vise_core.dll",
                "xinput1_4.dll"
            ]
        );
    }

    #[test]
    fn a_mod_for_vicehook_says_when_it_is_missing() {
        let lab = Lab::new();
        let hooked = || vec![("x.asi", dll(&["ViceHookOnLoad"], &["ViceHook.dll"])), ("x.ini", vec![1])];
        lab.release(&hooked());
        let said = lab.install("x", "v1").unwrap();
        assert!(said.contains("ViceHook, which is missing"), "{said}");
        assert_eq!(lab.all(), ["mods/x.asi", "mods/x.ini"]);
        // There, or in the release: nothing to say.
        lab.has("mods/ViceHook.dll", &native());
        assert!(!lab.install("x", "v1").unwrap().contains("ViceHook"));
        // VISE's stand-in for it, and no ViceHook: VISE starts it.
        std::fs::remove_file(lab.play().join("mods/ViceHook.dll")).unwrap();
        lab.has("ViceHook.dll", &dll(&["vise_compat_vicehook_init"], &[])).has("vise_core.dll", b"core").has("mods/x.ini", b"the user's");
        let said = lab.install("x", "v2").unwrap();
        assert!(!said.contains("missing"), "{said}");
        assert_eq!(lab.all(), ["ViceHook.dll", "mods/x.ini", "plugins/x.asi", "plugins/x.ini", "vise_core.dll"]);
        assert_eq!(lab.text("plugins/x.ini"), "the user's");
        // One more put in by hand where the engine loads it itself: said.
        lab.has("mods/x.asi", b"by hand");
        assert!(lab.install("x", "v2").unwrap().contains("runs twice"));
        // An older ViceHook a mod brings does not replace the one there.
        let lab = Lab::new();
        let newer = dll(&["VH_One", "VH_Two"], &[]);
        lab.has("mods/ViceHook.dll", &newer);
        lab.release(&[("ViceHook.dll", dll(&["VH_One"], &[])), ("y.asi", dll(&[], &["ViceHook.dll"]))]);
        assert!(lab.install("y", "v1").unwrap().contains("newer ViceHook.dll"));
        assert_eq!(std::fs::read(lab.play().join("mods/ViceHook.dll")).unwrap(), newer);
        remove("y", &lab.play()).unwrap();
        assert_eq!(lab.all(), ["mods/ViceHook.dll"]);
    }

    #[test]
    fn records_lie_with_the_engine_and_move_with_it() {
        let lab = Lab::new();
        assert!(installed(Some(&lab.play())).is_empty() && installed(None).is_empty());
        lab.release(&[("a.asi", native()), ("a/one.png", vec![1])]).install("a-mod", "v1.0").unwrap();
        assert_eq!(lab.text("scorpion-mods/a-mod.txt"), "tag=v1.0\r\nfile=mods\\a.asi\r\nfile=mods\\a\\one.png\r\n");
        // The whole folder somewhere else: Remove still finds the files.
        let moved = lab.0.join("moved");
        std::fs::rename(lab.play(), &moved).unwrap();
        assert_eq!(installed(Some(&moved)), HashMap::from([("a-mod".to_string(), "v1.0".to_string())]));
        assert!(remove("a-mod", &moved).unwrap().starts_with("2 file(s) removed"));
        assert_eq!(walk(&moved), [moved.join("vodka.exe")]);
        assert!(mods_dir(&moved).is_dir() && !moved.join("mods/a").exists() && !moved.join(RECORDS).exists());
        assert!(remove("a-mod", &moved).is_err());
    }

    #[test]
    fn a_record_never_leads_out_of_the_folder() {
        let lab = Lab::new();
        write(&lab.0.join("precious.txt"), b"mine");
        let out = lab.0.join("precious.txt").display().to_string();
        lab.has("scorpion-mods/x.txt", format!("tag=1\r\nfile=..\\precious.txt\r\nfile={out}\r\nfile=mods\\x.asi\r\nbackup=mods\\x.asi|..\\precious.txt\r\n").as_bytes()).has("mods/x.asi", b"x");
        assert_eq!(lab.record("x").files, ["mods\\x.asi"]);
        remove("x", &lab.play()).unwrap();
        assert_eq!(std::fs::read(lab.0.join("precious.txt")).unwrap(), b"mine");
        for bad in ["", "..", "a\\..\\b", "C:\\x", "\\x", "a//b", "a\\", "nul", "mods\\com1.dll", "x.", "a:b", "a/b"] {
            assert!(!inside(bad), "{bad}");
        }
        assert!(inside("mods\\My Mod (2)\\été.png") && inside("console\\common.txt"));
    }

    #[test]
    fn nothing_is_written_through_a_link_out_of_the_folder() {
        let lab = Lab::new();
        let outside = lab.0.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let made = Command::new("cmd.exe").arg("/c").arg("mklink").arg("/J").arg(lab.play().join("mods")).arg(&outside).output().unwrap();
        assert!(made.status.success());
        let e = lab.release(&[("a.asi", native())]).install("a", "v1").unwrap_err();
        assert!(e.contains("outside"), "{e}");
        assert!(entries(&outside).is_empty() && installed(Some(&lab.play())).is_empty());
        std::fs::remove_dir(lab.play().join("mods")).unwrap();
    }

    #[test]
    fn an_update_keeps_settings_and_takes_out_what_is_gone() {
        let lab = Lab::new();
        lab.release(&[("m.asi", b"one".to_vec()), ("m.ini", b"key = 1".to_vec()), ("m/settings.json", b"{}".to_vec()), ("m/old.png", vec![1]), ("m/data.json", b"1".to_vec())]).install("m", "v1").unwrap();
        // Settings are the user's from the start: not listed.
        assert_eq!(lab.record("m").files, ["mods\\m.asi", "mods\\m\\data.json", "mods\\m\\old.png"]);
        lab.has("mods/m.ini", b"key = MINE").has("mods/m/settings.json", b"{mine}");
        let said = lab.release(&[("m.asi", b"two".to_vec()), ("m.ini", b"key = 2".to_vec()), ("m/settings.json", b"{2}".to_vec()), ("m/data.json", b"2".to_vec())]).install("m", "v2").unwrap();
        assert!(said.contains("Your settings were kept"), "{said}");
        assert_eq!((lab.text("mods/m.asi"), lab.text("mods/m.ini"), lab.text("mods/m/settings.json"), lab.text("mods/m/data.json")), ("two".into(), "key = MINE".into(), "{mine}".into(), "2".into()));
        assert!(!lab.play().join("mods/m/old.png").exists());
        assert_eq!(installed(Some(&lab.play()))["m"], "v2");
        // No copies are left of the earlier version.
        assert_eq!(entries(&lab.play().join(RECORDS)).len(), 1);
        remove("m", &lab.play()).unwrap();
        assert_eq!(lab.all(), ["mods/m/settings.json", "mods/m.ini"]);
    }

    #[test]
    fn settings_are_told_from_data() {
        let code = ["x3vice".to_string()];
        for yes in ["mods\\a.ini", "vise.ini", "mods\\x\\Config.toml", "mods\\x3vice.json", "mods\\x\\user-settings.json", "plugins\\vise-menu-settings.json", "plugins\\locales\\de.json", "x.history"] {
            assert!(is_settings(yes, &code), "{yes}");
        }
        for no in ["mods\\a.asi", "profiles\\1.0.2.1.json", "vise-bundle.json", "mods\\catalog\\cars.json", "mods\\x\\mod.toml", "mods\\x\\manifest.json", "scripts\\a.luau", "mods\\x\\readme.txt", "mods\\x\\locales\\en-US.ini"] {
            assert!(!is_settings(no, &code), "{no}");
        }
    }

    #[test]
    fn a_failed_update_leaves_the_earlier_version() {
        use std::os::windows::fs::OpenOptionsExt;
        let lab = Lab::new();
        lab.has("mods/c.dll", b"by hand");
        lab.release(&[("a.asi", b"a1".to_vec()), ("z.asi", b"z1".to_vec()), ("gone.png", vec![1])]).install("m", "v1").unwrap();
        let before = (lab.all(), lab.text("scorpion-mods/m.txt"));
        lab.release(&[("a.asi", b"a2".to_vec()), ("b/new.png", vec![1]), ("c.dll", b"c2".to_vec()), ("z.asi", b"z2".to_vec())]);
        // As while the game runs: the last file cannot be written.
        let held = std::fs::File::options().read(true).share_mode(1).open(lab.play().join("mods/z.asi")).unwrap();
        let e = lab.install("m", "v2").unwrap_err();
        assert!(e.contains("game running") && e.contains("Version v1 is still there"), "{e}");
        assert_eq!((lab.all(), lab.text("scorpion-mods/m.txt")), before);
        assert_eq!((lab.text("mods/a.asi"), lab.text("mods/c.dll"), lab.text("mods/z.asi")), ("a1".into(), "by hand".into(), "z1".into()));
        assert_eq!(entries(&lab.play().join(RECORDS)).len(), 1);
        // Remove then too: what could not go stays recorded.
        assert!(remove("m", &lab.play()).is_err());
        assert_eq!(lab.record("m").files, ["mods\\z.asi"]);
        drop(held);
        remove("m", &lab.play()).unwrap();
        assert_eq!(lab.all(), ["mods/c.dll"]);
        // A first install that fails leaves nothing.
        lab.release(&[("a.asi", b"a".to_vec()), ("c.dll", b"c".to_vec())]);
        let held = std::fs::File::options().read(true).share_mode(1).open(lab.play().join("mods/c.dll")).unwrap();
        assert!(lab.install("m", "v1").unwrap_err().contains("Nothing was installed"));
        drop(held);
        assert_eq!(lab.all(), ["mods/c.dll"]);
        assert!(!lab.play().join(RECORDS).exists());
    }

    #[test]
    fn files_two_mods_share_stay_until_both_are_gone() {
        let lab = Lab::new();
        lab.has("mods/lib.dll", b"by hand");
        lab.release(&[("a.asi", vec![1]), ("lib.dll", b"lib".to_vec())]).install("a", "v1").unwrap();
        let said = lab.release(&[("b.asi", vec![1]), ("lib.dll", b"lib 2".to_vec())]).install("b", "v1").unwrap();
        assert!(said.contains("lib.dll (of a)"), "{said}");
        // An update of one without it leaves it to the other; then the last one brings back what was there.
        lab.release(&[("a.asi", vec![2])]).install("a", "v2").unwrap();
        assert_eq!(lab.text("mods/lib.dll"), "lib 2");
        assert!(remove("a", &lab.play()).unwrap().starts_with("1 file(s)"));
        assert_eq!(lab.all(), ["mods/b.asi", "mods/lib.dll"]);
        remove("b", &lab.play()).unwrap();
        assert_eq!((lab.all(), lab.text("mods/lib.dll")), (vec!["mods/lib.dll".to_string()], "by hand".to_string()));
        assert!(!lab.play().join(RECORDS).exists());
        // A DLL beside the program can be only one mod's.
        lab.release(&[("winmm.dll", vec![1])]).install("one", "v1").unwrap();
        let e = lab.release(&[("winmm.dll", vec![2])]).install("two", "v1").unwrap_err();
        assert!(e.contains("so does one"), "{e}");
        assert_eq!(std::fs::read(lab.play().join("winmm.dll")).unwrap(), [1]);
    }

    #[test]
    fn vise_updates_without_losing_its_settings() {
        let lab = Lab::new();
        lab.release(&vise("VISE-1/", "0.9.5")).install("vise", "v0.9.5").unwrap();
        assert_eq!(lab.all(), ["plugins/vise-luau.asi", "plugins/vise-menu.asi", "profiles/1.0.2.1.json", "vise-bundle.json", "vise.ini", "vise_core.dll", "xinput1_4.dll"]);
        assert!(!lab.record("vise").lists("vise.ini"));
        lab.has("vise.ini", b"[vise]\r\ntick_hz = 30\r\n").has("plugins/vise-menu-settings.json", b"mine");
        lab.release(&vise("VISE-2/", "0.9.8")).install("vise", "v0.9.8").unwrap();
        assert_eq!((lab.text("vise.ini"), lab.text("vise_core.dll")), ("[vise]\r\ntick_hz = 30\r\n".into(), "core 0.9.8".into()));
        assert_eq!(present("vise", "VISE", Some(&lab.play())), Some(Some([0, 9, 8])));
        // What the user turned off stays off.
        std::fs::create_dir_all(lab.play().join("plugins/.disabled")).unwrap();
        std::fs::rename(lab.play().join("plugins/vise-menu.asi"), lab.play().join("plugins/.disabled/vise-menu.asi")).unwrap();
        lab.install("vise", "v0.9.8").unwrap();
        assert!(!lab.play().join("plugins/vise-menu.asi").exists());
        std::fs::remove_dir_all(lab.play().join("plugins/.disabled")).unwrap();
        // An older one does not go over it.
        let e = lab.release(&vise("", "0.9.5")).install("vise", "v0.9.5").unwrap_err();
        assert!(e.contains("newer"), "{e}");
        remove("vise", &lab.play()).unwrap();
        assert_eq!(lab.all(), ["plugins/vise-menu-settings.json", "vise.ini"]);
        assert_eq!(present("vise", "VISE", Some(&lab.play())), None);
    }

    #[test]
    fn vise_a_mod_brings_is_vises_own_and_never_older() {
        let lab = Lab::new();
        let with = |v: &str| [vise("run/", v), vec![("run/plugins/shop.asi", plugin()), ("run/scripts/shop.luau", vec![1])]].concat();
        // None there: it comes with the mod, but stays when the mod goes, for others that use it.
        let said = lab.release(&with("0.9.5")).install("shop", "v1").unwrap();
        assert!(said.contains("VISE 0.9.5 came with it"), "{said}");
        assert_eq!(lab.record("shop").files, ["plugins\\shop.asi", "scripts\\shop.luau"]);
        assert_eq!(installed(Some(&lab.play()))["vise"], "v0.9.5");
        remove("shop", &lab.play()).unwrap();
        assert!(lab.play().join("vise_core.dll").is_file() && !lab.play().join("plugins/shop.asi").exists());
        // A newer one there is kept, and so is one put in by hand; missing extras are only named.
        for by_hand in [false, true] {
            let lab = Lab::new();
            if by_hand {
                lab.has("vise_core.dll", b"core 0.9.5").has("vise-bundle.json", &bundle("0.9.5")).has("xinput1_4.dll", &proxy()).has("plugins/vise-luau.asi", b"luau 0.9.5");
            } else {
                lab.release(&vise("", "0.9.5")).install("vise", "v0.9.5").unwrap();
            }
            let before = lab.all();
            let said = lab.release(&with("0.8.0")).install("shop", "v1").unwrap();
            assert!(said.contains("VISE 0.9.5 kept"), "{said}");
            assert_eq!(said.contains("Not added: vise-menu.asi"), by_hand, "{said}");
            assert_eq!((lab.text("vise_core.dll"), present("vise", "VISE", Some(&lab.play()))), ("core 0.9.5".into(), Some(Some([0, 9, 5]))));
            remove("shop", &lab.play()).unwrap();
            assert!(before.iter().all(|f| lab.all().contains(f)), "{:?}", lab.all());
            // An older one there is updated, and by hand or not, only the parts it has.
            let said = lab.release(&with("0.9.8")).install("shop", "v2").unwrap();
            assert!(said.contains("VISE updated from 0.9.5 to 0.9.8"), "{said}");
            assert_eq!((lab.text("vise_core.dll"), lab.play().join("plugins/vise-menu.asi").exists()), ("core 0.9.8".into(), !by_hand));
            assert_eq!(installed(Some(&lab.play()))["vise"], "v0.9.8");
        }
    }

    #[test]
    fn no_other_loader_takes_the_name_of_vises() {
        let lab = Lab::new();
        let loader = || vec![("xinput1_4.dll", native()), ("a.asi", native())];
        // Without VISE it may lie there; VISE does not go over it then.
        lab.release(&loader()).install("a", "v1").unwrap();
        assert_eq!(lab.all(), ["mods/a.asi", "xinput1_4.dll"]);
        let e = lab.release(&vise("", "0.9.5")).install("vise", "v0.9.5").unwrap_err();
        assert!(e.contains("take that mod out first"), "{e}");
        remove("a", &lab.play()).unwrap();
        lab.install("vise", "v0.9.5").unwrap();
        let e = lab.release(&loader()).install("a", "v1").unwrap_err();
        assert!(e.contains("would replace VISE's"), "{e}");
        assert!(Pe::read(&lab.play().join("xinput1_4.dll")).unwrap().offers("vise_xinput_proxy_marker"));
        assert!(!lab.play().join("mods/a.asi").exists());
    }

    #[test]
    fn mods_put_in_by_hand_count_and_can_be_updated() {
        let lab = Lab::new();
        lab.has("mods/x3GPS.dll", b"by hand").has("mods/x3GPS.ini", b"mine").has("mods/phonemod-v7.dll", b"p").has("mods/native_input.dll", b"n");
        lab.has("plugins/LeonidaExchange.asi", b"lx").has("LeonidaExchange/lib/a.luau", b"lx").has("scripts/street_scene.luau", b"s");
        lab.has("vise_core.dll", b"core").has("vise-bundle.json", &bundle("0.9.5"));
        let play = lab.play();
        let there = |id: &str, name: &str| present(id, name, Some(&play));
        assert_eq!(there("vise", "VISE"), Some(Some([0, 9, 5])));
        for (id, name) in [("x3gps", "x3GPS"), ("phonemod", "PhoneMod"), ("native-input", "Native Input"), ("leonida-exchange", "Leonida Exchange"), ("street-scene", "Street Scene")] {
            assert_eq!(there(id, name), Some(None), "{id}");
        }
        assert_eq!(there("kerosene", "Kerosene"), None);
        assert_eq!(present("x3gps", "x3GPS", None), None);
        // Over the top: the new version in, the settings kept, and Remove brings the earlier file back.
        lab.release(&[("x3GPS.dll", b"v0.3.3".to_vec()), ("x3GPS.ini", b"new".to_vec())]).install("x3gps", "v0.3.3").unwrap();
        assert_eq!((lab.text("mods/x3GPS.dll"), lab.text("mods/x3GPS.ini")), ("v0.3.3".into(), "mine".into()));
        assert_eq!(there("x3gps", "x3GPS"), Some(Some([0, 3, 3])));
        // Also after an update, which knows its own file.
        lab.release(&[("x3GPS.dll", b"v0.3.4".to_vec())]).install("x3gps", "v0.3.4").unwrap();
        remove("x3gps", &play).unwrap();
        assert_eq!((lab.text("mods/x3GPS.dll"), lab.text("mods/x3GPS.ini")), ("by hand".into(), "mine".into()));
        assert!(!play.join(RECORDS).exists());
        // The same version over the top, or a part of it the same: Remove leaves what was there, whole.
        let before = lab.all();
        lab.release(&[("Shop/a.luau", b"1".to_vec()), ("Shop/b.luau", b"1".to_vec()), ("plugins/shop.asi", plugin())]);
        lab.has("Shop/a.luau", b"1").has("Shop/b.luau", b"1").has("plugins/shop.asi", &plugin()).install("shop", "v1").unwrap();
        assert!(remove("shop", &play).unwrap().contains("nothing removed"));
        lab.install("shop", "v1").unwrap();
        lab.release(&[("Shop/a.luau", b"2".to_vec()), ("Shop/c.luau", b"2".to_vec()), ("plugins/shop.asi", plugin())]).install("shop", "v2").unwrap();
        let said = remove("shop", &play).unwrap();
        assert!(said.contains("1 file(s) removed") && said.contains("1 file(s) that were there before"), "{said}");
        assert_eq!((lab.all().len(), lab.text("Shop/a.luau"), lab.text("Shop/b.luau")), (before.len() + 3, "1".into(), "1".into()));
        // A record whose files someone took out by hand does not count.
        lab.release(&[("gone.asi", vec![1])]).install("gone", "v1").unwrap();
        std::fs::remove_file(play.join("mods/gone.asi")).unwrap();
        assert_eq!(there("gone", "Gone"), None);
    }

    /// A zip of these files, as they are.
    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let crc = |b: &[u8]| {
            !b.iter().fold(!0u32, |mut c, x| {
                c ^= u32::from(*x);
                (0..8).for_each(|_| c = if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 });
                c
            })
        };
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for (name, bytes) in files {
            let mut about = vec![20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0];
            about.extend(crc(bytes).to_le_bytes());
            about.extend((bytes.len() as u32).to_le_bytes());
            about.extend((bytes.len() as u32).to_le_bytes());
            about.extend((name.len() as u32).to_le_bytes());
            list.extend(b"PK\x01\x02\x14\0");
            list.extend(&about);
            list.extend([0; 10]);
            list.extend((out.len() as u32).to_le_bytes());
            list.extend(name.bytes());
            out.extend(b"PK\x03\x04");
            out.extend(&about);
            out.extend(name.bytes());
            out.extend(*bytes);
        }
        let at = out.len() as u32;
        let n = files.len() as u16;
        out.extend(&list);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend(n.to_le_bytes());
        out.extend(n.to_le_bytes());
        out.extend((list.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn unpacks_a_zip_but_nothing_that_leads_out_of_it() {
        let lab = Lab::new();
        let file = lab.0.join("x.zip");
        write(&file, &zip(&[("Mod/a.asi", b"a"), ("Mod/a b/c.png", b"c")]));
        unzip(&file, &lab.new_dir()).unwrap();
        assert_eq!(lab.install("a", "v1").map(|_| lab.all()).unwrap(), ["mods/a b/c.png", "mods/a.asi"]);
        for bad in ["../evil.asi", "a/../../evil.asi", "/evil.asi", "C:/evil.asi", "..\\evil.asi"] {
            write(&file, &zip(&[("a.asi", b"a"), (bad, b"evil")]));
            let to = lab.0.join("deep/er");
            assert!(unzip(&file, &to).is_err(), "{bad}");
            assert!(walk(&to).is_empty(), "{bad}");
            let _ = std::fs::remove_dir_all(lab.0.join("deep"));
        }
        write(&file, b"no zip");
        assert!(unzip(&file, &lab.new_dir()).is_err());
    }

    #[test]
    fn vise_ini_changes_only_for_scripts_that_would_not_load() {
        let lab = Lab::new();
        let play = lab.play();
        let ini = |text: &str| {
            lab.has("vise.ini", text.as_bytes());
            let said = tune_vise_ini(&play);
            (said, lab.text("vise.ini"))
        };
        lab.has("scripts/a.luau", &vec![b'-'; 70_000]).has("scripts/lib/m.luau", b"x").has("scripts/.disabled/big.luau", &vec![b'-'; 900_000]);
        // No vise.ini: nothing done. The usual limits are enough: not a byte changed.
        assert!(tune_vise_ini(&play).is_empty() && !play.join("vise.ini").exists());
        for enough in ["[vise]\r\ntick_hz = 60\r\n", "", "[vise]\nmax_source_bytes = 80000 ; mine\n[luau]\nmax_scripts = 1 # one", "\u{feff}[vise]\nenable_overlay = true"] {
            assert_eq!(ini(enough), (vec![], enough.to_string()));
        }
        assert!(!play.join("vise.ini.before-scorpion").exists());
        // Too small: raised where it is set, the remark kept; `[luau]` goes before `[vise]`.
        let (said, text) = ini("[vise]\r\nmax_source_bytes = 65536 ; small\r\n");
        assert_eq!((said, text.as_str()), (vec!["vise.ini: max_source_bytes 65536 -> 131072".to_string()], "[vise]\r\nmax_source_bytes = 131072 ; small\r\n"));
        assert_eq!(lab.text("vise.ini.before-scorpion"), "[vise]\r\nmax_source_bytes = 65536 ; small\r\n");
        let (_, text) = ini("[vise]\nmax_source_bytes = 262144\n[luau]\nmax_source_bytes = 4096\n");
        assert_eq!(text, "[vise]\nmax_source_bytes = 262144\n[luau]\nmax_source_bytes = 131072\n");
        // Again: enough now. The overlay off is the user's choice: only said.
        assert!(tune_vise_ini(&play).is_empty());
        let (said, text) = ini("[vise]\nenable_overlay = false\n");
        assert!(said[0].contains("enable_overlay is off") && text == "[vise]\nenable_overlay = false\n");
        // Another folder for the scripts, and more of them than slots.
        for i in 0..40 {
            lab.has(&format!("lua/{i}.luau"), b"x");
        }
        let (said, text) = ini("[vise]\nscripts_dir = lua\n");
        assert_eq!((said, text.as_str()), (vec!["vise.ini: max_scripts 32 -> 40".to_string()], "[vise]\nmax_scripts = 40\nscripts_dir = lua\n"));
    }
}
