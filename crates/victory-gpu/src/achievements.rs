//! Achievements kept on this PC: the game reports its achievements'
//! progress to the console's achievement service as it plays, in the body
//! of an update request, `{"action":"progressUpdate",...,"achievements":
//! [{"id":"7","percentComplete":100}]}`. Offline that request goes nowhere
//! (`victory_hle`'s XUser hands the body here when it is asked to sign it),
//! so the progress is kept here instead, per player, beside the game's saves
//! in the data directory: never in the repository, never sent anywhere. Each
//! player's list starts empty and fills as they play.
//!
//! The game sends only numbers and percentages; names live on the service.
//! A player may put a `names.tsv` (`id<TAB>name<TAB>description`) and a
//! `list.tsv` (`id<TAB>1` for a hidden achievement) in the same folder,
//! read again each time the list opens; lines starting with `#` are
//! skipped. Nothing of the game's is shipped.
//!
//! When a save loads, the game reports in a burst the progress it already
//! has: that burst is kept without the unlock notice, and with no date, as
//! it was unlocked before. The list and the notice are drawn by
//! `host::trophies`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The highest id kept: a title has tens of achievements.
const MAX_ID: u32 = 4096;
/// A body longer than this is not an achievement update.
const MAX_BODY: usize = 64 * 1024;
/// Reports closer together than this after the run's first one are the load's burst.
const BURST_GAP: Duration = Duration::from_secs(10);

/// One achievement's progress.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub percent: u8,
    /// Unix seconds of the unlock; 1 when it is not known, 0 while locked.
    pub unlocked_at: u64,
}

impl Entry {
    pub fn unlocked(&self) -> bool {
        self.unlocked_at != 0
    }
}

/// An achievement's name and what it asks for, from the player's own file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Name {
    name: String,
    description: String,
}

/// An achievement as the list and the notice show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Shown {
    pub id: u32,
    /// In the panel font's characters ([`shown`]).
    pub name: String,
    pub description: String,
    pub percent: u8,
    /// Unlocked, and on which day when that is known (`14 Dec 2026`).
    pub unlocked: Option<Option<String>>,
    /// Hidden and still locked: its name is not shown.
    pub secret: bool,
}

/// Every achievement there is to show, in the game's order (by number).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Overview {
    pub items: Vec<Shown>,
    pub unlocked: usize,
    /// The player has a names file.
    pub named: bool,
}

/// The progress and names of this player's achievements, and what is to be said.
#[derive(Default)]
struct Book {
    folder: Option<PathBuf>,
    entries: BTreeMap<u32, Entry>,
    names: BTreeMap<u32, Name>,
    hidden: BTreeSet<u32>,
    /// The last report, and whether the load's burst is over.
    last: Option<Instant>,
    burst_over: bool,
    /// Unlocks for the notice, oldest first.
    unlocked: VecDeque<u32>,
    /// Bumped on every change, for the list to be drawn again.
    generation: u64,
}

static BOOK: Mutex<Book> = Mutex::new(Book {
    folder: None,
    entries: BTreeMap::new(),
    names: BTreeMap::new(),
    hidden: BTreeSet::new(),
    last: None,
    burst_over: false,
    unlocked: VecDeque::new(),
    generation: 0,
});

fn book() -> std::sync::MutexGuard<'static, Book> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The (id, percent) pairs of a progress update's body; none for any other body.
fn parse_update(body: &[u8]) -> Vec<(u32, u32)> {
    if body.len() > MAX_BODY {
        return Vec::new();
    }
    let body = body.split(|&b| b == 0).next().unwrap_or_default();
    let Ok(text) = std::str::from_utf8(body) else { return Vec::new() };
    if !text.contains("\"progressUpdate\"") {
        return Vec::new();
    }
    let Some(list) = text.find("\"achievements\"").map(|at| &text[at..]) else { return Vec::new() };
    // Each achievement is a flat object: its "id" and "percentComplete", in either order.
    list.split('{')
        .skip(1)
        .filter_map(|object| {
            let object = object.split('}').next()?;
            let id = number_after(object, "\"id\"")?;
            let percent = number_after(object, "\"percentComplete\"")?;
            (1..=MAX_ID).contains(&id).then_some((id, percent.min(100)))
        })
        .collect()
}

/// The number after `key` in a flat object's text: `"key":12` or `"key": "12"`.
fn number_after(object: &str, key: &str) -> Option<u32> {
    let rest = object[object.find(key)? + key.len()..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"').unwrap_or(rest);
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    rest[..digits].parse().ok()
}

/// The progress file's lines: `id percent unlocked_unix_seconds`.
fn to_text(entries: &BTreeMap<u32, Entry>) -> String {
    let mut text = String::from("# achievement progress kept on this PC: id percent unlocked (unix seconds; 1: before; 0: locked)\n");
    for (id, e) in entries {
        text += &format!("{id} {} {}\n", e.percent, e.unlocked_at);
    }
    text
}

fn from_text(text: &str) -> BTreeMap<u32, Entry> {
    let mut entries = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let numbers: Vec<u64> = line.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        let (id, percent, at) = match numbers[..] {
            [id, percent, at] => (id, percent, at),
            [id, percent] => (id, percent, 0),
            _ => continue,
        };
        if !(1..=u64::from(MAX_ID)).contains(&id) {
            continue;
        }
        let percent = percent.min(100) as u8;
        let unlocked_at = if percent == 100 { at.max(1) } else { 0 };
        entries.insert(id as u32, Entry { percent, unlocked_at });
    }
    entries
}

/// The lines of a tab-separated file that start with an id: the id and the other fields.
fn rows(text: &str) -> impl Iterator<Item = (u32, Vec<&str>)> {
    text.lines().filter(|l| !l.trim_start().starts_with('#')).filter_map(|l| {
        let mut fields = l.split('\t').map(str::trim);
        let id = fields.next()?.parse::<u32>().ok().filter(|id| (1..=MAX_ID).contains(id))?;
        Some((id, fields.collect()))
    })
}

/// `names.tsv`: `id<TAB>name<TAB>description`.
fn names_from(text: &str) -> BTreeMap<u32, Name> {
    rows(text)
        .filter_map(|(id, fields)| {
            let name = fields.first().filter(|n| !n.is_empty())?;
            let description = fields.get(1).copied().unwrap_or_default();
            Some((id, Name { name: (*name).to_owned(), description: description.to_owned() }))
        })
        .collect()
}

/// `list.tsv`: `id<TAB>1` for a hidden achievement.
fn hidden_from(text: &str) -> BTreeSet<u32> {
    rows(text).filter(|(_, fields)| fields.first() == Some(&"1")).map(|(id, _)| id).collect()
}

/// Progress only goes up; true when it unlocks the achievement for the first time.
fn apply(entries: &mut BTreeMap<u32, Entry>, id: u32, percent: u32, now: u64) -> bool {
    let e = entries.entry(id).or_default();
    e.percent = e.percent.max(percent.min(100) as u8);
    if e.percent == 100 && e.unlocked_at == 0 {
        e.unlocked_at = now.max(1);
        return true;
    }
    false
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Written beside, then renamed over it: a crash never leaves half a file.
fn save(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

impl Book {
    /// The player's own names and hidden list, read again.
    fn read_names(&mut self) {
        let Some(folder) = self.folder.clone() else { return };
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).ok();
        let names = read("names.tsv").or_else(|| read("names.en.tsv")).map(|t| names_from(&t)).unwrap_or_default();
        let hidden = read("list.tsv").map(|t| hidden_from(&t)).unwrap_or_default();
        if (&names, &hidden) != (&self.names, &self.hidden) {
            (self.names, self.hidden) = (names, hidden);
            self.generation += 1;
        }
    }

    /// Achievement `id` as it is shown.
    fn shown(&self, id: u32) -> Shown {
        let e = self.entries.get(&id).copied().unwrap_or_default();
        let unlocked = match e.unlocked_at {
            0 => None,
            1 => Some(None),
            at => Some(Some(day(at))),
        };
        let secret = self.hidden.contains(&id) && unlocked.is_none();
        let (name, description) = match self.names.get(&id) {
            _ if secret => ("Secret achievement".to_owned(), "Keep playing to find out".to_owned()),
            Some(n) => (shown(&n.name), shown(&n.description)),
            None => (format!("Achievement {id}"), String::new()),
        };
        Shown { id, name, description, percent: e.percent, unlocked, secret }
    }
}

/// A request body the title asked to have signed for `url`: if it is an
/// achievement update, its progress is kept in `folder` (this player's,
/// beside their saves).
pub fn report(folder: &Path, url: &str, body: &[u8]) {
    if !url.contains("achievements.xboxlive.com") || !url.ends_with("/update") {
        return;
    }
    let updates = parse_update(body);
    if updates.is_empty() {
        return;
    }
    let mut book = book();
    if book.folder.as_deref() != Some(folder) {
        book.entries = std::fs::read_to_string(folder.join("progress.txt")).map(|t| from_text(&t)).unwrap_or_default();
        book.folder = Some(folder.to_owned());
        book.read_names();
        tracing::info!(
            folder = %folder.display(),
            kept = book.entries.len(),
            names = book.names.len(),
            "achievements: kept on this PC (F6 shows them)"
        );
    }
    let now = Instant::now();
    if book.last.is_some_and(|last| now - last >= BURST_GAP) {
        book.burst_over = true;
    }
    book.last = Some(now);
    let quiet = !book.burst_over;
    // The load's burst tells of unlocks from before: their date is not known.
    let at = if quiet { 1 } else { unix_now() };
    let mut changed = false;
    for (id, percent) in updates {
        let before = book.entries.get(&id).copied();
        let unlocked = apply(&mut book.entries, id, percent, at);
        if book.entries.get(&id).copied() != before {
            changed = true;
            tracing::info!(id, percent, unlocked, quiet, "achievement progress");
        }
        if unlocked && !quiet {
            book.unlocked.push_back(id);
        }
    }
    if changed {
        book.generation += 1;
        let text = to_text(&book.entries);
        if let Err(error) = save(&folder.join("progress.txt"), &text) {
            tracing::warn!(%error, "achievement progress not saved");
        }
    }
}

/// The player's names and hidden list read again (the list is opening).
pub(crate) fn refresh() {
    book().read_names();
}

/// The next unlock to announce.
pub(crate) fn take_unlocked() -> Option<Shown> {
    let mut book = book();
    let id = book.unlocked.pop_front()?;
    Some(book.shown(id))
}

/// Bumped on every change of the kept progress or names.
pub(crate) fn generation() -> u64 {
    book().generation
}

/// Every named achievement and any other with progress, in the game's order.
pub(crate) fn overview() -> Overview {
    let book = book();
    let ids: BTreeSet<u32> = book.names.keys().chain(book.entries.keys()).copied().collect();
    let items: Vec<Shown> = ids.into_iter().map(|id| book.shown(id)).collect();
    let unlocked = items.iter().filter(|s| s.unlocked.is_some()).count();
    Overview { items, unlocked, named: !book.names.is_empty() }
}

/// Text the panel font has: accents left off, curly quotes and long dashes
/// made plain, anything else a space.
pub(crate) fn shown(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'À'..='Å' => 'A',
            'à'..='å' => 'a',
            'Ç' => 'C',
            'ç' => 'c',
            'È'..='Ë' => 'E',
            'è'..='ë' => 'e',
            'Ì'..='Ï' => 'I',
            'ì'..='ï' => 'i',
            'Ñ' => 'N',
            'ñ' => 'n',
            'Ò'..='Ö' => 'O',
            'ò'..='ö' => 'o',
            'Ù'..='Ü' => 'U',
            'ù'..='ü' => 'u',
            '‘' | '’' | '`' => '\'',
            '“' | '”' => '"',
            '–' | '—' => '-',
            '…' => '.',
            c => c,
        })
        .map(|c| if c.is_ascii_alphanumeric() || " ./%-><*:_=()+,!?'\"&#$;".contains(c) { c } else { ' ' })
        .collect()
}

/// A unix time's day, `14 Dec 2026` (UTC).
fn day(unix: u64) -> String {
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = (unix / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{d} {} {y}", MONTHS[(m - 1) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_update_the_title_sends() {
        let body = br#"{"action":"progressUpdate","serviceConfigId":"x","titleId":1,"userId":"2","achievements":[{"id":"34","percentComplete":74}]}"#;
        assert_eq!(parse_update(body), vec![(34, 74)]);
        let two = br#"{"action":"progressUpdate","achievements":[{"id":"1","percentComplete":100},{"percentComplete": 3, "id": 50}]}"#;
        assert_eq!(parse_update(two), vec![(1, 100), (50, 3)]);
        assert_eq!(parse_update(b"{\"action\":\"progressUpdate\",\"achievements\":[{\"id\":\"2\",\"percentComplete\":250}]}\0junk"), vec![(2, 100)]);
    }

    #[test]
    fn other_bodies_are_not_updates() {
        assert!(parse_update(br#"{"id":"1","percentComplete":100}"#).is_empty());
        assert!(parse_update(br#"{"action":"other","achievements":[{"id":"1","percentComplete":100}]}"#).is_empty());
        assert!(parse_update(&[0xff, 0xfe]).is_empty());
        assert!(parse_update(br#"{"action":"progressUpdate","achievements":[{"id":"0","percentComplete":100},{"id":"x"}]}"#).is_empty());
    }

    #[test]
    fn progress_only_goes_up_and_unlocks_once() {
        let mut entries = BTreeMap::new();
        assert!(!apply(&mut entries, 34, 73, 5));
        assert!(!apply(&mut entries, 34, 10, 6));
        assert_eq!(entries[&34].percent, 73);
        assert!(apply(&mut entries, 50, 100, 7));
        assert!(!apply(&mut entries, 50, 100, 8));
        assert_eq!(entries[&50].unlocked_at, 7);
    }

    #[test]
    fn the_file_reads_back() {
        let mut entries = BTreeMap::new();
        apply(&mut entries, 3, 40, 1);
        apply(&mut entries, 9, 100, 1_765_000_000);
        assert_eq!(from_text(&to_text(&entries)), entries);
        let hand = "# a comment\n1 100\n13 27 0\nrubbish\n0 100 5\n";
        let read = from_text(hand);
        assert!(read[&1].unlocked());
        assert_eq!(read[&13], Entry { percent: 27, unlocked_at: 0 });
        assert!(!read.contains_key(&0));
    }

    #[test]
    fn names_and_secrets_come_from_the_players_own_files() {
        let names = names_from("# id\tname\tdescription\n1\tFirst\tdo a thing\n2\t\tnone\nx\tbad\n3\tOnly a name\n");
        assert_eq!(names.len(), 2);
        assert_eq!(names[&1], Name { name: "First".into(), description: "do a thing".into() });
        assert_eq!(names[&3].description, "");
        assert_eq!(hidden_from("# id\thidden\n1\t0\n2\t1\n"), BTreeSet::from([2]));
    }

    #[test]
    fn text_fits_the_font_and_days_read_well() {
        assert_eq!(shown("Tröpic’s ~1"), "Tropic's  1");
        assert_eq!(day(1_765_000_000), "6 Dec 2025");
        assert_eq!(day(0), "1 Jan 1970");
    }

    #[test]
    fn the_overview_is_in_the_games_order_with_secrets_kept() {
        let mut book = book();
        let saved = std::mem::take(&mut *book);
        book.entries = BTreeMap::from([(30, Entry { percent: 100, unlocked_at: 1 }), (2, Entry { percent: 40, unlocked_at: 0 })]);
        book.names = BTreeMap::from([(1, Name { name: "One".into(), description: "first".into() })]);
        book.hidden = BTreeSet::from([1, 30]);
        drop(book);
        let view = overview();
        *self::book() = saved;
        assert_eq!(view.items.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2, 30]);
        assert_eq!(view.unlocked, 1);
        assert!(view.named);
        assert!(view.items[0].secret && view.items[0].name == "Secret achievement");
        assert_eq!(view.items[1].name, "Achievement 2");
        assert_eq!(view.items[1].percent, 40);
        assert!(!view.items[2].secret, "unlocked, so no longer secret");
        assert_eq!(view.items[2].unlocked, Some(None));
    }
}
