//! The menu's pages, what is on them, and what a key does: a classic trainer-style list, one page at a time.

use std::path::PathBuf;

use crate::input::Key;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Main,
    Player,
    Vehicles,
    /// The vehicle the player is in: repair, flip, boost, invincible, power.
    CurrentVehicle,
    Weapons,
    World,
    Teleport,
    Settings,
    /// Natives being tried out, to see which does what.
    Lab,
    /// Weather types the game's scripts use whose names aren't known.
    MoreWeather,
    /// One vehicle class's list, by index into the class list.
    VehicleClass(usize),
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Main => "MAIN MENU",
            Page::Player => "PLAYER",
            Page::Vehicles => "VEHICLES",
            Page::CurrentVehicle => "CURRENT VEHICLE",
            Page::Weapons => "WEAPONS",
            Page::World => "WORLD",
            Page::Teleport => "TELEPORT",
            Page::Settings => "SETTINGS",
            Page::Lab => "NATIVES (TEST)",
            Page::MoreWeather => "MORE WEATHER",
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
    TeleportWaypoint,
    /// victory's switch: the game's cheat codes answer as unlocked.
    UnlockCheats,
    /// The game's native at this RVA, called once with the player and these slots.
    Native(u64, Vec<u64>),
    /// The same every second while on; when turned off, once with the second slots (if any).
    NativeToggle(u64, Vec<u64>, Option<Vec<u64>>),
    /// Calls once on activation and once on deactivation.
    NativeSwitch(u64, Vec<u64>, Vec<u64>),
    /// Several natives, each called once with the player and its slots, in order.
    Natives(Vec<(u64, Vec<u64>)>),
    /// Noon, sunny, clock paused: steady light for picture tests.
    Daylight,
    /// The clock's hour: Left/Right move it and set the clock, Enter sets it again.
    Hour,
    /// Raises the wanted level to the stars chosen with Left/Right.
    Wanted,
    /// Police ignore + no stars (several natives at once).
    NeverWanted,
    /// No reloading and the reserve never drops.
    InfiniteAmmo,
    RightSide,
    Size,
    /// Fewer people and cars: the next of [`DENSITIES`].
    Density,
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
const SET_CLOCK_TIME: u64 = 0x3cd69a0 | NO_PLAYER; // SET_CLOCK_TIME(hour, minute, second, network)
const PAUSE_CLOCK: u64 = 0x3cd53c0 | NO_PLAYER; // PAUSE_CLOCK(on, pause)
const SET_WEATHER_TYPE: u64 = 0x3e920d0 | NO_PLAYER; // SET_WEATHER_TYPE(hash, ...); flags are a best guess.
const CLEAR_WEATHER_TYPE_PERSIST: u64 = 0x3e83470 | NO_PLAYER; // CLEAR_WEATHER_TYPE_PERSIST()
const SET_ENTITY_HEALTH: u64 = 0x3c13be0; // SET_ENTITY_HEALTH(entity, health, killer, flags)
const SET_PED_CONFIG_FLAG: u64 = 0x4bd8670; // SET_PED_CONFIG_FLAG(ped, flag, on); flag 540: stamina never drains (Z-ROX)
const SET_PED_CAN_RAGDOLL: u64 = 0x4bd7ef0; // SET_PED_CAN_RAGDOLL(ped, can)
const SET_ENTITY_VISIBLE: u64 = 0x3c14f80; // SET_ENTITY_VISIBLE(entity, on); NativeDB: read back in game
const SET_EVERYONE_IGNORE_PLAYER: u64 = 0x3e90490; // SET_EVERYONE_IGNORE_PLAYER(ped, on)
const CLEAR_PED_BLOOD_DAMAGE: u64 = 0x4bc7ca0; // CLEAR_PED_BLOOD_DAMAGE(ped)
const CLEAR_PED_WETNESS: u64 = 0x4bc8650; // CLEAR_PED_WETNESS(ped)
/// SET_PED_CAN_BE_KNOCKED_OFF_VEHICLE(ped, state): 1 never, 0 the game's default (as in the
/// earlier game; not checked on this one).
const KNOCK_OFF_VEHICLE: u64 = 0x4bf8da0;
/// Weather type hashes the game's scripts pass (5 of the 14 named).
const SUNNY: u64 = 0x614a1f91;
/// The other 9, unnamed, with how many script call sites pass each (NativeDB trainer data).
const UNNAMED_WEATHER: [(u64, u32); 9] = [
    (0xcf3a0f21, 15),
    (0x57f53c65, 8),
    (0x6563ba05, 4),
    (0xf1444588, 4),
    (0x9033ff87, 3),
    (0xa0730cc0, 2),
    (0xe606165b, 2),
    (0x03653f47, 1),
    (0x5ebc0df0, 1),
];
const SET_WIND_SPEED: u64 = 0x3e921a0 | NO_PLAYER; // SET_WIND_SPEED(float)
/// SET_WEATHER_TYPE's slots after the hash (flags a best guess; the rows work in game).
fn weather(hash: u64) -> Vec<u64> {
    vec![hash, 1, 0, 1, u64::from(2.0f32.to_bits()), 0, 0]
}
/// Bit 62: one of victory's trainer actions (`crates/victory-hle/src/trainer.rs`, ported from
/// Z-ROX), which call the game's engine functions; the slots are the action's own.
const ENGINE: u64 = 1 << 62;
const GIVE_CASH: u64 = ENGINE | 1; // [amount], 1 to 10,000,000
const GIVE_ALL_WEAPONS: u64 = ENGINE | 2; // [ammo]
const CARRY: u64 = ENGINE | 3; // [on]
const NO_TRAFFIC: u64 = ENGINE | 4; // [on]
const PROOF: u64 = ENGINE | 0x100; // | damage kind, [on]
const VEHICLE_REPAIR: u64 = ENGINE | 5; // []
const VEHICLE_FLIP: u64 = ENGINE | 6; // []
const VEHICLE_BOOST: u64 = ENGINE | 7; // [m/s], up to 150
const VEHICLE_INVINCIBLE: u64 = ENGINE | 8; // [on]
const VEHICLE_POWER: u64 = ENGINE | 9; // [on]
const FAST_RUN: u64 = ENGINE | 10; // [on]
const SLOW_MOTION: u64 = ENGINE | 11; // [on]
const CLEAR_AREA: u64 = ENGINE | 12; // [radius m], up to 500
const SKIP_CUTSCENE: u64 = ENGINE | 13; // []
/// The density choices, percent, in the order Enter steps through them.
const DENSITIES: [u32; 4] = [100, 50, 25, 0];
/// `..._THIS_FRAME(f32 multiplier)` natives: each holds for one frame only, so a density below
/// 100% repeats them every millisecond the hook allows (the scripts call the hooked native in a
/// burst each frame, so that is once or a few times a frame, never a frame left out).
/// (NativeDB for this build: all but the first corroborated, the first inferred.)
const DENSITY_NATIVES: [u64; 5] = [
    0x4bd8960 | NO_PLAYER, // SET_PED_DENSITY_MULTIPLIER_THIS_FRAME
    0x4bdb5e0 | NO_PLAYER, // SET_SCENARIO_PED_DENSITY_MULTIPLIER_THIS_FRAME
    0x4a92990 | NO_PLAYER, // SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME
    0x4a90fd0 | NO_PLAYER, // SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME
    0x4a908c0 | NO_PLAYER, // SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME
];
const EVERY_FRAME_MS: u32 = 1;

/// What a density of `percent` asks for: the natives repeating with that multiplier (each repeat
/// replaces the one before for the same native), or at 100% their repeats stopped.
fn density_asks(percent: u32) -> Ask {
    let multiplier = u64::from((percent as f32 / 100.0).to_bits());
    Ask::Many(
        DENSITY_NATIVES
            .iter()
            .map(|&rva| if percent >= 100 { Ask::NativeStop(rva) } else { Ask::Native(rva, vec![multiplier], EVERY_FRAME_MS) })
            .collect(),
    )
}
const DAYLIGHT_NOTE: &str = "Noon, sunny, the clock stopped: steady light for picture tests. Freeze Time (World) starts the clock again.";
const ADD_CASH_NOTE: &str = "Adds it to your wallet the way picking up cash does; the HUD shows it a moment later.";

fn row(label: &str, note: &str, does: Does) -> Row {
    Row { label: label.to_owned(), note: note.to_owned(), does }
}

#[derive(serde::Deserialize)]
struct Vehicle {
    #[serde(alias = "modelName")]
    model: Option<String>,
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
    TeleportWaypoint,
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
    /// People and traffic density, percent: one of [`DENSITIES`] (100 is the game's own).
    pub density: u32,
    /// The hour the Hour row sets.
    pub hour: u32,
    /// The stars the Wanted Level row raises to, 1 to 5.
    pub wanted: u32,
    pub toast: Option<(String, std::time::Instant)>,
    vehicles: Vec<Row>,
    /// Class names in menu order, and per vehicle row its class index.
    classes: Vec<String>,
    vehicle_class: Vec<usize>,
    /// victory's cheat unlock as it stands; None with a victory.exe too old to have it.
    pub unlocked: Option<bool>,
    /// victory can call natives (Calls version 3 on).
    pub natives: bool,
    /// victory can run the waypoint sequence (Calls version 4 on).
    pub waypoint: bool,
    /// Natives repeating now, by RVA.
    pub repeating: Vec<u64>,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("VICTORY_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The vehicle classes in menu order: (the game's enum name without `VC_`, lowercase with
/// spaces; the name in the menu).
const CLASSES: [(&str, &str); 26] = [
    ("super", "Super"),
    ("sport", "Sports"),
    ("sport classic", "Sports Classics"),
    ("muscle", "Muscle"),
    ("coupe", "Coupes"),
    ("sedan", "Sedans"),
    ("compact", "Compacts"),
    ("suv", "SUVs"),
    ("off road", "Off-Road"),
    ("pickup", "Pickups"),
    ("van", "Vans"),
    ("motorcycle", "Motorcycles"),
    ("cycle", "Bicycles"),
    ("emergency", "Emergency"),
    ("service", "Service"),
    ("military", "Military"),
    ("commercial", "Commercial"),
    ("industrial", "Industrial"),
    ("industrial vehicle", "Industrial"),
    ("utility", "Utility and Trailers"),
    ("boat", "Boats"),
    ("plane", "Planes"),
    ("helicopter", "Helicopters"),
    ("rail", "Trains"),
    ("other", "Other"),
    // Rows of the list that are not vehicles at all.
    ("none", "Not Vehicles"),
];

/// A class's name in the menu and its place, from the game's enum name (VC_SPORT_CLASSIC ->
/// Sports Classics) or the menu's own name (Sports Classics); an unknown one keeps its name and
/// goes after the known ones, before Other.
fn class_name(vc: &str) -> (usize, String) {
    let n = vc.trim().to_lowercase().replace(['_', '-'], " ");
    let n = n.strip_prefix("vc ").unwrap_or(&n).trim();
    let other = CLASSES.len() - 2;
    if n.is_empty() {
        return (other * 2, CLASSES[other].1.into());
    }
    for (key, name) in CLASSES {
        if n == key || n.strip_suffix('s') == Some(key) || n == name.to_lowercase().replace('-', " ") {
            // Two enum names for one menu name share the first one's place.
            let first = CLASSES.iter().position(|c| c.1 == name).unwrap_or(other);
            return (first * 2, name.into());
        }
    }
    let mut c = n.chars();
    (other * 2 - 1, c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default())
}

/// Classes from `vehicles.json` (or `SCORPION_VEHICLES`), by lowercase model name and by 32-bit
/// model hash: only for rows of `vehicles.tsv` with no class column or an empty one.
fn json_classes(home: &std::path::Path) -> (std::collections::HashMap<String, String>, std::collections::HashMap<u32, String>) {
    let json_path = std::env::var_os("SCORPION_VEHICLES").map(PathBuf::from).unwrap_or_else(|| home.join("vehicles.json"));
    let list: Vec<Vehicle> = std::fs::read_to_string(json_path)
        .ok()
        .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();
    let (mut by_model, mut by_hash) = (std::collections::HashMap::new(), std::collections::HashMap::new());
    for v in list {
        let Some(class) = v.class else { continue };
        if let Some(model) = v.model {
            by_model.insert(model.to_ascii_lowercase(), class.clone());
        }
        if let Some(hash) = v.model_hash.as_deref().and_then(parse_hex) {
            by_hash.insert(hash as u32, class);
        }
    }
    (by_model, by_hash)
}

/// The vehicles as rows, their classes in menu order, and each row's class index.
///
/// `vehicles.tsv`: a header, then `model`, `mm3_lo64` (the spawner's key), `label`, `display`,
/// tab-separated; an optional column headed `class` gives the vehicle's class (VC_SUPER,
/// Sports, ...). A file without it still loads: its classes come from `vehicles.json`, or Other.
fn load_vehicles() -> (Vec<Row>, Vec<String>, Vec<usize>) {
    let Some(home) = home() else {
        return (vec![row("No vehicles.tsv", "Set VICTORY_HOME to the folder containing vehicles.tsv.", Does::Heading)], Vec::new(), vec![0]);
    };
    let Ok(contents) = std::fs::read_to_string(home.join("vehicles.tsv")) else {
        return (vec![row("No vehicles.tsv", "Put vehicles.tsv in the victory home folder.", Does::Heading)], Vec::new(), vec![0]);
    };
    let mut lines = contents.lines();
    let class_col = lines.next().and_then(|h| h.split('\t').position(|c| c.trim().eq_ignore_ascii_case("class")));
    let mut parsed: Vec<(Row, String, u64, Option<String>)> = lines
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let model = fields.first()?.trim();
            let key = parse_hex(fields.get(1)?.trim())?;
            fields.get(2)?;
            let display = fields.get(3).map_or("", |d| d.trim());
            if model.is_empty() {
                return None;
            }
            let class = class_col.and_then(|c| fields.get(c)).map(|c| c.trim()).filter(|c| !c.is_empty()).map(str::to_owned);
            let name = if display.is_empty() { model } else { display };
            let note = format!("Select to ask for {name}.");
            Some((Row { label: name.to_owned(), note, does: Does::Vehicle(format!("{key:016X}")) }, model.to_ascii_lowercase(), key, class))
        })
        .collect();
    if parsed.is_empty() {
        return (vec![row("No vehicles", "vehicles.tsv has no usable vehicle rows.", Does::Heading)], Vec::new(), vec![0]);
    }
    if parsed.iter().any(|p| p.3.is_none()) {
        let (by_model, by_hash) = json_classes(&home);
        for (_, model, key, class) in &mut parsed {
            if class.is_none() {
                *class = by_model.get(model).or_else(|| by_hash.get(&(*key as u32))).cloned();
            }
        }
    }
    let mut items: Vec<(Row, (usize, String))> = parsed.into_iter().map(|(r, _, _, c)| (r, class_name(c.as_deref().unwrap_or("")))).collect();
    items.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.label.to_lowercase().cmp(&b.0.label.to_lowercase())));
    let items: Vec<(Row, String)> = items.into_iter().map(|(r, (_, c))| (r, c)).collect();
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

fn parse_hex(value: &str) -> Option<u64> {
    let value = value.trim().trim_start_matches("0x").trim_start_matches("0X");
    u64::from_str_radix(value, 16).ok()
}

fn write_vehicle_ask(key: &str) -> std::io::Result<()> {
    let home = home().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "VICTORY_HOME is not set"))?;
    let target = home.join("vehicle-ask.txt");
    let temp = home.join("vehicle-ask.txt.tmp");
    std::fs::write(&temp, format!("0x{key}\n"))?;
    match std::fs::rename(&temp, &target) {
        Ok(()) => Ok(()),
        Err(e) if target.exists() => {
            std::fs::remove_file(&target)?;
            std::fs::rename(&temp, &target).map_err(|_| e)
        }
        Err(e) => { let _ = std::fs::remove_file(temp); Err(e) }
    }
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
            density: 100,
            hour: 12,
            wanted: 5,
            toast: None,
            vehicles: Vec::new(),
            classes: Vec::new(),
            vehicle_class: Vec::new(),
            unlocked: None,
            natives: false,
            waypoint: false,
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
                row("Daylight for Tests", DAYLIGHT_NOTE, Does::Daylight),
                row("Teleport to Waypoint", "Moves you to the active waypoint.", Does::TeleportWaypoint),
                row("Player", "God mode, wanted level, money.", Does::Open(Page::Player)),
                row("Vehicles", "Every vehicle, by class. Type letters to search them all.", Does::Open(Page::Vehicles)),
                row("Current Vehicle", "Repair, flip, boost and protect the vehicle you're in.", Does::Open(Page::CurrentVehicle)),
                row("Weapons", "Weapons and ammo.", Does::Open(Page::Weapons)),
                row("World", "Time of day, weather, traffic.", Does::Open(Page::World)),
                row("Teleport", "Go to the waypoint or a place.", Does::Open(Page::Teleport)),
                row("Natives (test)", "Natives being tried out: watch what each does and report it.", Does::Open(Page::Lab)),
                row("Settings", "Menu side and size.", Does::Open(Page::Settings)),
            ],
            Page::Player => vec![
                unlock,
                row("God Mode", "Nothing hurts you while on.", Does::NativeToggle(INVINCIBLE, vec![1], Some(vec![0]))),
                row("Heal", "Restores health to 200.", Does::Native(SET_ENTITY_HEALTH, vec![200, 0, 0, 0, 0])),
                row("Never Wanted", "Police ignore you and no stars, while on.", Does::NeverWanted),
                row("Clear Wanted Level", "Clears it once.", Does::Native(CLEAR_WANTED, vec![])),
                row(
                    &format!("Wanted Level: {} Star{}", self.wanted, if self.wanted == 1 { "" } else { "s" }),
                    "Left/Right pick 1 to 5 stars, Enter raises your wanted level to it. It never lowers it: Clear Wanted Level does.",
                    Does::Wanted,
                ),
                row("Add $10,000", ADD_CASH_NOTE, Does::Native(GIVE_CASH, vec![10_000])),
                row("Add $100,000", ADD_CASH_NOTE, Does::Native(GIVE_CASH, vec![100_000])),
                row("Add $1,000,000", ADD_CASH_NOTE, Does::Native(GIVE_CASH, vec![1_000_000])),
                row("Add $10,000,000", ADD_CASH_NOTE, Does::Native(GIVE_CASH, vec![10_000_000])),
                row("Infinite Stamina", "Sprint and swim without tiring, while on.", Does::NativeToggle(SET_PED_CONFIG_FLAG, vec![540, 1], Some(vec![540, 0]))),
                row("No Ragdoll", "You stay on your feet when hit, while on.", Does::NativeToggle(SET_PED_CAN_RAGDOLL, vec![0], Some(vec![1]))),
                row("Fast Run", "Sprint half again as fast, while on.", Does::NativeToggle(FAST_RUN, vec![1], Some(vec![0]))),
                row("Bulletproof", "Guns don't hurt you, while on.", Does::NativeToggle(PROOF | 4, vec![1], Some(vec![0]))),
                row("Fireproof", "Fire doesn't hurt you, while on.", Does::NativeToggle(PROOF | 8, vec![1], Some(vec![0]))),
                row("Explosion-proof", "Explosions don't hurt you, while on.", Does::NativeToggle(PROOF | 7, vec![1], Some(vec![0]))),
                row("No Fall Damage", "Falls don't hurt you, while on.", Does::NativeToggle(PROOF | 10, vec![1], Some(vec![0]))),
                row("Clean Up", "Washes off blood and dries you. New, not yet tried in game.", Does::Natives(vec![(CLEAR_PED_BLOOD_DAMAGE, vec![]), (CLEAR_PED_WETNESS, vec![])])),
                row("Invisible", "Hides your character, while on.", Does::NativeToggle(SET_ENTITY_VISIBLE, vec![0], Some(vec![1]))),
                row(
                    "Everyone Ignores You",
                    "People and police take no notice of you, while on. New, not yet tried in game.",
                    Does::NativeToggle(SET_EVERYONE_IGNORE_PLAYER, vec![1], Some(vec![0])),
                ),
            ],
            Page::Weapons => vec![
                row("Infinite Ammo", "No reloading, and your ammo never runs out, while on.", Does::InfiniteAmmo),
                // Weapon collections are NPC loadouts: on the player they only take weapons away
                // (2026-11-30). Weapons go into the inventory the way pickups add them (victory's
                // trainer actions, from Z-ROX).
                row("Give All Weapons", "Every weapon, 9999 rounds each; lifts the carry limits first. They appear within a moment.", Does::Native(GIVE_ALL_WEAPONS, vec![9999])),
                row("Unlimited Carry", "Carry any number of weapons of each kind, while on.", Does::NativeToggle(CARRY, vec![1], Some(vec![0]))),
                row("Weapon Spawner", "Pick any weapon. Coming: needs the weapons' names.", Does::Soon),
                row("Explosive Ammo", SOON, Does::Soon),
            ],
            Page::World => vec![
                row("Daylight for Tests", DAYLIGHT_NOTE, Does::Daylight),
                row(&format!("Hour: {:02}:00", self.hour), "Left/Right move the clock an hour and set it; Enter sets it again.", Does::Hour),
                row("Time: Morning (08:00)", "Sets the clock to 08:00.", Does::Native(SET_CLOCK_TIME, vec![8, 0, 0, 0])),
                row("Time: Noon (12:00)", "Sets the clock to 12:00.", Does::Native(SET_CLOCK_TIME, vec![12, 0, 0, 0])),
                row("Time: Evening (19:00)", "Sets the clock to 19:00.", Does::Native(SET_CLOCK_TIME, vec![19, 0, 0, 0])),
                row("Time: Night (00:00)", "Sets the clock to 00:00.", Does::Native(SET_CLOCK_TIME, vec![0, 0, 0, 0])),
                row("Freeze Time", "Pauses or resumes the clock.", Does::NativeSwitch(PAUSE_CLOCK, vec![1, 0], vec![0, 0])),
                row("Weather: Sunny", "Sets sunny weather.", Does::Native(SET_WEATHER_TYPE, weather(SUNNY))),
                row("Weather: Fog", "Sets foggy weather.", Does::Native(SET_WEATHER_TYPE, weather(0xd61bde01))),
                row("Weather: Overcast", "Sets overcast weather.", Does::Native(SET_WEATHER_TYPE, weather(0xbb898d2d))),
                row("Weather: Thunderstorm", "Sets thunderstorm weather.", Does::Native(SET_WEATHER_TYPE, weather(0x7c1c4a13))),
                row("Weather: Hurricane", "Sets hurricane weather.", Does::Native(SET_WEATHER_TYPE, weather(0x320d0951))),
                row("Weather: Clear Override", "Clears the persistent weather override.", Does::Native(CLEAR_WEATHER_TYPE_PERSIST, vec![])),
                row("More Weather (unnamed)", "Nine more weather types the game's scripts use, names unknown: try them and tell what each looks like.", Does::Open(Page::MoreWeather)),
                row(
                    "Wind: Calm",
                    "No wind, so trees and grass hold still for picture comparisons, while on; off lets the weather bring wind back. New, not yet tried in game.",
                    Does::NativeToggle(SET_WIND_SPEED, vec![u64::from(0.0f32.to_bits())], None),
                ),
                row("No Traffic", "No new traffic or parked cars, while on; cars already out drive on.", Does::NativeToggle(NO_TRAFFIC, vec![1], Some(vec![0]))),
                row("Slow Motion", "The game runs at 0.3 speed, while on (not while the game itself is slowing time).", Does::NativeToggle(SLOW_MOTION, vec![1], Some(vec![0]))),
                row("Clear Area", "Removes the traffic and people within 60 m, a few people at a time: repeat in a crowd.", Does::Native(CLEAR_AREA, vec![60])),
                row("Skip Cutscene", "Skips the cutscene playing, as holding the skip button does, once the game allows it.", Does::Native(SKIP_CUTSCENE, vec![])),
                row(
                    &format!("Density: {}%", self.density),
                    "Fewer people and cars, for speed. Enter or Left/Right: 100% (the game's own), 50%, 25% or none.",
                    Does::Density,
                ),
            ],
            Page::CurrentVehicle => vec![
                row("Repair & Clean", "Fixes and cleans the vehicle you're in; it shows on the next frame.", Does::Native(VEHICLE_REPAIR, vec![])),
                row("Flip Upright", "Puts the vehicle you're in back on its wheels.", Does::Native(VEHICLE_FLIP, vec![])),
                row("Boost", "Shoots the vehicle you're in forward at about 180 km/h.", Does::Native(VEHICLE_BOOST, vec![50])),
                row(
                    "Invincible Vehicle",
                    "The vehicle you're in takes no damage and its tyres and wheels hold, while on.",
                    Does::NativeToggle(VEHICLE_INVINCIBLE, vec![1], Some(vec![0])),
                ),
                row("More Power", "Half again the top speed and pull of the vehicle you're in, while on.", Does::NativeToggle(VEHICLE_POWER, vec![1], Some(vec![0]))),
                row(
                    "Stay On Bike",
                    "Crashes don't throw you off a bike or out of a vehicle, while on. New, not yet tried in game.",
                    Does::NativeToggle(KNOCK_OFF_VEHICLE, vec![1], Some(vec![0])),
                ),
            ],
            Page::Teleport => vec![row("To Waypoint", "Moves you to the active waypoint.", Does::TeleportWaypoint), row("To Safehouse", SOON, Does::Soon)],
            Page::MoreWeather => UNNAMED_WEATHER
                .iter()
                .enumerate()
                .map(|(i, &(hash, uses))| Row {
                    label: format!("Weather {}: {hash:08X}", i + 1),
                    note: format!(
                        "The game's scripts set this weather in {uses} place{}; its name isn't known. Sunny or Clear Override (World) bring the usual weather back.",
                        if uses == 1 { "" } else { "s" }
                    ),
                    does: Does::Native(SET_WEATHER_TYPE, weather(hash)),
                })
                .collect(),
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

    /// Moves the density `dir` choices along (wrapping) and asks for it.
    fn step_density(&mut self, dir: isize) -> Option<Ask> {
        if !self.natives {
            self.say("Needs a newer victory.exe");
            return None;
        }
        let at = DENSITIES.iter().position(|&d| d == self.density).unwrap_or(0) as isize;
        self.density = DENSITIES[(at + dir).rem_euclid(DENSITIES.len() as isize) as usize];
        self.say(format!("Density: {}%", self.density));
        Some(density_asks(self.density))
    }

    /// Sets the clock to [`Self::hour`] o'clock.
    fn set_hour(&mut self) -> Option<Ask> {
        if !self.natives {
            self.say("Needs a newer victory.exe");
            return None;
        }
        self.say(format!("Clock set to {:02}:00", self.hour));
        Some(Ask::Native(SET_CLOCK_TIME, vec![u64::from(self.hour), 0, 0, 0], 0))
    }

    /// The page's title; a vehicle class's page has the class's name.
    pub fn title(&self) -> String {
        match self.page {
            Page::VehicleClass(i) => self.classes.get(i).map_or("VEHICLES".into(), |c| c.to_uppercase()),
            p => p.title().into(),
        }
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
                } else if matches!(rows.get(self.at).map(|r| &r.does), Some(Does::Density)) {
                    return self.step_density(dir);
                } else if matches!(rows.get(self.at).map(|r| &r.does), Some(Does::Hour)) {
                    self.hour = (self.hour as isize + dir).rem_euclid(24) as u32;
                    return self.set_hour();
                } else if matches!(rows.get(self.at).map(|r| &r.does), Some(Does::Wanted)) {
                    self.wanted = (self.wanted as isize + dir).clamp(1, 5) as u32;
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
                        match write_vehicle_ask(&hash) {
                            Ok(()) => self.say(format!("Spawn asked: {} (needs VICTORY_SCRIPT_VEHICLE=1)", r.label)),
                            Err(e) => self.say(format!("Could not write vehicle ask: {e}")),
                        }
                    }
                    Does::Soon => self.say("Coming soon"),
                    Does::TeleportWaypoint => {
                        if self.waypoint {
                            self.say("Teleporting to waypoint");
                            return Some(Ask::TeleportWaypoint);
                        }
                        self.say("Needs a newer victory.exe");
                    }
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
                    Does::NativeSwitch(rva, on, off) => {
                        if !self.natives {
                            self.say("Needs a newer victory.exe");
                        } else if let Some(i) = self.repeating.iter().position(|&x| x == rva) {
                            self.repeating.remove(i);
                            self.say(format!("{}: off", r.label));
                            return Some(Ask::Native(rva, off, 0));
                        } else {
                            self.repeating.push(rva);
                            self.say(format!("{}: on", r.label));
                            return Some(Ask::Native(rva, on, 0));
                        }
                    }
                    Does::Natives(calls) => {
                        if !self.natives {
                            self.say("Needs a newer victory.exe");
                        } else {
                            self.say(format!("Called: {}", r.label));
                            return Some(Ask::Many(calls.into_iter().map(|(rva, extra)| Ask::Native(rva, extra, 0)).collect()));
                        }
                    }
                    Does::Daylight => {
                        if !self.natives {
                            self.say("Needs a newer victory.exe");
                        } else {
                            // Freeze Time's row shows the clock as stopped, and turns it back on.
                            if !self.repeating.contains(&PAUSE_CLOCK) {
                                self.repeating.push(PAUSE_CLOCK);
                            }
                            self.hour = 12;
                            self.say("Daylight: noon, sunny, clock stopped");
                            return Some(Ask::Many(vec![
                                Ask::Native(SET_CLOCK_TIME, vec![12, 0, 0, 0], 0),
                                Ask::Native(PAUSE_CLOCK, vec![1, 0], 0),
                                Ask::Native(SET_WEATHER_TYPE, weather(SUNNY), 0),
                            ]));
                        }
                    }
                    Does::Hour => return self.set_hour(),
                    Does::Wanted => {
                        if !self.natives {
                            self.say("Needs a newer victory.exe");
                        } else {
                            self.say(format!("Wanted level raised to {}", self.wanted));
                            return Some(Ask::Native(SET_WANTED, vec![u64::from(self.wanted)], 0));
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
                    Does::Density => return self.step_density(1),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_names_and_order() {
        assert_eq!(class_name("VC_SPORT_CLASSIC").1, "Sports Classics");
        assert_eq!(class_name("Sports Classics"), class_name("VC_SPORT_CLASSIC"));
        assert_eq!(class_name("SUVs"), class_name("VC_SUV"));
        assert_eq!(class_name("off-road").1, "Off-Road");
        assert_eq!(class_name("VC_INDUSTRIAL_VEHICLE"), class_name("VC_INDUSTRIAL"));
        assert_eq!(class_name("").1, "Other");
        assert!(class_name("VC_SUPER") < class_name("VC_BOAT"));
        let blimp = class_name("VC_BLIMP");
        assert_eq!(blimp.1, "Blimp");
        assert!(class_name("VC_RAIL") < blimp && blimp < class_name("") && class_name("") < class_name("none"));
    }

    #[test]
    fn tsv_with_and_without_a_class_column() {
        let dir = std::env::temp_dir().join(format!("scorpion-menu-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("VICTORY_HOME", &dir);
        std::env::set_var("SCORPION_VEHICLES", dir.join("none.json"));
        let tsv = dir.join("vehicles.tsv");
        std::fs::write(&tsv, "model\tmm3_lo64\tlabel\tdisplay\tclass\nb\t0x2\tL\tBoat B\tVC_BOAT\na\t0x1\tL\tCar A\tSuper\nc\t0x3\tL\t\t\n").unwrap();
        let (rows, classes, of) = load_vehicles();
        assert_eq!(classes, ["Super", "Boats", "Other"]);
        assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Car A", "Boat B", "c"]);
        assert_eq!(of, [0, 1, 2]);
        std::fs::write(&tsv, "model\tmm3_lo64\tlabel\tdisplay\nb\t0x2\tL\tBoat B\na\t0x1\tL\tCar A\n").unwrap();
        let (rows, classes, _) = load_vehicles();
        assert_eq!(classes, ["Other"]);
        assert_eq!(rows.len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
