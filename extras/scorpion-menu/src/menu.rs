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
    /// The clothing changer: loading the list, taking off, and the list's groups.
    Clothing,
    /// One group of `clothing.tsv` (the outfits, or one category of items), by index.
    ClothingGroup(usize),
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
            Page::Clothing | Page::ClothingGroup(_) => "CLOTHING",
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
    /// Calls once on activation and once on deactivation.
    NativeSwitch(u64, Vec<u64>, Vec<u64>),
    /// Several natives, each called once with the player and its slots, in order.
    Natives(Vec<(u64, Vec<u64>)>),
    /// A `..._THIS_FRAME` native repeated every frame while on; stopped when turned off.
    NativeEachFrame(u64, Vec<u64>),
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
    /// One of the [`DENSITY_NATIVES`] alone (its index): the next of [`DENSITIES`].
    Population(usize),
    /// A heading: not selectable.
    Heading,
    /// Puts on an outfit (true) or item of `clothing.tsv`, by hash.
    Wear(u32, bool),
    /// Takes off what [`Does::Wear`] last put on.
    TakeOff,
    /// Sets the game's clock to this PC's own time.
    PcTime,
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
/// Bit 61: the native takes the vehicle the player is using in the player's place; not called on foot.
const VEHICLE: u64 = 1 << 61;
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
const ADD_TO_CLOCK_TIME: u64 = 0x3ccd6d0 | NO_PLAYER; // ADD_TO_CLOCK_TIME(hours, minutes, seconds), corroborated
const RANDOM_COPS: u64 = 0x4bd5f60 | NO_PLAYER; // SET_CREATE_RANDOM_COPS(on), corroborated
const RANDOM_TRAINS: u64 = 0x4a90f80 | NO_PLAYER; // SET_RANDOM_TRAINS(on), corroborated
const RANDOM_BOATS: u64 = 0x4a90f30 | NO_PLAYER; // SET_RANDOM_BOATS(on), corroborated
// Rows ported from the scripthook-vi trainer by modpapi (GPL-3.0); natives and RVAs from its
// NativeDB for this build (CC BY 4.0). Corroborated unless marked; the arguments are the trainer's.
const SET_ENTITY_CAN_BE_DAMAGED: u64 = 0x3c13310; // (entity, on)
const SET_ENTITY_PROOFS: u64 = 0x3c14ac0; // (entity, bits, special); which bit is which is not known
const FREEZE_ENTITY_POSITION: u64 = 0x3c08a00; // (entity, on)
const SET_PED_GRAVITY: u64 = 0x4bd8f40; // (ped, on)
const SET_ENTITY_COLLISION: u64 = 0x3c134d0; // (entity, on, b, keep physics); the trainer read it back in game
const SET_ENTITY_HAS_GRAVITY: u64 = 0x3c13b20; // (entity, on)
const STOP_ENTITY_FIRE: u64 = 0x3c17470; // (entity, b, b)
const SET_PED_MAX_TIME_UNDERWATER: u64 = 0x4bd9a50; // (ped, f32 seconds)
const SET_PED_MAX_TIME_IN_WATER: u64 = 0x4bd99c0; // (ped, f32 seconds)
const TASK_JUMP: u64 = 0x44c6ef0; // (ped, unused)
const SET_PED_ACCURACY: u64 = 0x4bd78e0; // (ped, 0 to 100)
const SET_ENTITY_ONLY_DAMAGED_BY_PLAYER: u64 = 0x3c14980; // (entity, on)
const SET_PED_SWEAT: u64 = 0x4bda790; // (ped, f32 0 to 100)
const SET_VEHICLE_DIRT_LEVEL: u64 = 0x4a92aa0 | VEHICLE; // (vehicle, f32)
const SET_VEHICLE_ENGINE_ON: u64 = 0x4a93160 | VEHICLE; // (vehicle, on, instantly, no auto start)
const SET_VEHICLE_FORWARD_SPEED: u64 = 0x4a933c0 | VEHICLE; // (vehicle, f32 m/s, b)
const SET_VEHICLE_LIGHTS: u64 = 0x4a93c10 | VEHICLE; // (vehicle, 0 normal, 1 off, 2 on)
const SET_VEHICLE_DOORS_LOCKED: u64 = 0x4a92fe0 | VEHICLE; // (vehicle, 1 unlocked, 2 locked)
const SET_VEHICLE_DOOR_OPEN: u64 = 0x4a92e20 | VEHICLE; // (vehicle, door 0 to 5, loose, instantly)
const SET_VEHICLE_DOORS_SHUT: u64 = 0x4a93040 | VEHICLE; // (vehicle, instantly)
const SET_VEHICLE_DOOR_BROKEN: u64 = 0x4a92bc0 | VEHICLE; // (vehicle, door 0 to 5, delete)
const SET_VEHICLE_HANDBRAKE: u64 = 0x4a93540 | VEHICLE; // (vehicle, on)
const SET_VEHICLE_INTERIORLIGHT: u64 = 0x4a939d0 | VEHICLE; // (vehicle, on), inferred-high
const SET_VEHICLE_FULLBEAM: u64 = 0x4a93480 | VEHICLE; // (vehicle, on), inferred-medium
const SET_VEHICLE_INDICATOR_LIGHTS: u64 = 0x4a938a0 | VEHICLE; // (vehicle, which, on), inferred-medium
const SET_VEHICLE_ALARM: u64 = 0x4a91ba0 | VEHICLE; // (vehicle, on), inferred-medium
const SET_VEHICLE_BURNOUT: u64 = 0x4a92150 | VEHICLE; // (vehicle, on), inferred-medium
const SET_VEHICLE_TYRE_FIXED: u64 = 0x4a94ce0 | VEHICLE; // (vehicle, tyre 0 to 7), inferred-medium
const EXPLODE_VEHICLE: u64 = 0x4a81600 | VEHICLE; // (vehicle, audible, invisible, culprit 2 cells)
const SET_VEHICLE_HAS_BEEN_OWNED_BY_PLAYER: u64 = 0x4a935a0 | VEHICLE; // (vehicle, on)
const SET_VEHICLE_IS_STOLEN: u64 = 0x4a93af0 | VEHICLE; // (vehicle, on)
const SKIP_RADIO_FORWARD: u64 = 0x4bf9810 | NO_PLAYER; // ()
const SET_RANDOM_WEATHER_TYPE: u64 = 0x3e91440 | NO_PLAYER; // (b, b)
const CLEAR_OVERRIDE_WEATHER: u64 = 0x3e830b0 | NO_PLAYER; // ()
const SET_RAIN: u64 = 0x3e913f0 | NO_PLAYER; // (f32 0 to 1); the trainer saw no read-back change
const SET_ALL_RANDOM_PEDS_FLEE_THIS_FRAME: u64 = 0x3e90040; // (player)
const SET_TIME_SCALE: u64 = 0x3e91720 | NO_PLAYER; // (f32)
const STOP_GAMEPLAY_CAM_SHAKING: u64 = 0x3cd9380 | NO_PLAYER; // (b)
const ANIMPOSTFX_STOP_ALL: u64 = 0x3c17330 | NO_PLAYER; // ()
const CLEAR_TIMECYCLE_MODIFIER: u64 = 0x3c066f0 | NO_PLAYER; // ()
const SET_TIMECYCLE_MODIFIER_STRENGTH: u64 = 0x3c16580 | NO_PLAYER; // (f32)
const SET_WAYPOINT_OFF: u64 = 0x44c4050 | NO_PLAYER; // ()
// Rows of 2026-12-14, our own; natives and RVAs from the scripthook-vi NativeDB for this build
// (CC BY 4.0), corroborated unless marked.
const SET_PED_SUFFERS_CRITICAL_HITS: u64 = 0x4bd9360; // (ped, on)
const SET_ENTITY_ALPHA: u64 = 0x3c12e30; // (entity, alpha 0 to 255, skin)
const SET_PED_MOVE_RATE_OVERRIDE: u64 = 0x4bd6370; // (ped, f32); holds for a frame
const SET_AI_MELEE_WEAPON_DAMAGE_MODIFIER: u64 = 0x4bdd200 | NO_PLAYER; // (f32)
const MODIFY_VEHICLE_TOP_SPEED: u64 = 0x4a8be20 | VEHICLE; // (vehicle, f32 percent)
const SET_VEHICLE_TYRES_CAN_BURST: u64 = 0x4a94d40 | VEHICLE; // (vehicle, on)
const SET_VEHICLE_CAN_BE_VISIBLY_DAMAGED: u64 = 0x4a92270 | VEHICLE; // (vehicle, on)
const SET_VEHICLE_STRONG: u64 = 0x4a949c0 | VEHICLE; // (vehicle, on)
const SET_VEHICLE_FIXED: u64 = 0x4a93300 | VEHICLE; // (vehicle)
const SET_VEHICLE_LIGHT_MULTIPLIER: u64 = 0x4a93bb0 | VEHICLE; // (vehicle, f32), inferred-medium
const SET_VEHICLE_GRAVITY: u64 = 0x4a934e0 | VEHICLE; // (vehicle, on), inferred-medium
const FORCE_LIGHTNING_FLASH: u64 = 0x3e84720 | NO_PLAYER; // ()
const SET_GRAVITY_LEVEL: u64 = 0x3e907e0 | NO_PLAYER; // (0 normal, 1 low, 2 very low, 3 none), inferred-medium
/// A negative whole number as a native's slot (the native reads the low 32 bits).
fn int_slot(n: i32) -> u64 {
    u64::from(n as u32)
}
fn f32_slot(x: f32) -> u64 {
    u64::from(x.to_bits())
}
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
// Trainer actions made of natives that need another native's result (coordinates, maximum
// health); features from the scripthook-vi trainer by modpapi (GPL-3.0), natives from its
// NativeDB (CC BY 4.0). They move the vehicle you're using in your place where it says so.
const STEP_FORWARD: u64 = ENGINE | 14; // [metres], up to 500
const STEP_UP: u64 = ENGINE | 15; // [metres]
const STEP_DOWN: u64 = ENGINE | 16; // [metres]
const SAVE_POSITION: u64 = ENGINE | 17; // [slot 1 to 3]
const GO_TO_POSITION: u64 = ENGINE | 18; // [slot 1 to 3]
const HEAL_FULL: u64 = ENGINE | 19; // []
const KEEP_HEALTH_FULL: u64 = ENGINE | 20; // [on]
const STOP_FIRES: u64 = ENGINE | 21; // [radius m], up to 500
const EXPLOSION_AHEAD: u64 = ENGINE | 22; // [explosion type], 0 to 80
const LAUNCH_VEHICLE: u64 = ENGINE | 23; // []
const LAUNCH_PLAYER: u64 = ENGINE | 24; // []
/// Moves the player (or the vehicle they're in) to the waypoint, waiting for the ground there.
const TELEPORT_WAYPOINT: u64 = ENGINE | 25; // []
/// Seats the player in the driver's seat of the last vehicle they were in.
const WARP_LAST_VEHICLE: u64 = ENGINE | 26; // []
/// The clothing changer (victory's `clothing.rs`, ported from the jaxe project's trainer).
const CLOTHING_LIST: u64 = ENGINE | 27; // []: writes clothing.tsv
const CLOTHING_EQUIP: u64 = ENGINE | 28; // [hash, outfit]
const CLOTHING_REMOVE: u64 = ENGINE | 29; // [hash, outfit]
/// Takes the player (or vehicle) back to where the last teleport, step or saved-position trip
/// started; again, forward to where it went.
const UNDO_TELEPORT: u64 = ENGINE | 30; // []
/// The step of the teleport steps (metres).
const STEP_M: u64 = 5;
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
/// The [`DENSITY_NATIVES`]' rows, in their order.
const POPULATION: [&str; 5] = ["People", "Scenario People", "Traffic", "Random Cars", "Parked Cars"];

/// What one of the [`DENSITY_NATIVES`] at `percent` asks for, as [`density_asks`] does for all.
fn population_ask(i: usize, percent: u32) -> Ask {
    let rva = DENSITY_NATIVES[i];
    if percent >= 100 {
        Ask::NativeStop(rva)
    } else {
        Ask::Native(rva, vec![u64::from((percent as f32 / 100.0).to_bits())], EVERY_FRAME_MS)
    }
}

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
    /// Each of the [`DENSITY_NATIVES`] alone, percent (Density sets all five).
    pub population: [u32; 5],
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
    /// What a row says when it can't.
    pub no_natives: &'static str,
    /// Natives repeating now, by RVA.
    pub repeating: Vec<u64>,
    /// `clothing.tsv`'s rows and its groups ([`load_clothes`]).
    clothes: Vec<Cloth>,
    cloth_groups: Vec<String>,
    /// What [`Does::Wear`] last put on: hash, outfit, name.
    worn: Option<(u32, bool, String)>,
}

/// A row of `clothing.tsv`: its group (an index into the group names), name, hash, outfit.
#[derive(Clone, Debug, PartialEq)]
struct Cloth {
    group: usize,
    name: String,
    hash: u32,
    outfit: bool,
}

/// `clothing.tsv` from the home folder (victory writes it when Load Clothing List asks).
fn load_clothes() -> (Vec<Cloth>, Vec<String>) {
    home().and_then(|h| std::fs::read_to_string(h.join("clothing.tsv")).ok()).map_or_else(|| (Vec::new(), Vec::new()), |t| parse_clothes(&t))
}

/// A header, then kind (`outfit` or `item`), category, name, hash (hex). Every outfit goes in
/// one group, Outfits; items go in their category's; groups in the order the file has them.
fn parse_clothes(text: &str) -> (Vec<Cloth>, Vec<String>) {
    let (mut rows, mut groups) = (Vec::new(), Vec::<String>::new());
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split('\t').collect();
        let [kind, category, name, hash] = fields[..] else { continue };
        let Ok(hash) = u32::from_str_radix(hash.trim(), 16) else { continue };
        let outfit = kind == "outfit";
        let group = if outfit { "Outfits" } else { category };
        let group = match groups.iter().position(|g| g == group) {
            Some(i) => i,
            None => {
                groups.push(group.to_owned());
                groups.len() - 1
            }
        };
        rows.push(Cloth { group, name: name.to_owned(), hash, outfit });
    }
    (rows, groups)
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

/// Asks for a vehicle; false if the ask before this one is still there (victory takes one within
/// a second, so its spawner is not running).
fn write_vehicle_ask(key: &str) -> std::io::Result<bool> {
    let home = home().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "VICTORY_HOME is not set"))?;
    let target = home.join("vehicle-ask.txt");
    let temp = home.join("vehicle-ask.txt.tmp");
    let waited = std::fs::metadata(&target).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    let taken = waited.is_none_or(|t| t < std::time::Duration::from_secs(5));
    std::fs::write(&temp, format!("0x{key}\n"))?;
    match std::fs::rename(&temp, &target) {
        Ok(()) => Ok(taken),
        Err(e) if target.exists() => {
            std::fs::remove_file(&target)?;
            std::fs::rename(&temp, &target).map(|()| taken).map_err(|_| e)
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
            population: [100; 5],
            hour: 12,
            wanted: 5,
            toast: None,
            vehicles: Vec::new(),
            classes: Vec::new(),
            vehicle_class: Vec::new(),
            unlocked: None,
            natives: false,
            no_natives: "Needs a newer victory.exe",
            repeating: Vec::new(),
            clothes: Vec::new(),
            cloth_groups: Vec::new(),
            worn: None,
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
                row(
                    "Teleport to Waypoint",
                    "Moves you, and the vehicle you're in, to the waypoint; holds you there a moment while the ground loads, and brings you back if it never does.",
                    Does::Native(TELEPORT_WAYPOINT, vec![]),
                ),
                row("Player", "God mode, wanted level, money, clothing.", Does::Open(Page::Player)),
                row("Vehicles", "Every vehicle, by class. Type letters to search them all.", Does::Open(Page::Vehicles)),
                row("Current Vehicle", "Repair, flip, boost and protect the vehicle you're in.", Does::Open(Page::CurrentVehicle)),
                row("Weapons", "Weapons and ammo.", Does::Open(Page::Weapons)),
                row("World", "Time of day, weather, traffic.", Does::Open(Page::World)),
                row("Teleport", "Steps, saved positions, removing the waypoint.", Does::Open(Page::Teleport)),
                row("Natives (test)", "Natives being tried out: watch what each does and report it.", Does::Open(Page::Lab)),
                row("Settings", "Menu side and size.", Does::Open(Page::Settings)),
            ],
            Page::Player => vec![
                unlock,
                row("Clothing", "Outfits and clothing items from the game's own lists: put one on, take it off.", Does::Open(Page::Clothing)),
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
                row("Cannot Be Damaged", "Nothing can damage you, while on. New, not yet tried in game.", Does::NativeToggle(SET_ENTITY_CAN_BE_DAMAGED, vec![0], Some(vec![1]))),
                row(
                    "All Damage Proofs",
                    "Every damage proof at once, while on; off clears them all. New, not yet tried in game.",
                    Does::NativeToggle(SET_ENTITY_PROOFS, vec![0x7fff_ffff, 1], Some(vec![0, 0])),
                ),
                row(
                    "Only You Can Hurt You",
                    "Only the player's own actions damage you, while on. New, not yet tried in game.",
                    Does::NativeToggle(SET_ENTITY_ONLY_DAMAGED_BY_PLAYER, vec![1], Some(vec![0])),
                ),
                row("Freeze Position", "Holds you where you stand, while on. New, not yet tried in game.", Does::NativeSwitch(FREEZE_ENTITY_POSITION, vec![1], vec![0])),
                row("No Gravity", "You float instead of falling, while on. New, not yet tried in game.", Does::NativeToggle(SET_PED_GRAVITY, vec![0], Some(vec![1]))),
                row("No Gravity (Body)", "Gravity off for your body as an entity, while on. New, not yet tried in game.", Does::NativeToggle(SET_ENTITY_HAS_GRAVITY, vec![0], Some(vec![1]))),
                row("No Collision", "You pass through walls and objects, while on: you may fall through the ground.", Does::NativeToggle(SET_ENTITY_COLLISION, vec![0, 0, 0], Some(vec![1, 0, 0]))),
                row(
                    "Unlimited Breath",
                    "Stay under water as long as you like, while on; off sets 30 s. New, not yet tried in game.",
                    Does::NativeToggle(SET_PED_MAX_TIME_UNDERWATER, vec![f32_slot(100_000.0)], Some(vec![f32_slot(30.0)])),
                ),
                row(
                    "Unlimited Swim Time",
                    "Stay in the water as long as you like, while on; off sets 30 s. New, not yet tried in game.",
                    Does::NativeToggle(SET_PED_MAX_TIME_IN_WATER, vec![f32_slot(100_000.0)], Some(vec![f32_slot(30.0)])),
                ),
                row("Put Out Fire", "Puts out fire on you. New, not yet tried in game.", Does::Native(STOP_ENTITY_FIRE, vec![0, 1])),
                row("No Sweat", "Dries the sweat off you. New, not yet tried in game.", Does::Native(SET_PED_SWEAT, vec![f32_slot(0.0)])),
                row("Perfect Accuracy", "Sets your accuracy to 100. New, not yet tried in game.", Does::Native(SET_PED_ACCURACY, vec![100])),
                row("Jump", "Makes you jump. New, not yet tried in game.", Does::Native(TASK_JUMP, vec![1])),
                row("Suicide", "Sets your health to 0.", Does::Native(SET_ENTITY_HEALTH, vec![0, 0, 0, 0, 0])),
                row("Full Heal", "Restores health to your maximum, whatever it is now. New, not yet tried in game.", Does::Native(HEAL_FULL, vec![])),
                row("Keep Health Full", "Tops your health up to the maximum every second, while on. New, not yet tried in game.", Does::NativeToggle(KEEP_HEALTH_FULL, vec![1], None)),
                row("Launch Upwards", "Throws you up into the air. New, not yet tried in game.", Does::Native(LAUNCH_PLAYER, vec![])),
                row(
                    "No Critical Hits",
                    "Headshots and other critical hits do only normal damage to you, while on. New, not yet tried in game.",
                    Does::NativeSwitch(SET_PED_SUFFERS_CRITICAL_HITS, vec![0], vec![1]),
                ),
                row("See-through", "You show at 40%, so you can see past yourself, while on. New, not yet tried in game.", Does::NativeSwitch(SET_ENTITY_ALPHA, vec![102, 0], vec![255, 0])),
                row("Move Faster", "Walk, run and climb half again as fast, while on. New, not yet tried in game.", Does::NativeEachFrame(SET_PED_MOVE_RATE_OVERRIDE, vec![f32_slot(1.5)])),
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
                row(
                    "Weak Enemy Melee",
                    "Punches and melee weapons of everyone else do a tenth of their damage, while on. New, not yet tried in game.",
                    Does::NativeSwitch(SET_AI_MELEE_WEAPON_DAMAGE_MODIFIER, vec![f32_slot(0.1)], vec![f32_slot(1.0)]),
                ),
            ],
            Page::World => vec![
                row("Daylight for Tests", DAYLIGHT_NOTE, Does::Daylight),
                row(&format!("Hour: {:02}:00", self.hour), "Left/Right move the clock an hour and set it; Enter sets it again.", Does::Hour),
                row("Time: Morning (08:00)", "Sets the clock to 08:00.", Does::Native(SET_CLOCK_TIME, vec![8, 0, 0, 0])),
                row("Time: Noon (12:00)", "Sets the clock to 12:00.", Does::Native(SET_CLOCK_TIME, vec![12, 0, 0, 0])),
                row("Time: Evening (19:00)", "Sets the clock to 19:00.", Does::Native(SET_CLOCK_TIME, vec![19, 0, 0, 0])),
                row("Time: Night (00:00)", "Sets the clock to 00:00.", Does::Native(SET_CLOCK_TIME, vec![0, 0, 0, 0])),
                row("Clock +15 Minutes", "Moves the clock on a quarter of an hour.", Does::Native(ADD_TO_CLOCK_TIME, vec![0, 15, 0])),
                row("Clock +1 Hour", "Moves the clock on an hour.", Does::Native(ADD_TO_CLOCK_TIME, vec![1, 0, 0])),
                row("Clock -1 Hour", "Moves the clock back an hour. New, not yet tried in game.", Does::Native(ADD_TO_CLOCK_TIME, vec![int_slot(-1), 0, 0])),
                row("Clock: Match This PC", "Sets the game's clock to this PC's time. New, not yet tried in game.", Does::PcTime),
                row("Lightning Flash", "A flash of lightning. New, not yet tried in game.", Does::Native(FORCE_LIGHTNING_FLASH, vec![])),
                row("Gravity: Low", "Moon-like jumps and falls for everything. New, not yet tried in game.", Does::Native(SET_GRAVITY_LEVEL, vec![1])),
                row("Gravity: Very Low", "Even lighter. New, not yet tried in game.", Does::Native(SET_GRAVITY_LEVEL, vec![2])),
                row("Gravity: Off", "Nothing falls. New, not yet tried in game.", Does::Native(SET_GRAVITY_LEVEL, vec![3])),
                row("Gravity: Normal", "Back to the game's own. New, not yet tried in game.", Does::Native(SET_GRAVITY_LEVEL, vec![0])),
                row("Freeze Time", "Pauses or resumes the clock.", Does::NativeSwitch(PAUSE_CLOCK, vec![1, 0], vec![0, 0])),
                row("Weather: Sunny", "Sets sunny weather.", Does::Native(SET_WEATHER_TYPE, weather(SUNNY))),
                row("Weather: Fog", "Sets foggy weather.", Does::Native(SET_WEATHER_TYPE, weather(0xd61bde01))),
                row("Weather: Overcast", "Sets overcast weather.", Does::Native(SET_WEATHER_TYPE, weather(0xbb898d2d))),
                row("Weather: Thunderstorm", "Sets thunderstorm weather.", Does::Native(SET_WEATHER_TYPE, weather(0x7c1c4a13))),
                row("Weather: Hurricane", "Sets hurricane weather.", Does::Native(SET_WEATHER_TYPE, weather(0x320d0951))),
                row("Weather: Clear Override", "Clears the persistent weather override.", Does::Native(CLEAR_WEATHER_TYPE_PERSIST, vec![])),
                row("Weather: Random", "Lets the game pick a random weather. New, not yet tried in game.", Does::Native(SET_RANDOM_WEATHER_TYPE, vec![0, 0])),
                row(
                    "Weather: Clear All",
                    "Clears every weather override, so the game's own weather comes back. New, not yet tried in game.",
                    Does::Natives(vec![(CLEAR_OVERRIDE_WEATHER, vec![]), (CLEAR_WEATHER_TYPE_PERSIST, vec![])]),
                ),
                row(
                    "Heavy Rain",
                    "Full rain, while on; off lets the weather set it again. New, not yet tried in game.",
                    Does::NativeToggle(SET_RAIN, vec![f32_slot(1.0)], None),
                ),
                row("More Weather (unnamed)", "Nine more weather types the game's scripts use, names unknown: try them and tell what each looks like.", Does::Open(Page::MoreWeather)),
                row(
                    "Wind: Calm",
                    "No wind, so trees and grass hold still for picture comparisons, while on; off lets the weather bring wind back. New, not yet tried in game.",
                    Does::NativeToggle(SET_WIND_SPEED, vec![u64::from(0.0f32.to_bits())], None),
                ),
                row(
                    "Wind: Strong",
                    "Strong wind, while on; off lets the weather set it again. New, not yet tried in game.",
                    Does::NativeToggle(SET_WIND_SPEED, vec![u64::from(12.0f32.to_bits())], None),
                ),
                row("No Random Cops", "No police patrols made at random, while on (wanted-level police still come).", Does::NativeToggle(RANDOM_COPS, vec![0], Some(vec![1]))),
                row("No Trains", "No trains made at random, while on.", Does::NativeToggle(RANDOM_TRAINS, vec![0], Some(vec![1]))),
                row("No Boats", "No boats made at random, while on.", Does::NativeToggle(RANDOM_BOATS, vec![0], Some(vec![1]))),
                row("No Traffic", "No new traffic or parked cars, while on; cars already out drive on.", Does::NativeToggle(NO_TRAFFIC, vec![1], Some(vec![0]))),
                row("Slow Motion", "The game runs at 0.3 speed, while on (not while the game itself is slowing time).", Does::NativeToggle(SLOW_MOTION, vec![1], Some(vec![0]))),
                row("Clear Area", "Removes the traffic and people within 60 m, a few people at a time: repeat in a crowd.", Does::Native(CLEAR_AREA, vec![60])),
                row("Skip Cutscene", "Skips the cutscene playing, as holding the skip button does, once the game allows it.", Does::Native(SKIP_CUTSCENE, vec![])),
                row("Everyone Flees", "People run from you, while on. New, not yet tried in game.", Does::NativeEachFrame(SET_ALL_RANDOM_PEDS_FLEE_THIS_FRAME, vec![])),
                row("Game Speed: 25%", "Sets the game's speed once; the game may set its own again. New, not yet tried in game.", Does::Native(SET_TIME_SCALE, vec![f32_slot(0.25)])),
                row("Game Speed: 50%", "Sets the game's speed once; the game may set its own again. New, not yet tried in game.", Does::Native(SET_TIME_SCALE, vec![f32_slot(0.5)])),
                row("Game Speed: 75%", "Sets the game's speed once; the game may set its own again. New, not yet tried in game.", Does::Native(SET_TIME_SCALE, vec![f32_slot(0.75)])),
                row("Game Speed: Normal", "Back to full speed. New, not yet tried in game.", Does::Native(SET_TIME_SCALE, vec![f32_slot(1.0)])),
                row("Stop Camera Shake", "Stops the camera shaking. New, not yet tried in game.", Does::Native(STOP_GAMEPLAY_CAM_SHAKING, vec![1])),
                row(
                    "Clear Screen Effects",
                    "Ends screen effects and the colour filter. New, not yet tried in game.",
                    Does::Natives(vec![(ANIMPOSTFX_STOP_ALL, vec![]), (CLEAR_TIMECYCLE_MODIFIER, vec![])]),
                ),
                row("Colour Filter: Off", "The current colour filter at strength 0. New, not yet tried in game.", Does::Native(SET_TIMECYCLE_MODIFIER_STRENGTH, vec![f32_slot(0.0)])),
                row("Colour Filter: Full", "The current colour filter at strength 1. New, not yet tried in game.", Does::Native(SET_TIMECYCLE_MODIFIER_STRENGTH, vec![f32_slot(1.0)])),
                row("Put Out Fires Nearby", "Puts out every fire within 50 m of you. New, not yet tried in game.", Does::Native(STOP_FIRES, vec![50])),
                row("Explosion Ahead", "Sets off an explosion 10 m in front of you. New, not yet tried in game.", Does::Native(EXPLOSION_AHEAD, vec![0])),
                row(
                    &format!("Density: {}%", self.density),
                    "Fewer people and cars, for speed. Enter or Left/Right: 100% (the game's own), 50%, 25% or none.",
                    Does::Density,
                ),
            ]
            .into_iter()
            .chain(POPULATION.iter().enumerate().map(|(i, name)| {
                row(
                    &format!("{name}: {}%", self.population[i]),
                    "This one alone; Density sets all five. Enter or Left/Right: 100%, 50%, 25% or none.",
                    Does::Population(i),
                )
            }))
            .collect(),
            Page::CurrentVehicle => vec![
                row(
                    "Warp Into Last Vehicle",
                    "Puts you in the driver's seat of the last vehicle you were in, wherever it is. New, not yet tried in game.",
                    Does::Native(WARP_LAST_VEHICLE, vec![]),
                ),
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
                row("Wash", "Cleans the dirt off the vehicle you're in. New, not yet tried in game.", Does::Native(SET_VEHICLE_DIRT_LEVEL, vec![f32_slot(0.0)])),
                row("Put Out Fire", "Puts out fire on the vehicle you're in. New, not yet tried in game.", Does::Native(STOP_ENTITY_FIRE | VEHICLE, vec![0, 1])),
                row("Stop Dead", "Stops the vehicle you're in at once. New, not yet tried in game.", Does::Native(SET_VEHICLE_FORWARD_SPEED, vec![f32_slot(0.0), 0])),
                row("Engine: On", "Starts the engine at once. New, not yet tried in game.", Does::Native(SET_VEHICLE_ENGINE_ON, vec![1, 1, 0])),
                row("Engine: Off", "Stops the engine at once. New, not yet tried in game.", Does::Native(SET_VEHICLE_ENGINE_ON, vec![0, 1, 0])),
                row("Lights: Normal", "The game switches the lights. New, not yet tried in game.", Does::Native(SET_VEHICLE_LIGHTS, vec![0])),
                row("Lights: Off", "Lights stay off. New, not yet tried in game.", Does::Native(SET_VEHICLE_LIGHTS, vec![1])),
                row("Lights: On", "Lights stay on. New, not yet tried in game.", Does::Native(SET_VEHICLE_LIGHTS, vec![2])),
                row("Full Beam", "High beams on, while on. New, not yet tried in game.", Does::NativeSwitch(SET_VEHICLE_FULLBEAM, vec![1], vec![0])),
                row("Interior Light", "The light inside on, while on. New, not yet tried in game.", Does::NativeSwitch(SET_VEHICLE_INTERIORLIGHT, vec![1], vec![0])),
                row(
                    "Hazards: On",
                    "Both turn signals on. New, not yet tried in game.",
                    Does::Natives(vec![(SET_VEHICLE_INDICATOR_LIGHTS, vec![0, 1]), (SET_VEHICLE_INDICATOR_LIGHTS, vec![1, 1])]),
                ),
                row(
                    "Hazards: Off",
                    "Both turn signals off. New, not yet tried in game.",
                    Does::Natives(vec![(SET_VEHICLE_INDICATOR_LIGHTS, vec![0, 0]), (SET_VEHICLE_INDICATOR_LIGHTS, vec![1, 0])]),
                ),
                row("Lock Doors", "Locks the vehicle you're in. New, not yet tried in game.", Does::Native(SET_VEHICLE_DOORS_LOCKED, vec![2])),
                row("Unlock Doors", "Unlocks the vehicle you're in. New, not yet tried in game.", Does::Native(SET_VEHICLE_DOORS_LOCKED, vec![1])),
                row(
                    "Open All Doors",
                    "Opens every door, the bonnet and the boot. New, not yet tried in game.",
                    Does::Natives((0..6).map(|d| (SET_VEHICLE_DOOR_OPEN, vec![d, 0, 1])).collect()),
                ),
                row("Close All Doors", "Shuts every door at once. New, not yet tried in game.", Does::Native(SET_VEHICLE_DOORS_SHUT, vec![1])),
                row(
                    "Break Off Doors",
                    "Knocks off every door, the bonnet and the boot. New, not yet tried in game.",
                    Does::Natives((0..6).map(|d| (SET_VEHICLE_DOOR_BROKEN, vec![d, 0])).collect()),
                ),
                row("Fix Tyres", "Mends every tyre. New, not yet tried in game.", Does::Natives((0..8).map(|t| (SET_VEHICLE_TYRE_FIXED, vec![t])).collect())),
                row("Handbrake", "Holds the handbrake on, while on. New, not yet tried in game.", Does::NativeToggle(SET_VEHICLE_HANDBRAKE, vec![1], Some(vec![0]))),
                row("Burnout", "Spins the rear wheels in place, while on. New, not yet tried in game.", Does::NativeToggle(SET_VEHICLE_BURNOUT, vec![1], Some(vec![0]))),
                row("Alarm", "Sets the alarm going, while on. New, not yet tried in game.", Does::NativeSwitch(SET_VEHICLE_ALARM, vec![1], vec![0])),
                row(
                    "Invisible Vehicle",
                    "Hides the vehicle you're in, while on; turn it off before getting out. New, not yet tried in game.",
                    Does::NativeToggle(SET_ENTITY_VISIBLE | VEHICLE, vec![0], Some(vec![1])),
                ),
                row(
                    "Mark as Owned",
                    "The vehicle you're in counts as yours, not stolen. New, not yet tried in game.",
                    Does::Natives(vec![(SET_VEHICLE_HAS_BEEN_OWNED_BY_PLAYER, vec![1]), (SET_VEHICLE_IS_STOLEN, vec![0])]),
                ),
                row("Next Radio Station", "Skips to the next station. New, not yet tried in game.", Does::Native(SKIP_RADIO_FORWARD, vec![])),
                row("Explode", "Blows up the vehicle you're in, you with it. New, not yet tried in game.", Does::Native(EXPLODE_VEHICLE, vec![1, 0, 0, 0])),
                row("Launch Upwards", "Throws the vehicle you're in up into the air. New, not yet tried in game.", Does::Native(LAUNCH_VEHICLE, vec![])),
                row("Auto Repair", "Repairs and cleans the vehicle you're in every second, while on. New, not yet tried in game.", Does::NativeToggle(VEHICLE_REPAIR, vec![], None)),
                row("Always Clean", "Keeps the vehicle you're in clean, while on. New, not yet tried in game.", Does::NativeToggle(SET_VEHICLE_DIRT_LEVEL, vec![f32_slot(0.0)], None)),
                row("Fix Body and Dents", "Mends the body of the vehicle you're in. New, not yet tried in game.", Does::Native(SET_VEHICLE_FIXED, vec![])),
                row("Top Speed +50%", "Half again the top speed of the vehicle you're in, while on. New, not yet tried in game.", Does::NativeSwitch(MODIFY_VEHICLE_TOP_SPEED, vec![f32_slot(50.0)], vec![f32_slot(0.0)])),
                row("Bulletproof Tyres", "The tyres of the vehicle you're in can't burst, while on. New, not yet tried in game.", Does::NativeSwitch(SET_VEHICLE_TYRES_CAN_BURST, vec![0], vec![1])),
                row("No Visible Damage", "The vehicle you're in shows no dents or scrapes, while on. New, not yet tried in game.", Does::NativeSwitch(SET_VEHICLE_CAN_BE_VISIBLY_DAMAGED, vec![0], vec![1])),
                row("Strong Body", "The vehicle you're in takes less damage, while on. New, not yet tried in game.", Does::NativeSwitch(SET_VEHICLE_STRONG, vec![1], vec![0])),
                row("Bright Headlights", "Five times brighter headlights, while on. New, not yet tried in game.", Does::NativeSwitch(SET_VEHICLE_LIGHT_MULTIPLIER, vec![f32_slot(5.0)], vec![f32_slot(1.0)])),
                row("Low Gravity Vehicle", "The vehicle you're in floats off jumps, while on. New, not yet tried in game.", Does::NativeSwitch(SET_VEHICLE_GRAVITY, vec![0], vec![1])),
            ],
            Page::Teleport => vec![row("To Safehouse", SOON, Does::Soon), row("Remove Waypoint", "Takes the waypoint off the map. New, not yet tried in game.", Does::Native(SET_WAYPOINT_OFF, vec![]))]
                .into_iter()
                .chain([
                    row("Step Forward", "Moves you 5 m the way you face, with the vehicle you're in. New, not yet tried in game.", Does::Native(STEP_FORWARD, vec![STEP_M])),
                    row("Step Up", "Moves you 5 m up, with the vehicle you're in. New, not yet tried in game.", Does::Native(STEP_UP, vec![STEP_M])),
                    row("Step Down", "Moves you 5 m down, with the vehicle you're in. New, not yet tried in game.", Does::Native(STEP_DOWN, vec![STEP_M])),
                    row("Forward 50 m", "Moves you 50 m the way you face, with the vehicle you're in. New, not yet tried in game.", Does::Native(STEP_FORWARD, vec![50])),
                    row("Up 20 m", "Moves you 20 m up, with the vehicle you're in. New, not yet tried in game.", Does::Native(STEP_UP, vec![20])),
                    row(
                        "Undo Last Teleport",
                        "Back to where the last teleport, step or saved-position trip started; again to go forward. New, not yet tried in game.",
                        Does::Native(UNDO_TELEPORT, vec![]),
                    ),
                ])
                .chain((1..=3).map(|n| {
                    row(&format!("Save Position {n}"), "Remembers where you are and which way you face, until the game closes. New, not yet tried in game.", Does::Native(SAVE_POSITION, vec![n]))
                }))
                .chain((1..=3).map(|n| {
                    row(&format!("Go To Position {n}"), "Takes you, and the vehicle you're in, back to the saved position. New, not yet tried in game.", Does::Native(GO_TO_POSITION, vec![n]))
                }))
                .collect(),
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
            Page::Clothing => {
                let take_off = match &self.worn {
                    Some((_, _, name)) => format!("Take Off: {name}"),
                    None => "Take Off Last Put On".into(),
                };
                let mut rows = vec![
                    row(
                        "Load Clothing List",
                        "Reads every outfit and item the game has for the character you play, named as the wardrobe names them, into clothing.tsv; the list shows here a moment later. Again after switching character. New, not yet tried in game.",
                        Does::Native(CLOTHING_LIST, vec![]),
                    ),
                    row(&take_off, "Takes off what you last put on here. New, not yet tried in game.", Does::TakeOff),
                ];
                if self.cloth_groups.is_empty() {
                    rows.push(row("No list yet", "Load Clothing List first (it needs VICTORY_HOME).", Does::Heading));
                }
                rows.extend(self.cloth_groups.iter().enumerate().map(|(i, g)| {
                    let n = self.clothes.iter().filter(|c| c.group == i).count();
                    Row { label: format!("{g} ({n})"), note: "Enter on one puts it on. Type letters to search.".into(), does: Does::Open(Page::ClothingGroup(i)) }
                }));
                rows
            }
            Page::ClothingGroup(g) => {
                let q = self.search.to_lowercase();
                let found: Vec<Row> = self
                    .clothes
                    .iter()
                    .filter(|c| c.group == g && (q.is_empty() || c.name.to_lowercase().contains(&q)))
                    .map(|c| Row {
                        label: c.name.clone(),
                        note: format!("Puts {} on ({:08X}). New, not yet tried in game.", if c.outfit { "the whole outfit" } else { "it" }, c.hash),
                        does: Does::Wear(c.hash, c.outfit),
                    })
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
            self.say(self.no_natives);
            return None;
        }
        let at = DENSITIES.iter().position(|&d| d == self.density).unwrap_or(0) as isize;
        self.density = DENSITIES[(at + dir).rem_euclid(DENSITIES.len() as isize) as usize];
        self.population = [self.density; 5];
        self.say(format!("Density: {}%", self.density));
        Some(density_asks(self.density))
    }

    /// Moves one of the [`DENSITY_NATIVES`] `dir` choices along (wrapping) and asks for it.
    fn step_population(&mut self, i: usize, dir: isize) -> Option<Ask> {
        if !self.natives {
            self.say(self.no_natives);
            return None;
        }
        let at = DENSITIES.iter().position(|&d| d == self.population[i]).unwrap_or(0) as isize;
        self.population[i] = DENSITIES[(at + dir).rem_euclid(DENSITIES.len() as isize) as usize];
        self.say(format!("{}: {}%", POPULATION[i], self.population[i]));
        Some(population_ask(i, self.population[i]))
    }

    /// Sets the clock to [`Self::hour`] o'clock.
    fn set_hour(&mut self) -> Option<Ask> {
        if !self.natives {
            self.say(self.no_natives);
            return None;
        }
        self.say(format!("Clock set to {:02}:00", self.hour));
        Some(Ask::Native(SET_CLOCK_TIME, vec![u64::from(self.hour), 0, 0, 0], 0))
    }

    /// The page's title; a vehicle class's page has the class's name.
    pub fn title(&self) -> String {
        match self.page {
            Page::VehicleClass(i) => self.classes.get(i).map_or("VEHICLES".into(), |c| c.to_uppercase()),
            Page::ClothingGroup(i) => self.cloth_groups.get(i).map_or("CLOTHING".into(), |c| c.to_uppercase()),
            p => p.title().into(),
        }
    }

    /// One key; what to ask victory for, if anything.
    pub fn key(&mut self, key: Key) -> Option<Ask> {
        if key == Key::Toggle {
            self.open = !self.open;
            if self.open {
                (self.vehicles, self.classes, self.vehicle_class) = load_vehicles();
                (self.clothes, self.cloth_groups) = load_clothes();
                let rows = self.rows();
                self.settle(&rows, 1);
            }
            return None;
        }
        if !self.open {
            return None;
        }
        if self.page == Page::Clothing {
            // victory writes the list a moment after Load Clothing List: any key here shows it.
            (self.clothes, self.cloth_groups) = load_clothes();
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
                } else if let Some(Does::Population(i)) = rows.get(self.at).map(|r| &r.does) {
                    return self.step_population(*i, dir);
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
                            _ if std::env::var("VICTORY_SCRIPT_VEHICLE").as_deref() == Ok("0") => self.say("Vehicle spawning is off (VICTORY_SCRIPT_VEHICLE=0)"),
                            Ok(true) => self.say(format!("Spawning: {}", r.label)),
                            Ok(false) => self.say("The game isn't taking vehicle spawns: see the log"),
                            Err(e) => self.say(format!("Could not write vehicle ask: {e}")),
                        }
                    }
                    Does::Soon => self.say("Coming soon"),
                    Does::Wear(hash, outfit) => {
                        if !self.natives {
                            self.say(self.no_natives);
                        } else {
                            self.say(format!("Putting on: {}", r.label));
                            self.worn = Some((hash, outfit, r.label.clone()));
                            return Some(Ask::Native(CLOTHING_EQUIP, vec![u64::from(hash), u64::from(outfit)], 0));
                        }
                    }
                    Does::TakeOff => match self.worn.take() {
                        Some((hash, outfit, name)) => {
                            self.say(format!("Taking off: {name}"));
                            return Some(Ask::Native(CLOTHING_REMOVE, vec![u64::from(hash), u64::from(outfit)], 0));
                        }
                        None => self.say("Nothing put on here yet"),
                    },
                    Does::Native(rva, extra) => {
                        if !self.natives {
                            self.say(self.no_natives);
                        } else {
                            self.say(format!("Called: {}", r.label));
                            return Some(Ask::Native(rva, extra, 0));
                        }
                    }
                    Does::NativeToggle(rva, on, off) => {
                        if !self.natives {
                            self.say(self.no_natives);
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
                            self.say(self.no_natives);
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
                            self.say(self.no_natives);
                        } else {
                            self.say(format!("Called: {}", r.label));
                            return Some(Ask::Many(calls.into_iter().map(|(rva, extra)| Ask::Native(rva, extra, 0)).collect()));
                        }
                    }
                    Does::NativeEachFrame(rva, on) => {
                        if !self.natives {
                            self.say(self.no_natives);
                        } else if let Some(i) = self.repeating.iter().position(|&x| x == rva) {
                            self.repeating.remove(i);
                            self.say(format!("{}: off", r.label));
                            return Some(Ask::NativeStop(rva));
                        } else {
                            self.repeating.push(rva);
                            self.say(format!("{}: on", r.label));
                            return Some(Ask::Native(rva, on, EVERY_FRAME_MS));
                        }
                    }
                    Does::PcTime => {
                        if !self.natives {
                            self.say(self.no_natives);
                        } else {
                            // SAFETY: a plain query.
                            let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                            let (h, m, s) = (u64::from(now.wHour), u64::from(now.wMinute), u64::from(now.wSecond));
                            self.hour = now.wHour as u32;
                            self.say(format!("Clock set to this PC's time: {h:02}:{m:02}"));
                            return Some(Ask::Native(SET_CLOCK_TIME, vec![h, m, s, 0], 0));
                        }
                    }
                    Does::Daylight => {
                        if !self.natives {
                            self.say(self.no_natives);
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
                            self.say(self.no_natives);
                        } else {
                            self.say(format!("Wanted level raised to {}", self.wanted));
                            return Some(Ask::Native(SET_WANTED, vec![u64::from(self.wanted)], 0));
                        }
                    }
                    Does::InfiniteAmmo => {
                        if !self.natives {
                            self.say(self.no_natives);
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
                            self.say(self.no_natives);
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
                        None => self.say(self.no_natives),
                    },
                    Does::RightSide => self.right_side = !self.right_side,
                    Does::Density => return self.step_density(1),
                    Does::Population(i) => return self.step_population(i, 1),
                    Does::Size | Does::Heading => {}
                }
            }
            Key::Back => {
                if matches!(self.page, Page::Vehicles | Page::VehicleClass(_) | Page::ClothingGroup(_)) && !self.search.is_empty() {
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
                if matches!(self.page, Page::Vehicles | Page::VehicleClass(_) | Page::ClothingGroup(_)) {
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
    fn clothing_rows_and_groups() {
        let text = "kind\tcategory\tname\thash\noutfit\tOutfits\tBeach Day\t0000ABCD\nitem\tTops\tTee\t00001234\nitem\tShoes\tBoots\t5\nitem\tTops\tbad hash\tzz\nshort\n";
        let (rows, groups) = parse_clothes(text);
        assert_eq!(groups, ["Outfits", "Tops", "Shoes"]);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], Cloth { group: 0, name: "Beach Day".into(), hash: 0xABCD, outfit: true });
        assert_eq!((rows[1].group, rows[2].group, rows[2].hash), (1, 2, 5));
    }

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
