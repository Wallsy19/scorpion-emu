//! The Mods section: the community's mods as PortWatch lists them
//! (https://portwatch-vi.xyz/mods/), each with its authors, its PortWatch page
//! and its source. The list is PortWatch's public `data/mods.json`; mods
//! PortWatch has taken down are left out. Nothing is downloaded or installed
//! from here: each mod's own page says how to install it.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// PortWatch's mods page, credited as the source of the list.
pub const SOURCE: &str = "https://portwatch-vi.xyz/mods/";
const DATA: &str = "https://portwatch-vi.xyz/data/mods.json";
const AGENT: &str = "User-Agent: ScorpionAIOLauncher";
const NO_WINDOW: u32 = 0x0800_0000;

/// PortWatch's categories, with the names its tabs give them.
pub const CATEGORIES: [(&str, &str); 8] = [
    ("launchers", "Launchers"),
    ("menus", "Mod menus"),
    ("multiplayer", "Multiplayer"),
    ("hooks", "Script hooks"),
    ("graphics", "Graphics"),
    ("fixes", "Fixes"),
    ("fun", "Fun"),
    ("other", "Other"),
];

pub fn category_name(id: &str) -> &str {
    CATEGORIES.iter().find(|(k, _)| *k == id).map_or("Other", |(_, n)| n)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mod {
    pub id: String,
    pub name: String,
    /// The repository's owner: the GitHub account the mod is published under.
    pub author: String,
    pub repo_url: String,
    pub category: String,
    pub description: String,
    /// The repository's own one-line description (`description` is PortWatch's lead when it
    /// has one): read with it for what the mod needs.
    pub about: String,
    pub licence: String,
    pub language: String,
    pub stars: u64,
    pub trending: u64,
    pub listed: String,
    pub release: String,
    /// Testers' answers by port: name, worked, asked.
    pub works: Vec<(String, u64, u64)>,
}

impl Mod {
    /// Its page on PortWatch.
    pub fn portwatch_url(&self) -> String {
        format!("{SOURCE}#{}", self.id)
    }
}

fn cache_file() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ScorpionLauncher").join("portwatch-mods.json")
}

/// The list saved the last time it was fetched.
pub fn cached() -> Option<Vec<Mod>> {
    parse(&std::fs::read_to_string(cache_file()).ok()?)
}

/// Fetches the list from PortWatch, and saves it for the next start.
pub fn fetch() -> Result<Vec<Mod>, String> {
    let curl = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from).join("System32").join("curl.exe");
    let out = Command::new(curl)
        .args(["-s", "-L", "--fail", "-m", "20", "-H", AGENT, DATA])
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| format!("could not run curl ({e})"))?;
    if !out.status.success() {
        return Err(format!("no answer from PortWatch (offline or busy, curl exit {})", out.status.code().unwrap_or(-1)));
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mods = parse(&text).ok_or("PortWatch's list could not be read")?;
    if let Some(dir) = cache_file().parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(cache_file(), &text);
    Ok(mods)
}

/// A link we open: https only.
fn link(url: &str) -> Option<String> {
    let url = url.trim();
    (url.starts_with("https://") && !url.contains(char::is_whitespace)).then(|| url.to_string())
}

/// A mod that unlocks paid editions or add-on packs (Ultimate Edition, Vintage
/// Vice City Pack): not listed here. They are paid content the player must own.
fn unlocks_paid_content(name: &str, description: &str) -> bool {
    let t = format!("{name} {description}").to_lowercase();
    t.contains("unlock") && ["edition", "dlc", " pack", "shark card", "premium"].iter().any(|w| t.contains(w))
}

/// The mods of PortWatch's `mods.json`, those taken down left out.
pub fn parse(text: &str) -> Option<Vec<Mod>> {
    let json = json::parse(text)?;
    let mods = json.get("mods")?.arr();
    Some(
        mods.iter()
            .filter(|m| m.get("hidden").is_none_or(|h| *h == json::Json::Null))
            .filter_map(|m| {
                let s = |v: Option<&json::Json>| v.and_then(json::Json::str).unwrap_or("").trim().to_string();
                let n = |v: Option<&json::Json>| v.and_then(json::Json::num).unwrap_or(0.0).max(0.0) as u64;
                let id = s(m.get("id"));
                if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') {
                    return None;
                }
                let repo = s(m.get("repo"));
                let repo_url = link(&s(m.get("repoUrl"))).or_else(|| (!repo.is_empty()).then(|| format!("https://github.com/{repo}")))?;
                let author = repo.split('/').next().filter(|a| !a.is_empty()).map(str::to_string).or_else(|| {
                    repo_url.trim_start_matches("https://").split('/').nth(1).map(str::to_string)
                })?;
                let gh = m.get("gh");
                let lead = s(gh.and_then(|g| g.get("lead")));
                let description = if lead.is_empty() { s(gh.and_then(|g| g.get("description"))) } else { lead };
                let name = Some(s(m.get("name"))).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone());
                if unlocks_paid_content(&name, &description) {
                    return None;
                }
                let works = m
                    .get("works")
                    .map(json::Json::arr)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|w| Some((s(w.get("name")), n(w.get("yes")), n(w.get("n")))).filter(|(name, _, asked)| !name.is_empty() && *asked > 0))
                    .collect();
                Some(Mod {
                    name,
                    id,
                    author,
                    repo_url,
                    category: s(m.get("category")),
                    description,
                    about: s(gh.and_then(|g| g.get("description"))),
                    licence: s(gh.and_then(|g| g.get("licence"))),
                    language: s(gh.and_then(|g| g.get("language"))),
                    stars: n(gh.and_then(|g| g.get("stars"))),
                    trending: n(m.get("trending")),
                    listed: s(m.get("listedAt")),
                    release: s(gh.and_then(|g| g.get("release")).and_then(|r| r.get("tag"))),
                    works,
                })
            })
            .collect(),
    )
}

// ---------------------------------------------------------------- other emulators

/// Another emulator on this PC. Its mods load in ours where they are (the
/// emulator's `VICTORY_MODS_FROM`), by its own folder rules.
#[derive(Clone, Debug, PartialEq)]
pub struct Other {
    pub exe: PathBuf,
    pub kind: &'static str,
    /// `.dll` and `.asi` files in its mods folders.
    pub mods: usize,
    /// VISE is installed beside it.
    pub vise: bool,
}

/// What kind of emulator an exe is, by its name: larp (and its builds,
/// `larp-*.exe`), VODKA, or another VIctory build.
pub fn other_kind(file_name: &str) -> Option<&'static str> {
    let n = file_name.to_ascii_lowercase();
    if !n.ends_with(".exe") {
        return None;
    }
    if n == "vodka.exe" {
        return Some("VODKA");
    }
    if n == "victory.exe" {
        return Some("VIctory");
    }
    let helper = ["launcher", "setup", "install", "update", "uninst", "crash", "report"].iter().any(|w| n.contains(w));
    (n.starts_with("larp") && !helper).then_some("larp")
}

fn local() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// An emulator's own mods folders, by its rules (as the emulator reads them):
/// `mods` beside its exe, and beside its `bin` folder when the exe is in one;
/// larp's `%LOCALAPPDATA%\larp\mods`, VODKA's `%LOCALAPPDATA%\VODKA\mods`.
/// (A VIctory build's `%LOCALAPPDATA%\victory\mods` is ours too, so not
/// counted as its own.)
pub fn other_mods_folders(exe: &Path, local: Option<&Path>) -> Vec<PathBuf> {
    let Some(dir) = exe.parent() else { return Vec::new() };
    let mut dirs = vec![dir.join("mods")];
    if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin"))
        && let Some(up) = dir.parent()
    {
        dirs.push(up.join("mods"));
    }
    let kind = exe.file_name().and_then(|n| other_kind(&n.to_string_lossy()));
    if let Some(local) = local {
        match kind {
            Some("larp") => dirs.push(local.join("larp").join("mods")),
            Some("VODKA") => dirs.push(local.join("VODKA").join("mods")),
            _ => {}
        }
    }
    dirs
}

fn mod_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file() && e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("dll") || x.eq_ignore_ascii_case("asi")))
                .count()
        })
        .unwrap_or(0)
}

/// What an emulator's exe has for ours: its kind, its mods, VISE beside it.
pub fn describe(exe: &Path) -> Option<Other> {
    let kind = other_kind(&exe.file_name()?.to_string_lossy())?;
    let dir = exe.parent()?;
    let mut seen = std::collections::HashSet::new();
    let mods = other_mods_folders(exe, local().as_deref())
        .into_iter()
        .filter(|d| seen.insert(d.to_string_lossy().to_lowercase()))
        .map(|d| mod_files(&d))
        .sum();
    let vise = dir.join("vise_core.dll").is_file() && dir.join("xinput1_4.dll").is_file();
    Some(Other { exe: exe.to_path_buf(), kind, mods, vise })
}

/// Looks for other emulators on `drives` and in `%LOCALAPPDATA%`, a few
/// folders deep (names only, as the game search), leaving out `skip` (our
/// own emulator's folders). Stops after a minute.
pub fn find_others(drives: Vec<PathBuf>, skip: &[PathBuf]) -> Vec<Other> {
    const SKIP: [&str; 21] = [
        "windows", "programdata", "appdata", "system volume information", "$recycle.bin", "recovery", "node_modules", ".git",
        "target", "perflogs", "msocache", "windowsapps", "temp", "microsoft", "packages", "google", "mozilla", "nvidia",
        "nvidia corporation", "d3dscache", "crashdumps",
    ];
    let skip: Vec<String> = skip.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
    let start = std::time::Instant::now();
    let mut queue: std::collections::VecDeque<(PathBuf, u32)> = drives.into_iter().chain(local()).map(|d| (d, 0)).collect();
    let mut found: Vec<Other> = Vec::new();
    while let Some((dir, depth)) = queue.pop_front() {
        if start.elapsed().as_secs() > 60 {
            break;
        }
        if skip.contains(&dir.to_string_lossy().to_lowercase()) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_lowercase();
            if ft.is_file() {
                if other_kind(&name).is_some()
                    && let Some(o) = describe(&e.path())
                    && !found.iter().any(|f| f.exe == o.exe)
                {
                    found.push(o);
                }
            } else if ft.is_dir() && depth < 5 && !SKIP.contains(&name.as_str()) && !name.starts_with('$') {
                queue.push_back((e.path(), depth + 1));
            }
        }
    }
    found.sort_by(|a, b| b.mods.cmp(&a.mods).then_with(|| a.exe.cmp(&b.exe)));
    found
}

/// Just enough JSON for PortWatch's list (no new dependency).
pub mod json {
    #[derive(Clone, Debug, PartialEq)]
    pub enum Json {
        Null,
        Bool(bool),
        Num(f64),
        Str(String),
        Arr(Vec<Json>),
        Obj(Vec<(String, Json)>),
    }

    impl Json {
        pub fn get(&self, key: &str) -> Option<&Json> {
            match self {
                Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }
        pub fn str(&self) -> Option<&str> {
            if let Json::Str(s) = self { Some(s) } else { None }
        }
        pub fn num(&self) -> Option<f64> {
            if let Json::Num(n) = self { Some(*n) } else { None }
        }
        pub fn arr(&self) -> &[Json] {
            if let Json::Arr(a) = self { a } else { &[] }
        }
    }

    pub fn parse(text: &str) -> Option<Json> {
        let mut p = Parser { b: text.as_bytes(), i: 0, depth: 0 };
        let v = p.value()?;
        p.ws();
        (p.i == p.b.len()).then_some(v)
    }

    struct Parser<'a> {
        b: &'a [u8],
        i: usize,
        depth: u32,
    }

    impl Parser<'_> {
        fn ws(&mut self) {
            while matches!(self.b.get(self.i), Some(b' ' | b'\n' | b'\r' | b'\t')) {
                self.i += 1;
            }
        }
        fn peek(&self) -> Option<u8> {
            self.b.get(self.i).copied()
        }
        fn value(&mut self) -> Option<Json> {
            self.ws();
            match self.peek()? {
                b'{' => self.nested(Self::object),
                b'[' => self.nested(Self::array),
                b'"' => self.string().map(Json::Str),
                b't' => self.word("true", Json::Bool(true)),
                b'f' => self.word("false", Json::Bool(false)),
                b'n' => self.word("null", Json::Null),
                _ => self.number(),
            }
        }
        fn nested(&mut self, f: fn(&mut Self) -> Option<Json>) -> Option<Json> {
            self.depth += 1;
            if self.depth > 64 {
                return None;
            }
            let v = f(self);
            self.depth -= 1;
            v
        }
        fn word(&mut self, w: &str, v: Json) -> Option<Json> {
            self.b[self.i..].starts_with(w.as_bytes()).then(|| {
                self.i += w.len();
                v
            })
        }
        fn number(&mut self) -> Option<Json> {
            let start = self.i;
            while matches!(self.peek(), Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')) {
                self.i += 1;
            }
            std::str::from_utf8(&self.b[start..self.i]).ok()?.parse().ok().map(Json::Num)
        }
        fn hex4(&mut self) -> Option<u32> {
            let s = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
            self.i += 4;
            u32::from_str_radix(s, 16).ok()
        }
        fn string(&mut self) -> Option<String> {
            self.i += 1;
            let mut out = String::new();
            loop {
                let start = self.i;
                while !matches!(self.peek()?, b'"' | b'\\') {
                    self.i += 1;
                }
                out.push_str(std::str::from_utf8(&self.b[start..self.i]).ok()?);
                if self.peek()? == b'"' {
                    self.i += 1;
                    return Some(out);
                }
                self.i += 1;
                let escape = self.peek()?;
                self.i += 1;
                out.push(match escape {
                    b'"' => '"',
                    b'\\' => '\\',
                    b'/' => '/',
                    b'b' => '\u{8}',
                    b'f' => '\u{c}',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'u' => {
                        let hi = self.hex4()?;
                        let code = if (0xD800..0xDC00).contains(&hi) && self.b.get(self.i..self.i + 2) == Some(b"\\u") {
                            self.i += 2;
                            let lo = self.hex4()?;
                            (0xDC00..0xE000).contains(&lo).then(|| 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00))
                        } else {
                            Some(hi)
                        };
                        code.and_then(char::from_u32).unwrap_or('\u{FFFD}')
                    }
                    _ => return None,
                });
            }
        }
        fn array(&mut self) -> Option<Json> {
            self.i += 1;
            let mut items = Vec::new();
            self.ws();
            if self.peek()? == b']' {
                self.i += 1;
                return Some(Json::Arr(items));
            }
            loop {
                items.push(self.value()?);
                self.ws();
                match self.peek()? {
                    b',' => self.i += 1,
                    b']' => {
                        self.i += 1;
                        return Some(Json::Arr(items));
                    }
                    _ => return None,
                }
            }
        }
        fn object(&mut self) -> Option<Json> {
            self.i += 1;
            let mut fields = Vec::new();
            self.ws();
            if self.peek()? == b'}' {
                self.i += 1;
                return Some(Json::Obj(fields));
            }
            loop {
                self.ws();
                if self.peek()? != b'"' {
                    return None;
                }
                let key = self.string()?;
                self.ws();
                if self.peek()? != b':' {
                    return None;
                }
                self.i += 1;
                let value = self.value()?;
                fields.push((key, value));
                self.ws();
                match self.peek()? {
                    b',' => self.i += 1,
                    b'}' => {
                        self.i += 1;
                        return Some(Json::Obj(fields));
                    }
                    _ => return None,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_reads_what_portwatch_writes() {
        let j = json::parse(r#" {"a": [1, -2.5e1, true, null], "b": "x\"\u00e9\ud83d\ude00\n", "c": {}} "#).unwrap();
        assert_eq!(j.get("a").unwrap().arr().len(), 4);
        assert_eq!(j.get("a").unwrap().arr()[1].num(), Some(-25.0));
        assert_eq!(j.get("b").unwrap().str(), Some("x\"é😀\n"));
        assert!(json::parse("[1,]").is_none() && json::parse("{\"a\":1} x").is_none());
    }

    #[test]
    fn mods_keep_their_links_and_lose_taken_down_ones() {
        let text = r#"{"mods":[
            {"id":"florinida-fr","name":"Florinida FR","repo":"ItsMK1/florinida-fr","category":"fun",
             "works":[{"name":"vodka","yes":2,"n":2},{"name":"none","yes":0,"n":0}],"trending":3,"listedAt":"2026-12-14",
             "gh":{"lead":"Patrol Key Lento.","description":"x","licence":"GPL-3.0","language":"C++","stars":3,"release":{"tag":"v0.5"}}},
            {"id":"gone-one","name":"Gone","repo":"a/b","hidden":"gone"},
            {"id":"bad id!","name":"Bad","repo":"a/b"},
            {"id":"elsewhere","name":"Elsewhere","repoUrl":"https://codeberg.org/someone/thing","category":"menus"}
        ]}"#;
        let mods = parse(text).unwrap();
        assert_eq!(mods.len(), 2);
        let m = &mods[0];
        assert_eq!((m.author.as_str(), m.repo_url.as_str()), ("ItsMK1", "https://github.com/ItsMK1/florinida-fr"));
        assert_eq!(m.portwatch_url(), "https://portwatch-vi.xyz/mods/#florinida-fr");
        assert_eq!((m.description.as_str(), m.stars, m.release.as_str()), ("Patrol Key Lento.", 3, "v0.5"));
        assert_eq!(m.works, vec![("vodka".to_string(), 2, 2)]);
        assert_eq!((mods[1].author.as_str(), mods[1].repo_url.as_str()), ("someone", "https://codeberg.org/someone/thing"));
    }

    #[test]
    fn paid_edition_unlockers_are_not_listed() {
        let text = r#"{"mods":[
            {"id":"u","name":"VI Larp UED VVC Unlocker","repo":"a/u","category":"hooks","gh":{"lead":"One-click unlocker: Ultimate Edition + Vintage Vice City Pack."}},
            {"id":"v","name":"VISE","repo":"a/v","category":"hooks","gh":{"lead":"Mod loader and scripting framework."}}
        ]}"#;
        let names: Vec<String> = parse(text).unwrap().into_iter().map(|m| m.name).collect();
        assert_eq!(names, ["VISE"]);
    }

    #[test]
    fn other_emulators_by_name_and_their_mods_folders() {
        assert_eq!(other_kind("larp.exe"), Some("larp"));
        assert_eq!(other_kind("larp-coop.exe"), Some("larp"));
        assert_eq!(other_kind("LarpCity Launcher.exe"), None);
        assert_eq!(other_kind("VODKA.EXE"), Some("VODKA"));
        assert_eq!(other_kind("victory.exe"), Some("VIctory"));
        assert_eq!(other_kind("larp.dll"), None);
        let local = Path::new("L:\\local");
        assert_eq!(
            other_mods_folders(Path::new("E:\\Larp\\bin\\larp.exe"), Some(local)),
            [PathBuf::from("E:\\Larp\\bin\\mods"), PathBuf::from("E:\\Larp\\mods"), PathBuf::from("L:\\local\\larp\\mods")]
        );
        assert_eq!(other_mods_folders(Path::new("D:\\VODKA\\vodka.exe"), Some(local)), [PathBuf::from("D:\\VODKA\\mods"), PathBuf::from("L:\\local\\VODKA\\mods")]);
        assert_eq!(other_mods_folders(Path::new("F:\\fork\\victory.exe"), Some(local)), [PathBuf::from("F:\\fork\\mods")]);
    }
}
