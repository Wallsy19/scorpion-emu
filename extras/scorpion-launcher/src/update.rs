//! The update check: the latest release on GitHub, and the download of its setup.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const API_LATEST: &str = "https://api.github.com/repos/Wallsy19/scorpion-emu/releases/latest";
const AGENT: &str = "User-Agent: ScorpionAIOLauncher";
const NO_WINDOW: u32 = 0x0800_0000;

/// The latest release: its version, the setup to download and what it says is new.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub tag: String,
    /// The tag's numbers ("0.1.1" of "v0.1.1-wip").
    pub version: String,
    pub setup_url: String,
    /// Lowercase hex, from the asset's digest or the release notes.
    pub sha256: Option<String>,
    pub page: String,
    /// The first lines of the release's "What's new".
    pub news: Vec<String>,
}

fn curl() -> PathBuf {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    root.join("System32").join("curl.exe")
}

/// Asks GitHub for the latest release. `Err`: a short reason for the log.
pub fn latest() -> Result<Release, String> {
    let out = Command::new(curl())
        .args(["-s", "-L", "--fail", "-m", "15", "-H", "Accept: application/vnd.github+json", "-H", AGENT, API_LATEST])
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| format!("could not run curl ({e})"))?;
    if !out.status.success() {
        return Err(format!("no answer from GitHub (offline or busy, curl exit {})", out.status.code().unwrap_or(-1)));
    }
    parse_release(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| "the latest release has no setup to download".into())
}

/// Downloads the release's setup into %TEMP% and checks its SHA-256. `Ok`: its path.
pub fn download(r: &Release) -> Result<PathBuf, String> {
    let Some(want) = &r.sha256 else {
        return Err("the release gives no SHA-256 for its setup, so it was not downloaded (get it from the release page)".into());
    };
    let file = std::env::temp_dir().join(format!("Scorpion AIO Launcher Setup {}.exe", r.version));
    let _ = std::fs::remove_file(&file);
    let f = file.to_string_lossy().into_owned();
    let ok = Command::new(curl())
        .args(["-L", "--fail", "-s", "-S", "-m", "900", "-H", AGENT, "-o", &f, &r.setup_url])
        .creation_flags(NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        let _ = std::fs::remove_file(&file);
        return Err("the download failed (try again, or get it from the release page)".into());
    }
    match crate::sha256(&file) {
        Some(got) if got.eq_ignore_ascii_case(want) => Ok(file),
        Some(got) => {
            let _ = std::fs::remove_file(&file);
            Err(format!("the download's SHA-256 ({got}) is not the release's ({want}): deleted, not started"))
        }
        None => Err("could not read the downloaded setup".into()),
    }
}

/// The numbers of a tag: "v0.1.1-wip" gives "0.1.1".
pub fn version_of(tag: &str) -> String {
    tag.trim().trim_start_matches(['v', 'V']).chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>().trim_end_matches('.').to_string()
}

/// Whether version `a` is strictly newer than `b` (numbers compared part by part).
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u32> {
        let mut p: Vec<u32> = version_of(v).split('.').map(|n| n.parse().unwrap_or(0)).collect();
        p.resize(p.len().max(3), 0);
        p
    };
    let (a, b) = (parts(a), parts(b));
    let n = a.len().max(b.len());
    let get = |v: &[u32], i: usize| v.get(i).copied().unwrap_or(0);
    (0..n).map(|i| get(&a, i).cmp(&get(&b, i))).find(|o| o.is_ne()) == Some(std::cmp::Ordering::Greater)
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The first 64-hex run after "SHA-256" in the release notes.
fn sha_in_body(body: &str) -> Option<String> {
    let at = body.to_ascii_lowercase().find("sha-256")?;
    let rest = &body[at..];
    let mut run = String::new();
    for c in rest.chars() {
        if c.is_ascii_hexdigit() {
            run.push(c);
            if run.len() == 64 {
                return Some(run.to_ascii_lowercase());
            }
        } else {
            run.clear();
        }
    }
    None
}

/// Plain text of a Markdown line: no bullet, numbering or bold marks.
fn plain(line: &str) -> String {
    let t = line.trim();
    let t = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).unwrap_or(t);
    let t = match t.split_once(". ") {
        Some((n, rest)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => t,
    };
    let t = t.replace("**", "").replace('`', "");
    if t.chars().count() > 170 { t.chars().take(167).collect::<String>() + "..." } else { t }
}

/// Up to four lines under the notes' "What's new" heading, else their first three lines.
fn news(body: &str) -> Vec<String> {
    let lines: Vec<&str> = body.lines().collect();
    let heading = lines.iter().position(|l| {
        let l = l.to_lowercase().replace('\u{2019}', "'");
        l.trim_start().starts_with('#') && (l.contains("what's new") || l.contains("whats new"))
    });
    let picked: Vec<String> = match heading {
        Some(h) => lines[h + 1..]
            .iter()
            .take_while(|l| !l.trim_start().starts_with('#'))
            .filter(|l| !l.trim().is_empty())
            .take(4)
            .map(|l| plain(l))
            .collect(),
        None => lines.iter().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).take(3).map(|l| plain(l)).collect(),
    };
    picked.into_iter().filter(|l| !l.is_empty()).collect()
}

/// Reads GitHub's answer for a release.
pub fn parse_release(text: &str) -> Option<Release> {
    let v = json::parse(text)?;
    let tag = v.get("tag_name")?.as_str()?.to_string();
    let body = v.get("body").and_then(json::Json::as_str).unwrap_or("");
    let page = v.get("html_url").and_then(json::Json::as_str).unwrap_or("https://github.com/Wallsy19/scorpion-emu/releases/latest").to_string();
    let asset = v.get("assets")?.as_array()?.iter().find(|a| {
        a.get("name").and_then(json::Json::as_str).is_some_and(|n| n.to_ascii_lowercase().ends_with("setup.exe"))
    })?;
    let setup_url = asset.get("browser_download_url")?.as_str()?.to_string();
    let sha256 = asset
        .get("digest")
        .and_then(json::Json::as_str)
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| is_hex64(d))
        .map(str::to_ascii_lowercase)
        .or_else(|| sha_in_body(body));
    Some(Release { version: version_of(&tag), tag, setup_url, sha256, page, news: news(body) })
}

/// Just enough JSON for GitHub's answer (no crate for it is at hand offline).
mod json {
    pub enum Json {
        Null,
        /// true, false or a number (the answer's are never read).
        Scalar,
        Str(String),
        Arr(Vec<Json>),
        Obj(Vec<(String, Json)>),
    }

    impl Json {
        pub fn get(&self, key: &str) -> Option<&Json> {
            match self {
                Json::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }

        pub fn as_str(&self) -> Option<&str> {
            match self {
                Json::Str(s) => Some(s),
                _ => None,
            }
        }

        pub fn as_array(&self) -> Option<&[Json]> {
            match self {
                Json::Arr(a) => Some(a),
                _ => None,
            }
        }
    }

    pub fn parse(s: &str) -> Option<Json> {
        let mut p = Parser { b: s.as_bytes(), i: 0 };
        let v = p.value(0)?;
        p.ws();
        (p.i == p.b.len()).then_some(v)
    }

    struct Parser<'a> {
        b: &'a [u8],
        i: usize,
    }

    impl Parser<'_> {
        fn ws(&mut self) {
            while self.b.get(self.i).is_some_and(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r')) {
                self.i += 1;
            }
        }

        fn next(&mut self) -> Option<u8> {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            Some(c)
        }

        fn eat(&mut self, c: u8) -> Option<()> {
            (self.next()? == c).then_some(())
        }

        fn value(&mut self, depth: u32) -> Option<Json> {
            if depth > 64 {
                return None;
            }
            self.ws();
            match *self.b.get(self.i)? {
                b'{' => {
                    self.i += 1;
                    let mut m = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b'}') {
                        self.i += 1;
                        return Some(Json::Obj(m));
                    }
                    loop {
                        self.ws();
                        let k = self.string()?;
                        self.ws();
                        self.eat(b':')?;
                        let v = self.value(depth + 1)?;
                        m.push((k, v));
                        self.ws();
                        match self.next()? {
                            b',' => {}
                            b'}' => return Some(Json::Obj(m)),
                            _ => return None,
                        }
                    }
                }
                b'[' => {
                    self.i += 1;
                    let mut a = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b']') {
                        self.i += 1;
                        return Some(Json::Arr(a));
                    }
                    loop {
                        a.push(self.value(depth + 1)?);
                        self.ws();
                        match self.next()? {
                            b',' => {}
                            b']' => return Some(Json::Arr(a)),
                            _ => return None,
                        }
                    }
                }
                b'"' => self.string().map(Json::Str),
                b't' => self.word("true", Json::Scalar),
                b'f' => self.word("false", Json::Scalar),
                b'n' => self.word("null", Json::Null),
                _ => {
                    let start = self.i;
                    while self.b.get(self.i).is_some_and(|c| matches!(c, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')) {
                        self.i += 1;
                    }
                    std::str::from_utf8(&self.b[start..self.i]).ok()?.parse::<f64>().ok().map(|_| Json::Scalar)
                }
            }
        }

        fn word(&mut self, w: &str, v: Json) -> Option<Json> {
            self.b[self.i..].starts_with(w.as_bytes()).then(|| {
                self.i += w.len();
                v
            })
        }

        fn hex4(&mut self) -> Option<u32> {
            let h = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
            let v = u32::from_str_radix(h, 16).ok()?;
            self.i += 4;
            Some(v)
        }

        fn string(&mut self) -> Option<String> {
            self.eat(b'"')?;
            let mut out: Vec<u8> = Vec::new();
            loop {
                match self.next()? {
                    b'"' => return Some(String::from_utf8_lossy(&out).into_owned()),
                    b'\\' => {
                        let c = match self.next()? {
                            b'"' => '"',
                            b'\\' => '\\',
                            b'/' => '/',
                            b'b' => '\u{8}',
                            b'f' => '\u{c}',
                            b'n' => '\n',
                            b'r' => '\r',
                            b't' => '\t',
                            b'u' => {
                                let mut cp = self.hex4()?;
                                if (0xD800..0xDC00).contains(&cp) && self.b[self.i..].starts_with(b"\\u") {
                                    self.i += 2;
                                    let low = self.hex4()?;
                                    if (0xDC00..0xE000).contains(&low) {
                                        cp = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                                    }
                                }
                                char::from_u32(cp).unwrap_or('\u{fffd}')
                            }
                            _ => return None,
                        };
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                    }
                    c => out.push(c),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r####"{"url":"x","html_url":"https://github.com/Wallsy19/scorpion-emu/releases/tag/v0.1.1-wip","tag_name":"v0.1.1-wip",
      "assets":[{"name":"notes.txt","uploader":{"login":"a","id":1},"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111","browser_download_url":"https://e/notes.txt"},
                {"name":"Scorpion.AIO.Launcher.Setup.exe","uploader":{"login":"a"},"size":39436288,"digest":null,
                 "browser_download_url":"https://github.com/Wallsy19/scorpion-emu/releases/download/v0.1.1-wip/Scorpion.AIO.Launcher.Setup.exe"}],
      "body":"## Scorpion AIO Launcher 0.1.1\r\n\r\n### What\u2019s new\r\n\r\n- **White textures fixed**: ground draws right.\r\n- Updates in one click.\r\n\r\n### Known bugs\r\n- x\r\n\r\nSHA-256 of `Scorpion.AIO.Launcher.Setup.exe`:\r\n```\r\nABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789\r\n```"}"####;

    #[test]
    fn reads_a_release() {
        let r = parse_release(ANSWER).expect("parsed");
        assert_eq!(r.tag, "v0.1.1-wip");
        assert_eq!(r.version, "0.1.1");
        assert!(r.setup_url.ends_with("/Scorpion.AIO.Launcher.Setup.exe"));
        assert_eq!(r.sha256.as_deref(), Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"));
        assert_eq!(r.news, vec!["White textures fixed: ground draws right.".to_string(), "Updates in one click.".to_string()]);
    }

    #[test]
    fn the_asset_digest_wins_over_the_notes() {
        let a = ANSWER.replace(r#""digest":null"#, r#""digest":"sha256:2222222222222222222222222222222222222222222222222222222222222222""#);
        assert_eq!(parse_release(&a).unwrap().sha256.as_deref(), Some("2222222222222222222222222222222222222222222222222222222222222222"));
    }

    #[test]
    fn no_setup_no_release() {
        assert!(parse_release(&ANSWER.replace("Setup.exe", "Setup.zip")).is_none());
        assert!(parse_release("not json").is_none());
    }

    #[test]
    fn versions() {
        assert!(newer("v0.1.1-wip", "0.1.0"));
        assert!(newer("0.2", "0.1.9"));
        assert!(newer("1.0.0", "0.9.9"));
        assert!(!newer("v0.1.0-wip", "0.1.0"));
        assert!(!newer("0.1.0", "0.1.1"));
        assert!(!newer("garbage", "0.1.0"));
        assert_eq!(version_of("v0.1.1-wip"), "0.1.1");
    }
}
