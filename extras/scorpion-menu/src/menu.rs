//! The menu's pages, what is on them, and what a key does: a classic trainer-style list, one page at a time.

use std::path::PathBuf;

use crate::input::Key;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Main,
    Player,
    Vehicles,
    Weapons,
    World,
    Teleport,
    Settings,
    /// Natives being tried out, to see which does what.
    Lab,
    /// One vehicle class's list, by index into the class list.
    VehicleClass(usize),
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Main => "MAIN MENU",
            Page::Player => "PLAYER",
            Page::Vehicles => "VEHICLES",
            Page::Weapons => "WEAPONS",
            Page::World => "WORLD",
            Page::Teleport => "TELEPORT",
            Page::Settings => "SETTINGS",
            Page::Lab => "NATIVES (TEST)",
            Page::VehicleClass(_) => "VEHICLES",
        }
    }
}

/// What a row does.
#[derive(Clone, Debug)]
pub enum Does {
    Open(Page),
    Vehicle(String),
    /// Needs the game's own functions, not found yet.
    Soon,
    /// victory's switch: the game's cheat codes answer as unlocked.
    UnlockCheats,
    /// The game's native at this RVA, called once with the player and these slots.
    Native(u64, Vec<u64>),
    /// The same every second while on; when turned off, once with the second slots (if any).
    NativeToggle(u64, Vec<u64>, Option<Vec<u64>>),
    /// Police ignore + no stars (several natives at once).
    NeverWanted,
    /// No reloading and the reserve never drops.
    InfiniteAmmo,
    RightSide,
    Size,
    /// A heading: not selectable.
    Heading,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub label: String,
    pub note: String,
    pub does: Does,
}

/// Natives of the build this menu was made for (RVAs; the image is at 0x140000000).
/// (Names from the community NativeDB for this build, checked in game where marked.)
const CLEAR_WANTED: u64 = 0x3e83400; // CLEAR_PLAYER_WANTED_LEVEL
const SET_WANTED: u64 = 0x3e91db0; // VI_RAISE_PLAYER_WANTED_LEVEL (seen working: 5 stars)
const INVINCIBLE: u64 = 0x3c14370; // SET_ENTITY_INVINCIBLE(entity, on)
const POLICE_IGNORE: u64 = 0x3e90ff0; // SET_POLICE_IGNORE_PLAYER(player, on)
/// Bit 63: a native that takes no player.
const NO_PLAYER: u64 = 1 << 63;
const MAX_WANTED: u64 = 0x3e90b70 | NO_PLAYER; // SET_MAX_WANTED_LEVEL(n)
const INFINITE_CLIP: u64 = 0x4a90c30; // SET_PED_INFINITE_AMMO_CLIP(ped, on)
const INFINITE_AMMO: u64 = 0x4a90bd0; // (unnamed) what the game's own Infinite Ammo cheat calls with (ped, on)

fn row(label: &str, note: &str, does: Does) -> Row {
    Row { label: label.to_owned(), note: note.to_owned(), does }
}

#[derive(serde::Deserialize)]
struct Vehicle {
    #[serde(rename = "modelHash")]
    model_hash: Option<String>,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    make: Option<String>,
    /// The game's vehicle class (VC_SPORT ...), when the list has it.
    class: Option<String>,
}

/// What the DLL asks victory for, after a key.
pub enum Ask {
    Log(String),
    UnlockCheats(bool),
    Native(u64, Vec<u64>, u32),
    NativeStop(u64),
    Many(Vec<Ask>),
}

pub struct Menu {
    pub open: bool,
    pub page: Page,
    /// The selected row on each page left behind, to come back to.
    stack: Vec<(Page, usize)>,
    pub at: usize,
    pub search: String,
    pub right_side: bool,
    /// Percent.
    pub size: u32,
    pub toast: Option<(String, std::time::Instant)>,
    vehicles: Vec<Row>,
    /// Class names in menu order, and per vehicle row its class index.
    classes: Vec<String>,
    vehicle_class: Vec<usize>,
    /// victory's cheat unlock as it stands; None with a victory.exe too old to have it.
    pub unlocked: Option<bool>,
    /// victory can call natives (Calls version 3 on).
    pub natives: bool,
    /// Natives repeating now, by RVA.
    pub repeating: Vec<u64>,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("VICTORY_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// A class's name in the menu, from the game's enum name (VC_SPORT_CLASSIC -> Sports Classics).
fn class_name(vc: &str) -> String {
    let n = vc.trim_start_matches("VC_").replace('_', " ").to_lowercase();
    match n.as_str() {
        "sport" => "Sports".into(),
        "sport classic" => "Sports Classics".into(),
        "suv" => "SUVs".into(),
        "off road" => "Off-Road".into(),
        "utility" => "Utility and Trailers".into(),
        "motorcycle" => "Motorcycles".into(),
        "cycle" => "Bicycles".into(),
        "boat" => "Boats".into(),
        "plane" => "Planes".into(),
        "helicopter" => "Helicopters".into(),
        "rail" => "Trains".into(),
        _ => {
            let mut c = n.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_else(|| "Other".into())
        }
    }
}

/// The vehicles as rows, their classes in menu order, and each row's class index.
fn load_vehicles() -> (Vec<Row>, Vec<String>, Vec<usize>) {
    let path = std::env::var_os("SCORPION_VEHICLES").map(PathBuf::from).or_else(|| home().map(|h| h.join("vehicles.json")));
    let parsed: Option<Vec<Vehicle>> =
        path.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok());
    let Some(list) = parsed else {
        return (vec![row("No vehicles.json", "Put vehicles.json in the victory home folder.", Does::Heading)], Vec::new(), vec![0]);
    };
    let mut items: Vec<(Row, String)> = list
        .into_iter()
        .filter_map(|v| {
            let hash = v.model_hash.filter(|h| !h.trim_start_matches('0').is_empty())?;
            let name = v.display_name.unwrap_or_else(|| format!("0x{hash}"));
            let make = v.make.unwrap_or_default();
            let label = if make.is_empty() { name } else { format!("{make} {name}") };
            let class = v.class.as_deref().map(class_name).unwrap_or_else(|| "All Vehicles".into());
            let note = format!("Model 0x{hash}. Spawning needs the game's create-vehicle function: not wired yet.");
            Some((Row { label, note, does: Does::Vehicle(hash) }, class))
        })
        .collect();
    items.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.label.to_lowercase().cmp(&b.0.label.to_lowercase())));
    let (mut classes, mut of, mut rows) = (Vec::<String>::new(), Vec::new(), Vec::new());
    for (r, c) in items {
        let i = match classes.iter().position(|x| *x == c) {
            Some(i) => i,
            None => {
                classes.push(c);
                classes.len() - 1
            }
        };
        of.push(i);
        rows.push(r);
    }
    (rows, classes, of)
}

impl Menu {
    pub fn new() -> Self {
        Self {
            open: false,
            page: Page::Main,
            stack: Vec::new(),
            at: 0,
            search: String::new(),
            right_side: false,
            size: 100,
            toast: None,
            vehicles: Vec::new(),
            classes: Vec::new(),
            vehicle_class: Vec::new(),
            unlocked: None,
            natives: false,
            repeating: Vec::new(),
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        const SOON: &str = "Coming: needs the game's own function found first.";
        let unlock = row(
            "Unlock All Cheats",
            "Every cheat code works without its unlock. Nothing is written to your save; the game turns saving off while a cheat is on.",
            Does::UnlockCheats,
        );
        match self.page {
            Page::Main => vec![
                row("Player", "God mode, wanted level, money.", Does::Open(Page::Player)),
                row("Vehicles", "Every vehicle by make and name. Type letters to search.", Does::Open(Page::Vehicles)),
                row("Weapons", "Weapons and ammo.", Does::Open(Page::Weapons)),
                row("World", "Time of day and weather.", Does::Open(Page::World)),
                row("Teleport", "Go to the waypoint or a place.", Does::Open(Page::Teleport)),
                row("Natives (test)", "Natives being tried out: watch what each does and report it.", Does::Open(Page::Lab)),
                row("Settings", "Menu side and size.", Does::Open(Page::Settings)),
            ],
            Page::Player => vec![
                unlock,
                row("God Mode", "Nothing hurts you while on.", Does::NativeToggle(INVINCIBLE, vec![1], Some(vec![0]))),
                row("Never Wanted", "Police ignore you and no stars, while on.", Does::NeverWanted),
                row("Clear Wanted Level", "Clears it once.", Does::Native(CLEAR_WANTED, vec![])),
                row("Wanted Level: 5 Stars", "Sets 5 stars (a test that natives work).", Does::Native(SET_WANTED, vec![5])),
                row("Set Money", SOON, Does::Soon),
            ],
            Page::Weapons => vec![
                row("Infinite Ammo", "No reloading, and your ammo never runs out, while on.", Does::InfiniteAmmo),
                row("Weapon Spawner", "Pick any weapon. Coming: needs the game's give-weapon function.", Does::Soon),
                row("Explosive Ammo", SOON, Does::Soon),
            ],
            Page::World => vec![row("Time of Day", SOON, Does::Soon), row("Weather", SOON, Does::Soon), row("Freeze Time", SOON, Does::Soon)],
            Page::Teleport => vec![row("To Waypoint", SOON, Does::Soon), row("To Safehouse", SOON, Does::Soon)],
            Page::Lab => vec![row(
                "Live tests",
                "Natives are tried from native-ask.txt in the victory home folder now; nothing to pick here.",
                Does::Heading,
            )],
            Page::Vehicles if self.search.is_empty() && self.classes.len() > 1 => self
                .classes
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let n = self.vehicle_class.iter().filter(|&&k| k == i).count();
                    Row { label: c.clone(), note: format!("{n} vehicles. Type letters to search every class."), does: Does::Open(Page::VehicleClass(i)) }
                })
                .collect(),
            Page::Vehicles | Page::VehicleClass(_) => {
                let q = self.search.to_lowercase();
                let class = if let Page::VehicleClass(i) = self.page { Some(i) } else { None };
                let found: Vec<Row> = self
                    .vehicles
                    .iter()
                    .zip(&self.vehicle_class)
                    .filter(|(r, k)| class.is_none_or(|c| c == **k) && (q.is_empty() || r.label.to_lowercase().contains(&q)))
                    .map(|(r, _)| r.clone())
                    .collect();
                if found.is_empty() { vec![row("No match", "Backspace removes a letter.", Does::Heading)] } else { found }
            }
            Page::Settings => vec![
                row(if self.right_side { "Menu Side: Right" } else { "Menu Side: Left" }, "Enter switches the side.", Does::RightSide),
                row(&format!("Menu Size: {}%", self.size), "Left and Right change the size.", Does::Size),
            ],
        }
    }

    fn selectable(rows: &[Row], i: usize) -> bool {
        rows.get(i).is_some_and(|r| !matches!(r.does, Does::Heading))
    }

    fn settle(&mut self, rows: &[Row], dir: isize) {
        if rows.is_empty() {
            self.at = 0;
            return;
        }
        self.at = self.at.min(rows.len() - 1);
        for _ in 0..rows.len() {
            if Self::selectable(rows, self.at) {
                return;
            }
            self.at = (self.at as isize + dir).rem_euclid(rows.len() as isize) as usize;
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), std::time::Instant::now()));
    }

    /// One key; what to ask victory for, if anything.
    pub fn key(&mut self, key: Key) -> Option<Ask> {
        if key == Key::Toggle {
            self.open = !self.open;
            if self.open {
                (self.vehicles, self.classes, self.vehicle_class) = load_vehicles();
                let rows = self.rows();
                self.settle(&rows, 1);
            }
            return None;
        }
        if !self.open {
            return None;
        }
        let rows = self.rows();
        match key {
            Key::Up | Key::Down => {
                let dir = if key == Key::Up { -1 } else { 1 };
                if !rows.is_empty() {
                    self.at = (self.at as isize + dir).rem_euclid(rows.len() as isize) as usize;
                    self.settle(&rows, dir);
                }
            }
            Key::Left | Key::Right => {
                let dir: isize = if key == Key::Left { -1 } else { 1 };
                if matches!(rows.get(self.at).map(|r| &r.does), Some(Does::Size)) {
                    self.size = (self.size as isize + dir * 10).clamp(70, 160) as u32;
                } else if !rows.is_empty() {
                    // A page of ten at a time in long lists.
                    self.at = (self.at as isize + dir * 10).clamp(0, rows.len() as isize - 1) as usize;
                    self.settle(&rows, dir);
                }
            }
            Key::Enter => {
                let Some(r) = rows.get(self.at).cloned() else { return None };
                match r.does {
                    Does::Open(page) => {
                        self.stack.push((self.page, self.at));
                        self.page = page;
                        self.at = 0;
                        self.search.clear();
                        let rows = self.rows();
                        self.settle(&rows, 1);
                    }
                    Does::Vehicle(hash) => {
                        self.say("Spawning is not wired yet");
                        return Some(Ask::Log(format!("vehicle picked: {} (0x{hash})", r.label)));
                    }
                    Does::Soon => self.say("Coming soon"),
                    Does::Native(rva, extra) => {
                        if !self.natives {
                            self.say("Needs a newer victory.exe");
                        } else {
                            self.say(format!("Called: {}", r.label));
                            return Some(Ask::Native(rva, extra, 0));
                        }
                    }
                    Does::NativeToggle(rva, on, off) => {
                        if !self.natives {
                            self.say("Needs a newer victory.exe");
                        } else if let Some(i) = self.repeating.iter().position(|&x| x == rva) {
                            self.repeating.remove(i);
                            self.say(format!("{}: off", r.label));
                            return Some(match off {
                                Some(off) => Ask::Native(rva, off, u32::MAX),
                                None => Ask::NativeStop(rva),
                            });
                        } else {
                            self.repeating.push(rva);
                            self.say(format!("{}: on", r.label));
                            return Some(Ask::Native(rva, on, 1000));
                        }
                    }
                    Does::InfiniteAmmo => {
                        if !self.natives {
                            self.say("Needs a newer victory.exe");
                        } else if let Some(i) = self.repeating.iter().position(|&x| x == INFINITE_CLIP) {
                            self.repeating.remove(i);
                            self.say("Infinite Ammo: off");
                            return Some(Ask::Many(vec![Ask::Native(INFINITE_CLIP, vec![0], u32::MAX), Ask::Native(INFINITE_AMMO, vec![0], u32::MAX)]));
                        } else {
                            self.repeating.push(INFINITE_CLIP);
                            self.say("Infinite Ammo: on");
                            return Some(Ask::Many(vec![Ask::Native(INFINITE_CLIP, vec![1], 1000), Ask::Native(INFINITE_AMMO, vec![1], 1000)]));
                        }
                    }
                    Does::NeverWanted => {
                        if !self.natives {
                            self.say("Needs a newer victory.exe");
                        } else if let Some(i) = self.repeating.iter().position(|&x| x == POLICE_IGNORE) {
                            self.repeating.remove(i);
                            self.say("Never Wanted: off");
                            return Some(Ask::Many(vec![
                                Ask::Native(POLICE_IGNORE, vec![0], u32::MAX),
                                Ask::NativeStop(CLEAR_WANTED),
                                Ask::Native(MAX_WANTED, vec![6], 0),
                            ]));
                        } else {
                            self.repeating.push(POLICE_IGNORE);
                            self.say("Never Wanted: on");
                            return Some(Ask::Many(vec![
                                Ask::Native(MAX_WANTED, vec![0], 0),
                                Ask::Native(POLICE_IGNORE, vec![1], 1000),
                                Ask::Native(CLEAR_WANTED, vec![], 1000),
                            ]));
                        }
                    }
                    Does::UnlockCheats => match self.unlocked {
                        Some(on) => {
                            self.unlocked = Some(!on);
                            self.say(if on { "Cheats: as the save has them" } else { "Cheats: all unlocked" });
                            return Some(Ask::UnlockCheats(!on));
                        }
                        None => self.say("Needs a newer victory.exe"),
                    },
                    Does::RightSide => self.right_side = !self.right_side,
                    Does::Size | Does::Heading => {}
                }
            }
            Key::Back => {
                if matches!(self.page, Page::Vehicles | Page::VehicleClass(_)) && !self.search.is_empty() {
                    self.search.pop();
                    self.at = 0;
                    let rows = self.rows();
                    self.settle(&rows, 1);
                } else if let Some((page, at)) = self.stack.pop() {
                    self.page = page;
                    self.at = at;
                    self.search.clear();
                } else {
                    self.open = false;
                }
            }
            Key::Char(c) => {
                if matches!(self.page, Page::Vehicles | Page::VehicleClass(_)) {
                    self.search.push(c.to_ascii_lowercase());
                    self.at = 0;
                    let rows = self.rows();
                    self.settle(&rows, 1);
                }
            }
            Key::Toggle => {}
        }
        None
    }
}
