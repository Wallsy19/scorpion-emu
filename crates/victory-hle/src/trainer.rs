//! Mod menu actions that call the title's own engine functions rather than
//! its natives: cash, weapons, the weapon carry limits, damage proofs,
//! traffic, the vehicle the player is in (repair, flip, boost, invincible,
//! more power), fast run, slow motion, clearing the area and skipping a
//! cutscene. They run on the title's script thread from the natives hook
//! (`natives.rs`), asked by the menu with an RVA tagged [`ENGINE`]; the rest
//! of the RVA is the action ([`GIVE_CASH`] ...). A second group, [`STEP_FORWARD`] to
//! [`WARP_LAST_VEHICLE`], is natives only, chained here because each needs another's result
//! (coordinates, maximum health): see [`run_native_action`].
//!
//! Ported from Z-ROX (Zettrox; GPL-3.0-or-later, the licence of this
//! repository too): the inventory calls of `crates/zrox-rt/src/engine.rs`
//! (`give_items`, `add_weapon_item`, `weapon_items`,
//! `set_carry_limits_lifted`), its vehicle, player and world calls
//! (`ped_vehicle`, `repair_vehicle`, `flip_upright`, `set_forward_speed`,
//! `set_vehicle_damage_proof`, `set_run_multiplier`, `set_time_scale`,
//! `clear_area`, `skip_cutscenes`), the settings of its example trainer
//! (`mods/examples/trainer`: a 50 m/s boost, +50 % power, 1.5x run, 0.3
//! slow motion, a 60 m clear), the damage kinds of
//! `crates/zrox/src/ped_state.rs`, and the addresses and struct offsets of
//! `crates/zrox-layout/src/game.rs` for Series 1.0.2.1 (read from the mirror
//! at git.gtahub.st/recklessfish/Z-ROX--mod-menu, 2026-11-30). Z-ROX checks
//! every address against the bytes it expects there; we keep only an FNV-1a
//! hash of those bytes (nothing of the game in the repository) and refuse
//! every action when one differs, so another build is left alone.
//!
//! Why the inventory and not the money natives: cash in this build is an
//! inventory item (`CURRENCY_CASH`), added through the same call pickups
//! make, which also updates the HUD balance. Our earlier route (cloning a
//! script function and catching the game's call of it, `moneycall.rs`)
//! needed the script to run first and crashed in robberies.
//!
//! Why engine calls for the vehicle and not natives: the native path calls
//! each native with the player's handle and cannot feed one native's result
//! (the vehicle) to the next, and Z-ROX itself does repair, flip, boost and
//! vehicle damage proofs through the engine; "more power" is a native
//! (`MODIFY_VEHICLE_TOP_SPEED`), called here with the vehicle's handle.
//!
//! Invincible Vehicle is both. Z-ROX sets the health component's proof bits
//! through its get-or-create call, which takes the entity-component world
//! from a global no verified site pins; we only use the component when it
//! exists, and a vehicle never damaged yet has none. So the vehicle's handle
//! also gets the natives (`VEHICLE_PROTECTION`: invincible, can't be
//! damaged, tyres can't burst, wheels can't break), which need no component
//! and protect from the start; the menu re-applies both every second, so a
//! vehicle got into later is covered too. Off passes the game's defaults
//! back, so a vehicle that came with bulletproof tyres loses them.
//! `SET_ENTITY_PROOFS` is left out: it takes a bitset whose bits this build's
//! NativeDB does not name.
//!
//! The vehicle is the one the game's own Repair cheat reads ([`PLAYER_VEHICLE`]);
//! when that site differs, the one the ped's in-vehicle info names, Z-ROX's
//! first test (which named none in run 71 while the player drove).
//! Noclip is not ported: Z-ROX moves the player every frame from the camera
//! and the controls, and the asks here run at most a few times a second.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Bit 62 of an asked RVA: an engine action of this module, not a native.
/// (Bit 63 is `natives::NO_PLAYER`.)
pub const ENGINE: usize = 1 << 62;
/// `[amount]`: adds cash (1 to [`MAX_CASH`]) to the player's wallet.
pub const GIVE_CASH: usize = 1;
/// `[ammo]`: every weapon the game defines, each with `ammo` rounds (lifts
/// the carry limits first, or most would be refused).
pub const GIVE_ALL_WEAPONS: usize = 2;
/// `[on]`: lifts (1) or restores (0) the weapon carry limits.
pub const CARRY: usize = 3;
/// `[on]`: no traffic or parked cars (1), or the game's own amounts (0).
pub const NO_TRAFFIC: usize = 4;
/// `[]`: repairs and cleans the vehicle the player is in.
pub const VEHICLE_REPAIR: usize = 5;
/// `[]`: puts the player's vehicle back on its wheels, keeping its heading.
pub const VEHICLE_FLIP: usize = 6;
/// `[speed]`: sends the player's vehicle forward at `speed` m/s (up to [`MAX_BOOST`]).
pub const VEHICLE_BOOST: usize = 7;
/// `[on]`: the player's vehicle takes no damage (1) or normal damage (0).
pub const VEHICLE_INVINCIBLE: usize = 8;
/// `[on]`: the player's vehicle has [`POWER_PERCENT`] more top speed and pull (1) or stock (0).
pub const VEHICLE_POWER: usize = 9;
/// `[on]`: the player sprints [`FAST_RUN`] times as fast (1) or normally (0).
pub const RUN: usize = 10;
/// `[on]`: the game runs at [`SLOW_MOTION`] speed (1) or normal speed (0).
pub const SLOW: usize = 11;
/// `[radius]`: removes the ambient vehicles and people within `radius` m (up to [`MAX_CLEAR`]).
pub const CLEAR_AREA: usize = 12;
/// `[]`: skips the cutscene playing, if the game lets the player skip it now.
pub const SKIP_CUTSCENE: usize = 13;
// Actions made of natives that need another native's result (see [`run_native_action`]); the
// vehicle the player is using is moved in the player's place.
/// `[metres]`: moves the player (or vehicle) forward along its forward vector (up to [`MAX_STEP`]).
pub const STEP_FORWARD: usize = 14;
/// `[metres]`: moves the player (or vehicle) straight up.
pub const STEP_UP: usize = 15;
/// `[metres]`: moves the player (or vehicle) straight down.
pub const STEP_DOWN: usize = 16;
/// `[slot]`: remembers the position and heading of the player (or vehicle) in slot 1 to [`SLOTS`].
pub const SAVE_POSITION: usize = 17;
/// `[slot]`: moves the player (or vehicle) to a saved slot and turns it to the saved heading.
pub const GO_TO_POSITION: usize = 18;
/// `[]`: sets the player's health to its maximum.
pub const HEAL: usize = 19;
/// `[on]`: as [`HEAL`], only while the player is alive and below the maximum (the menu repeats it).
pub const KEEP_HEALTH_FULL: usize = 20;
/// `[radius]`: puts out the fires within `radius` m of the player (up to [`MAX_FIRE_RADIUS`]).
pub const STOP_FIRES: usize = 21;
/// `[type]`: an explosion of the game's type `type` [`EXPLOSION_AHEAD_M`] in front of the player.
pub const EXPLOSION_AHEAD: usize = 22;
/// `[]`: throws the vehicle the player is using upwards at [`LAUNCH_VEHICLE_MS`].
pub const LAUNCH_VEHICLE: usize = 23;
/// `[]`: throws the player upwards at [`LAUNCH_PLAYER_MS`].
pub const LAUNCH_PLAYER: usize = 24;
/// `[]`: moves the player (or vehicle) to the waypoint, holding it there until the ground under
/// the waypoint has loaded ([`waypoint_tick`]).
pub const TELEPORT_WAYPOINT: usize = 25;
/// `[]`: seats the player in the driver's seat of the last vehicle they were in.
pub const WARP_LAST_VEHICLE: usize = 26;
// The clothing changer (`clothing.rs`, from the jaxe project), with sites of its own.
/// `[]`: writes `clothing.tsv`, every outfit and item of the character played, for the menu.
pub const CLOTHING_LIST: usize = 27;
/// `[hash, outfit]`: puts on the item (or outfit, when `outfit` is 1) `hash`.
pub const CLOTHING_EQUIP: usize = 28;
/// `[hash, outfit]`: takes off the item (or outfit) `hash`.
pub const CLOTHING_REMOVE: usize = 29;
/// `[]`: moves the player (or vehicle) back to where the last teleport (step, saved position,
/// waypoint, or this) started, so a second undo goes forward again.
pub const UNDO_TELEPORT: usize = 30;

/// Where the last teleport started ([`UNDO_TELEPORT`]).
static BEFORE_TELEPORT: std::sync::Mutex<Option<[f32; 3]>> = std::sync::Mutex::new(None);

fn remember_before_teleport(p: [f32; 3]) {
    *BEFORE_TELEPORT.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
}
/// `PROOF + kind`, `[on]`: the player takes none (1) or normal (0) damage
/// of one kind ([`BULLET`] ...).
pub const PROOF: usize = 0x100;
pub const MELEE: usize = 2;
pub const BULLET: usize = 4;
pub const EXPLOSION: usize = 7;
pub const FIRE: usize = 8;
pub const FALL: usize = 10;

/// Z-ROX's bound on one cash call.
const MAX_CASH: u64 = 10_000_000;
/// Damage kinds the game has (Z-ROX `damage::TYPES` reaches 17, vehicles).
const DAMAGE_KINDS: usize = 18;
/// Z-ROX's bounds on a boost (m/s) and a clear (m).
const MAX_BOOST: u64 = 150;
const MAX_CLEAR: u64 = 500;
/// The Z-ROX trainer's "More power" (percent), "Fast run" multiplier and slow-motion scale.
const POWER_PERCENT: f32 = 50.0;
const FAST_RUN: f32 = 1.5;
const SLOW_MOTION: f32 = 0.3;

// Globals (RVAs in the image), each pinned by a verified site below.
/// `CPed*` of the local player (read by `FindPlayerPed`).
const LOCAL_PLAYER_PED: usize = 0x0AB5_6E38;
/// Item definition registry (read in `ItemDef_GetPlacementRule`).
const ITEMDEF_REGISTRY: usize = 0x0ABB_75A0;
/// The "no transaction" id (read by the checked add).
const INV_TXN_NONE: usize = 0x0AB3_CD80;
/// The ped and vehicle pool objects (read by `PedFromEntityId`, `VehicleFromEntityId`).
const PED_POOL: usize = 0x0ABB_6918;
const VEHICLE_POOL: usize = 0x0ABB_E8C8;
/// `u8`, non-zero while another system owns the time scale (read by `TimeWarp_SetScript`).
const TIME_WARP_BLOCKED: usize = 0x098F_8278;
/// The anim scene manager and the lock of its scene map (read in its update).
const ANIM_SCENE_MANAGER: usize = 0x0A9E_CAC8;
const ANIM_SCENE_MANAGER_LOCK: usize = 0x0800_3018;
/// `CVehicle*` of the vehicle the player is in, null on foot: the game's own Repair cheat reads
/// it (`mov rdi, [rip + disp]`, [`PLAYER_VEHICLE_SITE`]), and the jaxe project's trainer
/// (GPL-3.0) reads it for its repair, flip and delete. Ped component 51's in-vehicle info, which
/// Z-ROX reads, named no vehicle in run 71 while the player drove one ("not in a vehicle").
const PLAYER_VEHICLE: usize = 0x0AB7_60C8;
/// (RVA, length, FNV-1a 64) of the Repair cheat's load of [`PLAYER_VEHICLE`]. Checked apart from
/// [`SITES`]: when it differs only the global goes unused, and the vehicle is looked for the
/// older way.
const PLAYER_VEHICLE_SITE: (usize, usize, u64) = (0x0301_1A91, 7, 0x7629_FBDD_583D_F8CA);
/// [`PLAYER_VEHICLE_SITE`] matched ([`verified`]).
static PLAYER_VEHICLE_PINNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// Functions.
const ITEMDEF_FIND: usize = 0x00B1_ED80;
const WEAPON_INFO_FIND: usize = 0x0008_1790;
const INVENTORY_GET: usize = 0x050A_B0D0;
const INV_ADD_WEAPON: usize = 0x02EE_4C60;
const INV_ADD_ITEMS_CHECKED: usize = 0x011F_C930;
const PED_FROM_ID: usize = 0x0082_65C0;
const VEHICLE_FROM_ID: usize = 0x00BC_0170;
const PED_COMPONENT_51: usize = 0x04DA_6540;
const ENTITY_TO_SCRIPT_HANDLE: usize = 0x002A_6520;
const VEHICLE_REQUEST_FIX: usize = 0x01D1_B1C0;
const VEHICLE_PART_HEALTH: usize = 0x0505_72A0;
const VEHICLE_PART_RESTORE: usize = 0x03D2_E580;
const ENTITY_SHADER_PARAMS: usize = 0x04F5_6F90;
const SHADER_SET_DIRT: usize = 0x0120_8100;
const CVEHICLE_SET_HEADING: usize = 0x05CA_E750;
const VEHICLE_PLACE_ON_GROUND: usize = 0x01CC_8570;
const PHYSICS_COMPONENT: usize = 0x050B_B780;
const PHYSICS_SET_VELOCITY: usize = 0x001E_3B80;
const HEALTH_COMPONENT: usize = 0x0504_9640;
const TIME_SCALE_SET: usize = 0x03E9_57B0;
const VEHICLE_DELETE: usize = 0x009E_A7E0;
const PED_DELETE: usize = 0x0124_D700;
const PED_CAN_BE_DELETED: usize = 0x004C_8910;
const ENTITY_SCRIPT_OWNER: usize = 0x00B8_2E60;
const VEHICLE_NONRANDOM_OCCUPANT: usize = 0x002F_AE00;
const READ_LOCK_ENTER: usize = 0x0034_7FD0;
const READ_LOCK_LEAVE: usize = 0x002C_59F0;
const ANIM_SCENE_CAN_SKIP: usize = 0x0316_0340;
const ANIM_SCENE_SKIP: usize = 0x0316_02A0;

// Natives this module calls.
const SET_PED_DAMAGE_TYPE_MULTIPLIER: usize = 0x04BD_62E0;
const SET_RANDOM_VEHICLE_DENSITY: usize = 0x04A8_E170;
const SET_PARKED_VEHICLE_DENSITY: usize = 0x04A9_0870;
const RESET_RANDOM_VEHICLE_DENSITY: usize = 0x04A7_F920;
const RESET_PARKED_VEHICLE_DENSITY: usize = 0x04A7_FB90;
const MODIFY_VEHICLE_TOP_SPEED: usize = 0x04A8_BE20;
/// Invincible Vehicle's natives, each `(handle, BOOL)`, with the BOOL that
/// protects (from the community NativeDB for this build: the first
/// verified-medium, and already the menu's God Mode; the rest corroborated;
/// the tyre one is also in Z-ROX's command table).
const VEHICLE_PROTECTION: [(usize, bool); 4] = [
    (0x03C1_4370, true),  // SET_ENTITY_INVINCIBLE
    (0x03C1_3310, false), // SET_ENTITY_CAN_BE_DAMAGED
    (0x04A9_4D40, false), // SET_VEHICLE_TYRES_CAN_BURST
    (0x04A9_4F50, false), // SET_VEHICLE_WHEELS_CAN_BREAK
];

// Offsets and values.
/// `CEntity`: the ECS entity id (`u32`).
const ENTITY_ID: usize = 0x9C;
/// Inventory: the item-query sub-object the add functions take; the
/// transaction object is the pointer 8 bytes into it.
const QUERY: usize = 0x190;
/// From `QUERY`: the carry limits of kinds 1, 2, 3, the defaults the
/// inventory's reset puts back, and their maxima (`i32` each).
const CARRY_FIELDS: [usize; 7] = [0x244, 0x238, 0x234, 0x240, 0x23C, 0x250, 0x24C];
/// What a lifted carry field holds above the game's value: limits are a few
/// weapons, so a lifted one is never reached, and a field in
/// `CARRY_LIFT..2 * CARRY_LIFT` is known to be lifted.
const CARRY_LIFT: i32 = 0x100;
const ITEMDEF_ENTRIES: usize = 0x58;
const ITEMDEF_COUNT: usize = 0x60;
const ITEMDEF_ENTRY_SIZE: usize = 104;
const ITEMDEF_ENTRY_REC: usize = 8;
const ITEMDEF_REC_HASH: usize = 0x08;
const ITEMDEF_REC_TYPE: usize = 0x10;
const ITEM_TYPE_WEAPON: u32 = 0xE68A_4A98;
/// Weapon items Z-ROX leaves out of its lists, and empty hands.
const LEFT_OUT: [u32; 5] = [0x86C4_F67D, 0x0621_0773, 0x3858_6BE1, 0xA271_9263, 0x5595_784F];
/// `joaat("CURRENCY_CASH")`.
const CURRENCY_CASH: u32 = 0x7C40_7083;
/// The reason a pickup's item is added with.
const ITEM_ADD_REASON: u32 = 0xBC94_03C8;
/// `WeaponGiveReq`: zeroed, then the weapon hash, reason, ammo and slot hint.
const GIVE_REQ_SIZE: usize = 0x88;
const GIVE_WEAPON_HASH: usize = 0x64;
const GIVE_REASON: usize = 0x70;
const GIVE_AMMO: usize = 0x74;
const GIVE_SLOT_HINT: usize = 0x78;
/// "No slot": the game picks the weapon's slot.
const SLOT_NONE: u32 = 0xA121_2100;
/// The reason pickups pass.
const REASON_PICKUP: u32 = 0xBC93_F7C8;
const CALLBACK_SIZE: usize = 0x70;
/// `CEntity`: the matrix's forward row (`f32` x, y, z) and the packed position
/// (`f32` x and y within a cell, `f32` z, `i16` cell x and y).
const FORWARD: usize = 0x50;
const POSITION: usize = 0x70;
const POSITION_CELL: f32 = 32.0;
/// `CEntity`: `u32` whose bits 18..21 are the population type (1..=5 ambient).
const POPULATION: usize = 0xE8;
/// `CEntity`: the drawable, whose shader params hold the dirt level.
const DRAWABLE: usize = 0x28;
/// Vtable slot of `SetHeading(entity, f32 radians)`.
const VT_SET_HEADING: usize = 0x180;
/// Ped component 51: the in-vehicle info, and in it the flags and the vehicle's entity id;
/// the `f32` sprint multiplier (0 to [`RUN_MAX`]).
const PED_VEHICLE_INFO: usize = 0x1080;
const VEHICLE_INFO_FLAGS: usize = 180;
const VEHICLE_INFO_IN_VEHICLE: u8 = 2;
const VEHICLE_INFO_VEHICLE_ID: usize = 248;
const RUN_MULTIPLIER: usize = 0x1C0;
const RUN_MAX: f32 = 2.0;
/// Part health component: `u32` count and the 20-byte entries.
const PARTS_COUNT: usize = 196;
const PARTS: usize = 200;
const PART_SIZE: usize = 20;
/// Health component: the vehicle's damage-proof bits (all three: no damage at all).
const DAMAGE_PROOF: usize = 0x2B0;
const DAMAGE_PROOF_ALL: u8 = 0b111;
/// Pool object: storage, `u32` stride and capacity, the `u32` flags array and live mask.
const POOL_STORAGE: usize = 0x00;
const POOL_STRIDE: usize = 0x08;
const POOL_CAPACITY: usize = 0x0C;
const POOL_FLAGS: usize = 0x28;
const POOL_LIVE_MASK: usize = 0x30;
/// The most slots a pool walk looks at (every pool the game makes is smaller).
const POOL_MAX_SLOTS: usize = 1 << 17;
/// Z-ROX's limits per clear: ped deletion does some clean-up at once, so a few at a time.
const CLEAR_MAX_VEHICLES: u32 = 30;
const CLEAR_MAX_PEDS: u32 = 10;
/// Anim scene manager: `u32` group count, groups of 16 control bytes (0x80 and up: empty)
/// then 16 `{u32 id, pad, Scene*}`.
const SCENE_GROUP_COUNT: usize = 0x08;
const SCENE_GROUPS: usize = 0x10;
const SCENE_GROUP_SIZE: usize = 272;
/// Scene: its definition, `u32` state (6 to 8: starting to playing) and a flag byte
/// (0x40: skipped).
const SCENE_DEFINITION: usize = 0x08;
const SCENE_STATE: usize = 0x43C;
const SCENE_FLAGS: usize = 0x496;
const SCENE_WAS_SKIPPED: u8 = 0x40;
const SCENE_PLAYING: std::ops::RangeInclusive<u32> = 6..=8;
/// Scene definition: a flag byte, 0x04 skippable or 0x40 a cutscene.
const SCENE_DEF_FLAGS: usize = 0x158;
const SCENE_DEF_CUTSCENE: u8 = 0x44;

/// (name, RVA, length, FNV-1a 64 of the bytes Z-ROX expects there).
const SITES: [(&str, usize, usize, u64); 39] = [
    ("FindPlayerPed (pins the local player)", 0x004B_0330, 12, 0x2FC5_FF0A_78D8_3CAF),
    ("ItemDef_Find", ITEMDEF_FIND, 16, 0x0D72_D711_B5E1_AC31),
    ("item registry read", 0x0333_9ED9, 7, 0x38D6_FF33_908B_530B),
    ("Inventory_Get", INVENTORY_GET, 16, 0x1904_0791_CB89_4772),
    ("Inventory_AddWeapon", INV_ADD_WEAPON, 16, 0x1127_5499_30D7_0A75),
    ("Inventory_AddItemsChecked (pins the no-transaction id)", INV_ADD_ITEMS_CHECKED, 18, 0xD023_F05C_A935_94C0),
    ("WeaponInfo_Find", WEAPON_INFO_FIND, 16, 0x25E7_541A_A93D_DA97),
    ("carry limit 1 read", 0x0161_4CD2, 8, 0xBB9A_85A2_44AF_6FB2),
    ("carry limit 2 read", 0x0161_4C37, 8, 0x3A30_37D9_2AF5_8636),
    ("carry limit 3 read", 0x0161_4BF6, 8, 0xB9F0_483D_357A_5D02),
    ("carry defaults read", 0x01AA_C848, 20, 0x0388_2818_8F4A_BB4D),
    ("carry maximum 2 read", 0x01AA_CA14, 12, 0x0121_51FB_40AD_AD56),
    ("carry maximum 3 read", 0x01AA_C8E4, 12, 0x769A_54EF_7F22_DDAA),
    ("PedFromEntityId (pins the ped pool)", PED_FROM_ID, 22, 0x003E_9A1B_0B9B_6915),
    ("VehicleFromEntityId (pins the vehicle pool)", VEHICLE_FROM_ID, 18, 0xD9BA_3942_B4CF_00F9),
    ("ped component 51", PED_COMPONENT_51, 14, 0xA87B_50AF_864F_52D9),
    ("EntityToScriptHandle", ENTITY_TO_SCRIPT_HANDLE, 16, 0x16E7_6B68_26BA_7970),
    ("Vehicle_RequestFix", VEHICLE_REQUEST_FIX, 24, 0x41AC_4C4F_B325_1148),
    ("part health component", VEHICLE_PART_HEALTH, 24, 0xAF4B_A0A4_EC09_790A),
    ("PartHealth_RestoreToMax", VEHICLE_PART_RESTORE, 9, 0x46A8_9819_E6D0_6A8F),
    ("Entity_GetShaderParams", ENTITY_SHADER_PARAMS, 14, 0xBEBB_7441_4A53_4996),
    ("ShaderParams_SetDirt", SHADER_SET_DIRT, 24, 0x5F31_964A_5A9F_4137),
    ("CVehicle::SetHeading", CVEHICLE_SET_HEADING, 24, 0xADB9_620C_0B28_6A6C),
    ("Vehicle_PlaceOnGroundProperly", VEHICLE_PLACE_ON_GROUND, 24, 0xB49C_4458_65C3_5584),
    ("physics component", PHYSICS_COMPONENT, 24, 0x5372_93E8_329E_0D3B),
    ("PhysComp_SetVelocity", PHYSICS_SET_VELOCITY, 24, 0x0452_FD20_8C9D_246A),
    ("health component", HEALTH_COMPONENT, 24, 0xB0AA_73E3_F693_3FA3),
    ("TimeWarp_SetScript (pins the time-warp block)", TIME_SCALE_SET, 24, 0x62C7_4435_D276_4258),
    ("Vehicle_DeleteDeferred", VEHICLE_DELETE, 24, 0x1CBB_0F0E_3217_1D74),
    ("Ped_DeleteDeferred", PED_DELETE, 24, 0x7D82_0074_861E_5A34),
    ("Ped_CanBeDeletedFlags", PED_CAN_BE_DELETED, 24, 0x4AAD_E267_6508_C2AF),
    ("Entity_GetScriptOwner", ENTITY_SCRIPT_OWNER, 24, 0xE23C_E504_E85B_DE30),
    ("Vehicle_HasNonRandomOccupant", VEHICLE_NONRANDOM_OCCUPANT, 24, 0xF5C1_48C8_0FCF_D3B0),
    ("anim scene manager read", 0x0315_6012, 7, 0x27B2_78EA_5FDD_8C82),
    ("anim scene manager lock read", 0x0315_6001, 7, 0xDF5D_38B8_542D_0F27),
    ("ReadLock_Enter", READ_LOCK_ENTER, 24, 0x7FEE_7B36_B9E8_60C3),
    // 16 bytes, not Z-ROX's 24: the load of the TLS array at +16 is rewritten at load ([`CUTSCENE_SITES`]).
    ("ReadLock_Leave", READ_LOCK_LEAVE, 16, 0xFFEC_BC99_1AEB_6DF8),
    ("AnimScene_CanSkipById", ANIM_SCENE_CAN_SKIP, 24, 0xD7E9_0747_2EEE_877F),
    ("AnimScene_TriggerSkipById", ANIM_SCENE_SKIP, 24, 0x259A_194A_6751_00EF),
];

pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Reads `n` bytes of this process at `at`; None where unreadable.
pub(crate) fn read_bytes(at: usize, n: usize) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    let mut out = vec![0u8; n];
    let mut got = 0usize;
    // SAFETY: reads this process; an unreadable address fails instead of faulting.
    let ok = unsafe { ReadProcessMemory(-1isize as _, at as _, out.as_mut_ptr().cast(), n, &mut got) } != 0;
    (ok && got == n).then_some(out)
}

/// The sites only Skip Cutscene uses. One of them differing turns that action off, not all.
///
/// On the RTX 2060 PC (2026-12-01) `ReadLock_Leave` matched on disk but not in the running
/// image at the first action, 19:34, and every action went off with it: weapons, carry, the
/// proofs, fast run. The rest matched. The cause is the loader's static TLS redirect
/// (`victory_loader` `tls::redirect`, right after the image is mapped: index 25 and 26 in those
/// runs, 53,246 loads): it makes every `mov r64, gs:[58h]` a `call` of its thunk and four nops,
/// and the function's first such load starts 16 bytes in, so 8 of its 9 bytes lay in the site.
/// The call's displacement depends on where the thunk page landed, so the site now stops before
/// the load (16 bytes), as `heap_sites` rows do.
const CUTSCENE_SITES: [&str; 6] = [
    "anim scene manager read",
    "anim scene manager lock read",
    "ReadLock_Enter",
    "ReadLock_Leave",
    "AnimScene_CanSkipById",
    "AnimScene_TriggerSkipById",
];

/// Which of the trainer's actions the running image allows ([`verified`]).
#[derive(Clone, Copy)]
struct Verified {
    /// Every site but [`CUTSCENE_SITES`] holds what Z-ROX expects: the actions.
    core: bool,
    /// [`CUTSCENE_SITES`] do too: Skip Cutscene.
    cutscene: bool,
}

/// Whether the sites hold what Z-ROX expects (checked once), every site that differs named.
fn verified(base: usize, size: usize) -> Verified {
    static OK: OnceLock<Verified> = OnceLock::new();
    *OK.get_or_init(|| {
        let mut ok = Verified { core: true, cutscene: true };
        for (name, rva, len, want) in SITES {
            let got = (rva + len <= size).then(|| read_bytes(base + rva, len)).flatten().map(|b| fnv1a(&b));
            if got != Some(want) {
                let cutscene = CUTSCENE_SITES.contains(&name);
                tracing::warn!(
                    site = name,
                    rva = format_args!("{rva:#x}"),
                    readable = got.is_some(),
                    off = if cutscene { "Skip Cutscene" } else { "every trainer action" },
                    "trainer: the title differs from Series 1.0.2.1 here"
                );
                if cutscene {
                    ok.cutscene = false;
                } else {
                    ok.core = false;
                }
            }
        }
        let (rva, len, want) = PLAYER_VEHICLE_SITE;
        let pinned = rva + len <= size && read_bytes(base + rva, len).is_some_and(|b| fnv1a(&b) == want);
        PLAYER_VEHICLE_PINNED.store(pinned, Ordering::Relaxed);
        if !pinned {
            tracing::warn!(
                rva = format_args!("{rva:#x}"),
                "trainer: the Repair cheat's load of the player's vehicle differs; vehicles are looked for through ped component 51"
            );
        }
        if ok.core {
            tracing::info!(sites = SITES.len(), skip_cutscene = ok.cutscene, vehicle_global = pinned, "trainer actions ready (Series 1.0.2.1)");
        }
        ok
    })
}

/// A pointer that could be a live heap or image object (user space, 8-aligned).
fn plausible(p: usize) -> bool {
    (0x1_0000..0x7FFF_FFFF_0000).contains(&p) && p & 7 == 0
}

/// # Safety
/// `a` is readable for `size_of::<T>()` bytes.
unsafe fn rd<T: Copy>(a: usize) -> T {
    // SAFETY: the caller's promise.
    unsafe { std::ptr::read_unaligned(a as *const T) }
}

/// A 16-aligned, zeroed block for the game's request structs.
#[repr(C, align(16))]
struct Block<const N: usize>([u8; N]);

impl<const N: usize> Block<N> {
    fn new() -> Self {
        Self([0; N])
    }
    fn put<T: Copy>(&mut self, at: usize, v: T) {
        assert!(at + size_of::<T>() <= N);
        // SAFETY: inside the block (checked above).
        unsafe { std::ptr::write_unaligned(self.0.as_mut_ptr().add(at).cast::<T>(), v) }
    }
}

/// The local player's `CPed*` and inventory.
///
/// # Safety
/// `base` is the verified image.
unsafe fn player_inventory(base: usize) -> Option<usize> {
    // SAFETY: a verified global, then the game's own ped (checked plausible).
    unsafe {
        let ped = rd::<usize>(base + LOCAL_PLAYER_PED);
        if !plausible(ped) {
            return None;
        }
        let get: extern "C" fn(u32) -> usize = std::mem::transmute(base + INVENTORY_GET);
        let inv = get(rd::<u32>(ped + ENTITY_ID));
        plausible(inv).then_some(inv)
    }
}

/// # Safety
/// `base` is the verified image.
unsafe fn give_cash(base: usize, amount: u64) -> Result<(), &'static str> {
    if !(1..=MAX_CASH).contains(&amount) {
        return Err("an amount from 1 to 10000000");
    }
    // SAFETY: verified functions and globals; the inventory checked plausible.
    unsafe {
        let registry = rd::<usize>(base + ITEMDEF_REGISTRY);
        let find: extern "C" fn(usize, u32) -> usize = std::mem::transmute(base + ITEMDEF_FIND);
        if registry == 0 || find(registry, CURRENCY_CASH) == 0 {
            return Err("the cash item is not defined yet");
        }
        let inv = player_inventory(base).ok_or("no player inventory")?;
        let txn_object = rd::<usize>(inv + QUERY + 8);
        if !plausible(txn_object) {
            return Err("no inventory transaction object");
        }
        let none = rd::<u32>(base + INV_TXN_NONE);
        let mut txn = none;
        let flag = 0u8;
        let add: extern "C" fn(usize, *mut u32, u32, i64, u32, *const u8) = std::mem::transmute(base + INV_ADD_ITEMS_CHECKED);
        add(txn_object, &mut txn, CURRENCY_CASH, amount as i64, ITEM_ADD_REASON, &flag);
        if txn == none { Err("the wallet took no more") } else { Ok(()) }
    }
}

/// Every weapon the game defines (by hash), less the ones Z-ROX leaves out.
///
/// # Safety
/// `base` is the verified image.
unsafe fn weapon_hashes(base: usize) -> Vec<u32> {
    // SAFETY: the verified registry; entries are game data read in place.
    unsafe {
        let registry = rd::<usize>(base + ITEMDEF_REGISTRY);
        if !plausible(registry) {
            return Vec::new();
        }
        let entries = rd::<usize>(registry + ITEMDEF_ENTRIES);
        let count = rd::<u16>(registry + ITEMDEF_COUNT) as usize;
        if !plausible(entries) {
            return Vec::new();
        }
        let info: extern "C" fn(u32) -> usize = std::mem::transmute(base + WEAPON_INFO_FIND);
        (0..count)
            .map(|i| entries + ITEMDEF_ENTRY_SIZE * i + ITEMDEF_ENTRY_REC)
            .filter(|&rec| rd::<u32>(rec + ITEMDEF_REC_TYPE) == ITEM_TYPE_WEAPON)
            .map(|rec| rd::<u32>(rec + ITEMDEF_REC_HASH))
            .filter(|h| !LEFT_OUT.contains(h) && info(*h) != 0)
            .collect()
    }
}

/// Queues a weapon with `ammo` the way pickups do; whether it was taken.
///
/// # Safety
/// `base` is the verified image, `inv` the player's inventory.
unsafe fn give_weapon(base: usize, inv: usize, hash: u32, ammo: u32) -> bool {
    let mut req = Block::<GIVE_REQ_SIZE>::new();
    req.put(GIVE_WEAPON_HASH, hash);
    req.put(GIVE_REASON, REASON_PICKUP);
    req.put(GIVE_AMMO, ammo.min(i32::MAX as u32) as i32);
    req.put(GIVE_SLOT_HINT, SLOT_NONE);
    let mut cb = Block::<CALLBACK_SIZE>::new();
    let mut txn = 0u32;
    // SAFETY: the verified function, given what Z-ROX gives it.
    unsafe {
        let add: extern "C" fn(usize, *mut u32, *const u8, *const u8) = std::mem::transmute(base + INV_ADD_WEAPON);
        add(inv + QUERY, &mut txn, req.0.as_ptr(), cb.0.as_mut_ptr());
    }
    txn != 0
}

/// `v` without the lift (the game's own value), or None for a value no limit has.
const fn unlifted(v: i32) -> Option<i32> {
    match v {
        0..CARRY_LIFT => Some(v),
        CARRY_LIFT..0x200 => Some(v - CARRY_LIFT),
        _ => None,
    }
}

/// Lifts or restores the carry limits; idempotent.
///
/// # Safety
/// `inv` is the player's inventory.
unsafe fn set_carry(inv: usize, lifted: bool) {
    let q = inv + QUERY;
    for f in CARRY_FIELDS {
        let at = (q + f) as *mut i32;
        // SAFETY: fields of a live inventory (the verified read sites use these offsets).
        unsafe {
            if let Some(v) = unlifted(std::ptr::read_unaligned(at)) {
                std::ptr::write_unaligned(at, if lifted { v + CARRY_LIFT } else { v });
            }
        }
    }
}

/// A pointer that could be a live object (user space; no alignment asked, for
/// component pointers Z-ROX only tests for null).
fn nonnull(p: usize) -> bool {
    (0x1_0000..0x7FFF_FFFF_0000).contains(&p)
}

/// The heading (radians, 0 north, counter-clockwise; Z-ROX's convention) of a forward vector.
fn heading_of(x: f32, y: f32) -> f32 {
    (-x).atan2(y)
}

/// World position from the packed one: the place within a cell plus the cell.
fn unpack_position(rem: [f32; 3], cell: [i16; 2]) -> [f32; 3] {
    [rem[0] + POSITION_CELL * f32::from(cell[0]), rem[1] + POSITION_CELL * f32::from(cell[1]), rem[2]]
}

/// # Safety
/// `ent` is a live entity.
unsafe fn position(ent: usize) -> [f32; 3] {
    let b = ent + POSITION;
    // SAFETY: the caller's promise; the packed position of a `CEntity`.
    unsafe { unpack_position([rd(b), rd(b + 4), rd(b + 8)], [rd(b + 12), rd(b + 14)]) }
}

/// The local player's `CPed*`.
///
/// # Safety
/// `base` is the verified image.
unsafe fn player_ped(base: usize) -> Option<usize> {
    // SAFETY: a verified global.
    let ped = unsafe { rd::<usize>(base + LOCAL_PLAYER_PED) };
    plausible(ped).then_some(ped)
}

/// The player's ped component 51 (in-vehicle info, sprint multiplier).
///
/// # Safety
/// `base` is the verified image, `ped` a live ped.
unsafe fn ped_component_51(base: usize, ped: usize) -> Option<usize> {
    // SAFETY: the verified function, given the ped's entity id.
    unsafe {
        let comp: extern "C" fn(u32) -> usize = std::mem::transmute(base + PED_COMPONENT_51);
        let c = comp(rd::<u32>(ped + ENTITY_ID));
        nonnull(c).then_some(c)
    }
}

/// The vehicle the player sits in: the game's own [`PLAYER_VEHICLE`] when its site matched,
/// else Z-ROX `ped_vehicle`'s first test.
///
/// # Safety
/// `base` is the verified image.
unsafe fn player_vehicle(base: usize) -> Option<usize> {
    if PLAYER_VEHICLE_PINNED.load(Ordering::Relaxed) {
        // SAFETY: a global the matched site loads; null on foot.
        let v = unsafe { rd::<usize>(base + PLAYER_VEHICLE) };
        if plausible(v) {
            return Some(v);
        }
    }
    // SAFETY: the verified functions; the info is the game's, read in place.
    unsafe {
        let c = ped_component_51(base, player_ped(base)?)?;
        let info = rd::<usize>(c + PED_VEHICLE_INFO);
        if !nonnull(info) || rd::<u8>(info + VEHICLE_INFO_FLAGS) & VEHICLE_INFO_IN_VEHICLE == 0 {
            return None;
        }
        // Generation-checked: a stale id gives null.
        let of: extern "C" fn(u32) -> usize = std::mem::transmute(base + VEHICLE_FROM_ID);
        let v = of(rd::<u32>(info + VEHICLE_INFO_VEHICLE_ID));
        plausible(v).then_some(v)
    }
}

/// Repairs the vehicle, restores every part and cleans it (Z-ROX `repair_vehicle`).
///
/// # Safety
/// `base` is the verified image, `veh` a live vehicle.
unsafe fn repair_vehicle(base: usize, veh: usize) {
    // SAFETY: the verified functions, given what Z-ROX gives them.
    unsafe {
        let fix: extern "C" fn(usize) = std::mem::transmute(base + VEHICLE_REQUEST_FIX);
        fix(veh);
        let parts_of: extern "C" fn(u32) -> usize = std::mem::transmute(base + VEHICLE_PART_HEALTH);
        let parts = parts_of(rd::<u32>(veh + ENTITY_ID));
        if nonnull(parts) {
            let count = rd::<u32>(parts + PARTS_COUNT) as usize;
            let list = rd::<usize>(parts + PARTS);
            if nonnull(list) {
                let restore: extern "C" fn(usize) = std::mem::transmute(base + VEHICLE_PART_RESTORE);
                for i in 0..count.min(256) {
                    restore(list + PART_SIZE * i);
                }
            }
        }
        let drawable = rd::<usize>(veh + DRAWABLE);
        if nonnull(drawable) {
            let params_of: extern "C" fn(usize) -> usize = std::mem::transmute(base + ENTITY_SHADER_PARAMS);
            let params = params_of(drawable);
            if nonnull(params) {
                let set_dirt: extern "C" fn(usize, f32, u8) = std::mem::transmute(base + SHADER_SET_DIRT);
                set_dirt(params, 0.0, 0);
            }
        }
    }
}

/// Puts the vehicle on its wheels keeping its heading; false for a vehicle
/// whose heading setter is not `CVehicle`'s (Z-ROX `flip_upright`).
///
/// # Safety
/// `base` is the verified image, `veh` a live vehicle.
unsafe fn flip_upright(base: usize, veh: usize) -> bool {
    // SAFETY: the vtable slot is compared with the verified function before it is called.
    unsafe {
        let vt = rd::<usize>(veh);
        if !nonnull(vt) || rd::<usize>(vt + VT_SET_HEADING) != base + CVEHICLE_SET_HEADING {
            return false;
        }
        let heading = heading_of(rd::<f32>(veh + FORWARD), rd::<f32>(veh + FORWARD + 4));
        let set_heading: extern "C" fn(usize, f32) = std::mem::transmute(base + CVEHICLE_SET_HEADING);
        set_heading(veh, heading);
        let place: extern "C" fn(usize) = std::mem::transmute(base + VEHICLE_PLACE_ON_GROUND);
        place(veh);
    }
    true
}

#[repr(C, align(16))]
struct Float4([f32; 4]);

/// Sets the vehicle moving at `speed` m/s along its forward row; false
/// without physics (Z-ROX `set_forward_speed`).
///
/// # Safety
/// `base` is the verified image, `veh` a live vehicle.
unsafe fn set_forward_speed(base: usize, veh: usize, speed: f32) -> bool {
    // SAFETY: the verified functions, given what Z-ROX gives them.
    unsafe {
        let phys_of: extern "C" fn(u32) -> usize = std::mem::transmute(base + PHYSICS_COMPONENT);
        let phys = phys_of(rd::<u32>(veh + ENTITY_ID));
        if !nonnull(phys) {
            return false;
        }
        let f = rd::<[f32; 3]>(veh + FORWARD);
        let v = Float4([f[0] * speed, f[1] * speed, f[2] * speed, 0.0]);
        let set: extern "C" fn(usize, *const Float4) = std::mem::transmute(base + PHYSICS_SET_VELOCITY);
        set(phys, &v);
    }
    true
}

/// Sets or clears every damage-proof bit of the vehicle; false while it has
/// no health component yet (see the module's shortcut).
///
/// # Safety
/// `base` is the verified image, `veh` a live vehicle.
unsafe fn set_vehicle_proof(base: usize, veh: usize, on: bool) -> bool {
    // SAFETY: the verified function; the bits Z-ROX writes, in a live component.
    unsafe {
        let health_of: extern "C" fn(u32) -> usize = std::mem::transmute(base + HEALTH_COMPONENT);
        let hc = health_of(rd::<u32>(veh + ENTITY_ID));
        if !nonnull(hc) {
            return false;
        }
        let b = (hc + DAMAGE_PROOF) as *mut u8;
        b.write((b.read() & !DAMAGE_PROOF_ALL) | if on { DAMAGE_PROOF_ALL } else { 0 });
    }
    true
}

/// The two-slot script handle of an entity, as natives take it; None for a null one.
///
/// # Safety
/// `base` is the verified image, `ent` a live entity.
unsafe fn script_handle(base: usize, ent: usize) -> Option<[u64; 2]> {
    let mut h = [0u64; 2];
    // SAFETY: the verified function, in mode 2 as natives use it.
    unsafe {
        let handle_of: extern "C" fn(usize, *mut [u64; 2], i32) = std::mem::transmute(base + ENTITY_TO_SCRIPT_HANDLE);
        handle_of(ent, &mut h, 2);
    }
    (h[0] != 0).then_some(h)
}

/// Makes the vehicle take no damage (or normal damage again) through the
/// natives, which work on a vehicle never damaged yet: each takes (handle,
/// BOOL), and `protect` is the BOOL that protects; off passes the other.
///
/// # Safety
/// `base` is the verified image, `veh` a live vehicle; the script thread.
unsafe fn set_vehicle_invincible_natives(base: usize, veh: usize, on: bool) -> bool {
    // SAFETY: the vehicle's live handle and natives taking (handle, BOOL).
    unsafe {
        let Some(h) = script_handle(base, veh) else { return false };
        for (rva, protect) in VEHICLE_PROTECTION {
            crate::natives::call(base, rva, &[h[0], h[1], u64::from(on == protect)]);
        }
    }
    true
}

/// Gives the vehicle `percent` more top speed and pull through the native.
///
/// # Safety
/// `base` is the verified image, `veh` a live vehicle; the script thread.
unsafe fn set_vehicle_power(base: usize, veh: usize, percent: f32) {
    // SAFETY: the vehicle's live handle, then a native taking (handle, f32), as Z-ROX calls it.
    unsafe {
        if let Some(h) = script_handle(base, veh) {
            crate::natives::call(base, MODIFY_VEHICLE_TOP_SPEED, &[h[0], h[1], u64::from(percent.to_bits())]);
        }
    }
}

/// Sets the player's sprint multiplier; false without the component (Z-ROX `set_run_multiplier`).
///
/// # Safety
/// `base` is the verified image.
unsafe fn set_run(base: usize, multiplier: f32) -> bool {
    // SAFETY: the player's live component; the field Z-ROX writes.
    unsafe {
        let Some(c) = player_ped(base).and_then(|p| ped_component_51(base, p)) else { return false };
        std::ptr::write_unaligned((c + RUN_MULTIPLIER) as *mut f32, multiplier.clamp(0.0, RUN_MAX));
    }
    true
}

/// Sets the time scale; false while another system owns it (Z-ROX `set_time_scale`).
///
/// # Safety
/// `base` is the verified image.
unsafe fn set_time_scale(base: usize, scale: f32) -> bool {
    // SAFETY: a verified global and function.
    unsafe {
        if rd::<u8>(base + TIME_WARP_BLOCKED) != 0 {
            return false;
        }
        let set: extern "C" fn(f32) = std::mem::transmute(base + TIME_SCALE_SET);
        set(scale.clamp(0.05, 1.0));
    }
    true
}

/// Every live object of the pool whose object the global at `pool` holds (Z-ROX `Pool::live`).
///
/// # Safety
/// `base` is the verified image and `pool` one of its pinned pool globals.
unsafe fn pool_live(base: usize, pool: usize) -> Vec<usize> {
    // SAFETY: a pinned global, then the pool's own fields, checked before use.
    unsafe {
        let p = rd::<usize>(base + pool);
        if !plausible(p) {
            return Vec::new();
        }
        let storage = rd::<usize>(p + POOL_STORAGE);
        let stride = rd::<u32>(p + POOL_STRIDE) as usize;
        let cap = (rd::<u32>(p + POOL_CAPACITY) as usize).min(POOL_MAX_SLOTS);
        let flags = rd::<usize>(p + POOL_FLAGS);
        if !plausible(storage) || stride == 0 || !nonnull(flags) {
            return Vec::new();
        }
        let mask = rd::<u32>(p + POOL_LIVE_MASK);
        (0..cap).filter(|&i| mask & !rd::<u32>(flags + 4 * i) == 0).map(|i| storage + stride * i).collect()
    }
}

/// Whether an entity was spawned by the world, not a mission or for the player.
///
/// # Safety
/// `base` is the verified image, `ent` a live ped or vehicle.
unsafe fn is_ambient(base: usize, ent: usize) -> bool {
    // SAFETY: a field of a live entity, then the verified function.
    unsafe {
        let population = (rd::<u32>(ent + POPULATION) >> 18) & 0xF;
        let owner: extern "C" fn(usize) -> usize = std::mem::transmute(base + ENTITY_SCRIPT_OWNER);
        (1..=5).contains(&population) && owner(ent) == 0
    }
}

/// Queues the ambient vehicles and peds within `radius` m of the player for
/// deletion: not the player, the player's vehicle, an occupied car or anything
/// a mission owns (Z-ROX `clear_area`). (vehicles, peds) queued.
///
/// # Safety
/// `base` is the verified image; the script thread.
unsafe fn clear_area(base: usize, radius: f32) -> Option<(u32, u32)> {
    // SAFETY: the verified functions and pools; entities are live pool slots.
    unsafe {
        let player = player_ped(base)?;
        let keep = player_vehicle(base).unwrap_or(0);
        let centre = position(player);
        let r2 = radius * radius;
        let near = |e: usize| {
            let p = position(e);
            let (dx, dy, dz) = (p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]);
            dx * dx + dy * dy + dz * dz <= r2
        };
        let delete_vehicle: extern "C" fn(usize, u32) = std::mem::transmute(base + VEHICLE_DELETE);
        let occupied: extern "C" fn(u32) -> u8 = std::mem::transmute(base + VEHICLE_NONRANDOM_OCCUPANT);
        let mut vehicles = 0;
        for v in pool_live(base, VEHICLE_POOL) {
            if vehicles >= CLEAR_MAX_VEHICLES {
                break;
            }
            if v != keep && near(v) && is_ambient(base, v) && occupied(rd::<u32>(v + ENTITY_ID)) == 0 {
                delete_vehicle(v, 0);
                vehicles += 1;
            }
        }
        let deletable: extern "C" fn(usize, u8, u8, u8, u8, u8, u8) -> u8 = std::mem::transmute(base + PED_CAN_BE_DELETED);
        // (ped, 0): the second argument picks a clean-up variant; the game's callers pass 0.
        let delete_ped: extern "C" fn(usize, u8) = std::mem::transmute(base + PED_DELETE);
        let mut peds = 0;
        for p in pool_live(base, PED_POOL) {
            if peds >= CLEAR_MAX_PEDS {
                break;
            }
            if p != player && near(p) && is_ambient(base, p) && deletable(p, 0, 0, 0, 0, 0, 0) != 0 {
                delete_ped(p, 0);
                peds += 1;
            }
        }
        Some((vehicles, peds))
    }
}

/// The ids of the cutscenes playing and not skipped yet, read under the scene
/// manager's reader lock (Z-ROX `read_scenes` and `is_cutscene`).
///
/// # Safety
/// `base` is the verified image.
unsafe fn cutscenes(base: usize) -> Vec<u32> {
    let mut out = Vec::new();
    // SAFETY: a verified global and lock; the map is read under its reader
    // lock and every pointer is checked.
    unsafe {
        let mgr = rd::<usize>(base + ANIM_SCENE_MANAGER);
        if !plausible(mgr) {
            return out;
        }
        let lock = base + ANIM_SCENE_MANAGER_LOCK;
        let mut guard = 0usize;
        let enter: extern "C" fn(*mut usize, usize) = std::mem::transmute(base + READ_LOCK_ENTER);
        let leave: extern "C" fn(usize) = std::mem::transmute(base + READ_LOCK_LEAVE);
        enter(&mut guard, lock);
        let groups = rd::<u32>(mgr + SCENE_GROUP_COUNT) as usize;
        let first = rd::<usize>(mgr + SCENE_GROUPS);
        if plausible(first) && groups <= 64 {
            for g in 0..groups {
                let group = first + SCENE_GROUP_SIZE * g;
                for j in 0..16 {
                    if rd::<u8>(group + j) >= 0x80 {
                        continue;
                    }
                    let e = group + 16 + 16 * j;
                    let (id, scene) = (rd::<u32>(e), rd::<usize>(e + 8));
                    if !plausible(scene) {
                        continue;
                    }
                    let def = rd::<usize>(scene + SCENE_DEFINITION);
                    let def_flags = if plausible(def) { rd::<u8>(def + SCENE_DEF_FLAGS) } else { 0 };
                    if def_flags & SCENE_DEF_CUTSCENE != 0
                        && SCENE_PLAYING.contains(&rd::<u32>(scene + SCENE_STATE))
                        && rd::<u8>(scene + SCENE_FLAGS) & SCENE_WAS_SKIPPED == 0
                    {
                        out.push(id);
                    }
                }
            }
        }
        leave(lock);
    }
    out
}

/// Skips every cutscene the game lets the player skip now, as holding the
/// skip button does (Z-ROX `skip_cutscenes(false)`): (playing, skipped).
///
/// # Safety
/// `base` is the verified image; the script thread.
unsafe fn skip_cutscenes(base: usize) -> (usize, usize) {
    /// A script scene reference: the scene id at +8.
    #[repr(C)]
    struct SceneRef([u32; 4]);
    // SAFETY: the verified commands, given what Z-ROX gives them; each
    // resolves the id under its own locks, after ours is let go.
    unsafe {
        let playing = cutscenes(base);
        let can_skip: extern "C" fn(*const SceneRef) -> u8 = std::mem::transmute(base + ANIM_SCENE_CAN_SKIP);
        let skip: extern "C" fn(*const SceneRef) = std::mem::transmute(base + ANIM_SCENE_SKIP);
        let mut skipped = 0;
        for &id in &playing {
            let r = SceneRef([0, 0, id, 0]);
            if can_skip(&r) != 0 {
                skip(&r);
                skipped += 1;
            }
        }
        (playing.len(), skipped)
    }
}

// Native actions that feed one native's result to the next: teleport steps and saved positions,
// heal to the maximum, fires, an explosion ahead, launches. The features and the values they use
// (a 5 m step, the heal and keep-health-full logic, 18 and 25 m/s launches, the explosion's
// damage 1.0, audible, visible, camera shake 1.0) follow the scripthook-vi trainer by modpapi
// (`trainer.hpp`: `tp.forward`, `tp.up`, `tp.down`, `tp.save`, `tp.load`, `player.heal`,
// `player.autoheal`, `world.stopfires`, `world.explosion`, `player.launch`, `veh.launch`;
// GPL-3.0, the licence of this repository too); the RVAs, argument cells and result cells come
// from its NativeDB for this build (CC BY 4.0), each at least corroborated there. Our own code.
//
// A Vector3 is two cells both ways, `x | y << 32` then `z` (`natives::vector_cells`): as
// SET_ENTITY_COORDS takes it (verified-medium, cells [2, 2, ...]: a 16-byte vector) and as
// GET_ENTITY_COORDS returns it (verified-medium, retc 2), the layout the waypoint teleport uses.
// So SET_ENTITY_VELOCITY's cells [2, 2] are the entity and the vector, not an oddity.
// Headings are passed back as read (radians in this game, the trainer notes).

/// GET_ENTITY_COORDS(entity, alive) -> Vector3 (verified-medium).
const GET_ENTITY_COORDS: usize = 0x03C0_9D00;
/// GET_ENTITY_FORWARD_VECTOR(entity) -> Vector3 (corroborated).
const GET_ENTITY_FORWARD_VECTOR: usize = 0x03C0_9E60;
/// GET_ENTITY_HEADING(entity) -> float (corroborated).
const GET_ENTITY_HEADING: usize = 0x03C0_9ED0;
/// SET_ENTITY_HEADING(entity, float) (corroborated).
const SET_ENTITY_HEADING: usize = 0x03C1_3B80;
/// GET_ENTITY_HEALTH(entity) -> int (verified-high).
const GET_ENTITY_HEALTH: usize = 0x03C0_9F50;
/// GET_ENTITY_MAX_HEALTH(entity, BOOL unused) -> int (verified-high).
const GET_ENTITY_MAX_HEALTH: usize = 0x03C0_A3E0;
/// SET_ENTITY_HEALTH(entity, int, killer entity, BOOL, BOOL) (verified-medium).
const SET_ENTITY_HEALTH: usize = 0x03C1_3BE0;
/// STOP_FIRE_IN_RANGE(Vector3, float radius) (corroborated).
const STOP_FIRE_IN_RANGE: usize = 0x03C1_74E0;
/// ADD_EXPLOSION(Vector3, int type, float damage, BOOL audible, BOOL invisible, float shake) (corroborated).
const ADD_EXPLOSION: usize = 0x03C0_4930;
/// SET_ENTITY_VELOCITY(entity, Vector3) (corroborated).
const SET_ENTITY_VELOCITY: usize = 0x03C1_4F10;
/// IS_WAYPOINT_ACTIVE() -> BOOL (corroborated).
const IS_WAYPOINT_ACTIVE: usize = 0x044C_0DE0;
/// GET_WAYPOINT_COORDS() -> Vector3.
const GET_WAYPOINT_COORDS: usize = 0x044B_E440;
/// GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD(Vector3, float*, Vector3*) -> BOOL (corroborated; the
/// height is a `float *`, the normal a pointer to a two-cell vector).
const GET_GROUND_Z_AND_NORMAL: usize = 0x03E8_5910;
/// FREEZE_ENTITY_POSITION(entity, BOOL) (corroborated).
const FREEZE_ENTITY_POSITION: usize = 0x03C0_8A00;
/// REQUEST_COLLISION_AT_COORD(Vector3) (corroborated).
const REQUEST_COLLISION_AT_COORD: usize = 0x0446_9E80;
/// LOAD_SCENE_START_SPHERE(Vector3, float radius, int flags) -> BOOL and LOAD_SCENE_STOP(): the
/// streaming of everything around a place, asked for ahead of the camera (the scripthook-vi
/// NativeDB's handlers for these names' hashes; another trainer asks for them before its waypoint
/// teleport's ground query, so it finds the terrain rather than the void under the map).
const LOAD_SCENE_START_SPHERE: usize = 0x0446_0840;
const LOAD_SCENE_STOP: usize = 0x0446_08B0;
/// The scene's radius around the waypoint (metres), and how often it is asked for again.
const WAYPOINT_SCENE_RADIUS: f32 = 300.0;
const WAYPOINT_SCENE_EVERY_MS: u64 = 2000;
/// GET_PLAYERS_LAST_VEHICLE() -> Vehicle (verified-medium: the vehicle the player is in, else
/// the one they were last in).
const GET_PLAYERS_LAST_VEHICLE: usize = 0x0450_1530;
/// DOES_ENTITY_EXIST(entity) -> BOOL (corroborated).
const DOES_ENTITY_EXIST: usize = 0x03C0_7510;
/// SET_PED_INTO_VEHICLE(ped, vehicle, int seat) (corroborated, seen seating the player in game);
/// seat -1 is the driver's, as the scripthook-vi trainer passes it.
const SET_PED_INTO_VEHICLE: usize = 0x04BF_8EA0;
const DRIVER_SEAT: i32 = -1;
/// The waypoint teleport: the height the player (or vehicle) is held at, frozen, while the ground
/// under the waypoint loads; the height the ground is looked for down from; how often it is
/// looked for; and how long before giving up and going back. Eight seconds was too short at the
/// emulator's frame rates: three of tonight's four teleports (2026-12-14) gave up.
const WAYPOINT_HOLD_Z: f32 = 300.0;
const WAYPOINT_PROBE_Z: f32 = 1000.0;
const WAYPOINT_PROBE_MS: u64 = 100;
const WAYPOINT_GIVE_UP_MS: u64 = 25_000;
/// Ground found this far under the waypoint's own height is taken only after this long: until
/// the terrain has loaded the query can find a tunnel or the sea bed (run of 2026-12-13 put the
/// player at -3 m under a waypoint at 7 m).
const WAYPOINT_TOO_LOW_M: f32 = 8.0;
const WAYPOINT_TRUST_LOW_AFTER_MS: u64 = 6000;
/// Metres above the ground found that the teleport puts the player.
const WAYPOINT_ABOVE_GROUND: f32 = 1.0;
/// Bounds and fixed values of these actions.
const MAX_STEP: u64 = 500;
const SLOTS: usize = 3;
const MAX_FIRE_RADIUS: u64 = 500;
const MAX_EXPLOSION_TYPE: u64 = 80;
const EXPLOSION_AHEAD_M: f32 = 10.0;
const LAUNCH_VEHICLE_MS: f32 = 25.0;
const LAUNCH_PLAYER_MS: f32 = 18.0;

/// Saved positions (two Vector3 cells, heading bits), for this run only.
static SAVED: std::sync::Mutex<[Option<([u64; 2], u32)>; SLOTS]> = std::sync::Mutex::new([None; SLOTS]);

/// A vector a native returned in its first two result slots; None when it is not a place
/// (not finite, or all zero: what a handle that did not resolve gives).
fn vector_result(r: &[u64; 8]) -> Option<[f32; 3]> {
    let v = crate::natives::vector_from_cells([r[0], r[1]]);
    (v.iter().all(|c| c.is_finite()) && v != [0.0; 3]).then_some(v)
}

/// The vehicle the player is using (two slots), or None on foot.
///
/// # Safety
/// `base` is the mapped image; the script thread.
unsafe fn using_vehicle(base: usize, player: [u64; 2]) -> Option<[u64; 2]> {
    // SAFETY: (ped, BOOL) -> two-slot handle, as `natives.rs` calls it.
    let r = unsafe { crate::natives::call(base, crate::natives::GET_VEHICLE_PED_IS_USING, &[player[0], player[1], 0]) };
    (r[0] != 0 || r[1] != 0).then_some([r[0], r[1]])
}

/// # Safety
/// `base` is the mapped image, `h` a live handle; the script thread.
unsafe fn coords(base: usize, h: [u64; 2]) -> Option<[f32; 3]> {
    // SAFETY: (entity, BOOL alive) -> Vector3.
    vector_result(&unsafe { crate::natives::call(base, GET_ENTITY_COORDS, &[h[0], h[1], 1]) })
}

/// SET_ENTITY_COORDS with the four flags off and -1.0, as the scripts (and `natives.rs`) call it.
///
/// # Safety
/// `base` is the mapped image, `h` a live handle; the script thread.
unsafe fn move_to(base: usize, h: [u64; 2], p: [f32; 3]) {
    let v = crate::natives::vector_cells(p[0], p[1], p[2]);
    let args = [h[0], h[1], v[0], v[1], 0, 0, 0, 0, u64::from((-1.0f32).to_bits())];
    // SAFETY: (entity, Vector3, 4 BOOLs, float), verified-medium.
    unsafe { crate::natives::call(base, crate::natives::SET_ENTITY_COORDS, &args) };
}

/// # Safety
/// `base` is the mapped image, `h` a live handle; the script thread.
unsafe fn set_velocity(base: usize, h: [u64; 2], v: [f32; 3]) {
    let c = crate::natives::vector_cells(v[0], v[1], v[2]);
    // SAFETY: (entity, Vector3).
    unsafe { crate::natives::call(base, SET_ENTITY_VELOCITY, &[h[0], h[1], c[0], c[1]]) };
}

/// # Safety
/// `base` is the mapped image, `h` a live handle; the script thread.
unsafe fn freeze(base: usize, h: [u64; 2], on: bool) {
    // SAFETY: (entity, BOOL).
    unsafe { crate::natives::call(base, FREEZE_ENTITY_POSITION, &[h[0], h[1], u64::from(on)]) };
}

/// A waypoint teleport under way ([`waypoint_tick`]).
struct WaypointTrip {
    /// What is moved: the vehicle the player was using, else the player.
    target: [u64; 2],
    to: [f32; 2],
    /// The waypoint's own height (the map's), where the scene and the collision are asked for.
    map_z: f32,
    /// Where it was, to go back to when the ground never loads.
    from: Option<[f32; 3]>,
    started: std::time::Instant,
    probed: Option<std::time::Instant>,
    /// When the scene around the waypoint was last asked for.
    scene: Option<std::time::Instant>,
    probes: u32,
}

/// Asks for the collision and the whole scene around the waypoint (again), so the ground there
/// loads instead of only what the frozen player's camera brings in.
///
/// # Safety
/// On the title's script thread between two natives; `base` the mapped image.
unsafe fn ask_for_waypoint_ground(base: usize, t: &mut WaypointTrip, now: std::time::Instant) {
    let [x, y] = t.to;
    let spot = crate::natives::vector_cells(x, y, t.map_z);
    // SAFETY: the caller's promise; a Vector3's two slots, then the scene's radius and flags.
    unsafe {
        crate::natives::call(base, REQUEST_COLLISION_AT_COORD, &[spot[0], spot[1]]);
        if t.scene.is_none_or(|s| now.duration_since(s).as_millis() >= u128::from(WAYPOINT_SCENE_EVERY_MS)) {
            crate::natives::call(base, LOAD_SCENE_START_SPHERE, &[spot[0], spot[1], u64::from(WAYPOINT_SCENE_RADIUS.to_bits()), 0]);
            t.scene = Some(now);
        }
    }
}

static TRIP: std::sync::Mutex<Option<WaypointTrip>> = std::sync::Mutex::new(None);

/// Starts a waypoint teleport: reads the waypoint and holds the player (or the vehicle they are
/// using) frozen above it, so the ground there loads. None without a waypoint.
///
/// # Safety
/// On the title's script thread between two natives; `base` the mapped image.
unsafe fn start_waypoint_trip(base: usize, player: [u64; 2]) -> Option<WaypointTrip> {
    // SAFETY: the caller's promise; no-argument natives, then natives given a live handle.
    unsafe {
        if crate::natives::call(base, IS_WAYPOINT_ACTIVE, &[])[0] as u32 == 0 {
            tracing::info!("trainer: no waypoint on the map to teleport to");
            return None;
        }
        let r = crate::natives::call(base, GET_WAYPOINT_COORDS, &[]);
        let [x, y, z] = crate::natives::vector_from_cells([r[0], r[1]]);
        if !x.is_finite() || !y.is_finite() || (x == 0.0 && y == 0.0) {
            tracing::warn!(x, y, "trainer: the waypoint's position reads as no place");
            return None;
        }
        let target = using_vehicle(base, player).unwrap_or(player);
        let from = coords(base, target);
        if let Some(from) = from {
            remember_before_teleport(from);
        }
        let map_z =if z.is_finite() && z.abs() < 2000.0 { z } else { 0.0 };
        let now = std::time::Instant::now();
        let mut trip = WaypointTrip { target, to: [x, y], map_z, from, started: now, probed: None, scene: None, probes: 0 };
        ask_for_waypoint_ground(base, &mut trip, now);
        freeze(base, target, true);
        move_to(base, target, [x, y, WAYPOINT_HOLD_Z]);
        tracing::info!(to = ?[x, y, z], ?from, in_vehicle = target != player, "trainer: waypoint teleport: holding above it while the ground and scene load");
        Some(trip)
    }
}

/// Runs the waypoint teleport a step at a time, from the natives hook after the menu's asks: a
/// new ask ([`TELEPORT_WAYPOINT`], or the menu's older Calls entry) starts it; then every
/// [`WAYPOINT_PROBE_MS`] the ground under the waypoint is looked for, and once found the player
/// (or vehicle) is let go just above it. The first version looked 30 times in a row before
/// moving anyone, within a frame or two, so a waypoint whose ground had not loaded yet failed.
///
/// # Safety
/// On the title's script thread between two natives; `base` the mapped image.
pub(crate) unsafe fn waypoint_tick(base: usize, player: [u64; 2]) {
    let asked = victory_gpu::native_asks::take_teleport_waypoint();
    let mut trip = TRIP.lock().unwrap_or_else(|e| e.into_inner());
    if asked {
        if trip.is_some() {
            tracing::info!("trainer: a waypoint teleport is already under way");
        } else if player == [0, 0] {
            tracing::warn!("trainer: no player handle for the waypoint teleport");
        } else {
            // SAFETY: the caller's promise.
            *trip = unsafe { start_waypoint_trip(base, player) };
        }
    }
    let Some(t) = trip.as_mut() else { return };
    // Keeps the hook calling back until the trip ends.
    victory_gpu::native_asks::wake();
    let now = std::time::Instant::now();
    if t.probed.is_some_and(|p| now.duration_since(p).as_millis() < u128::from(WAYPOINT_PROBE_MS)) {
        return;
    }
    t.probed = Some(now);
    t.probes += 1;
    let [x, y] = t.to;
    let probe = crate::natives::vector_cells(x, y, WAYPOINT_PROBE_Z);
    let mut ground = 0.0f32;
    let mut normal = [0.0f32; 4];
    // SAFETY: the caller's promise; a vector and two writable pointers that outlive the call.
    let found = unsafe {
        crate::natives::call(base, GET_GROUND_Z_AND_NORMAL, &[probe[0], probe[1], (&mut ground as *mut f32) as u64, normal.as_mut_ptr() as u64])[0] as u32
            != 0
    };
    let waited = now.duration_since(t.started).as_millis() as u64;
    // An exact 0.0 is a failed query's leftover, not a place; ground well under the waypoint's own
    // height is taken only once the terrain has had time to load.
    let ground_ok = found && ground.is_finite() && ground.abs() > 0.01;
    let too_low = ground < t.map_z - WAYPOINT_TOO_LOW_M && waited < WAYPOINT_TRUST_LOW_AFTER_MS;
    // SAFETY: the caller's promise; `t.target` was live when the trip started (a handle that
    // went since resolves to nothing in these natives).
    unsafe {
        if ground_ok && !too_low {
            freeze(base, t.target, false);
            move_to(base, t.target, [x, y, ground + WAYPOINT_ABOVE_GROUND]);
            crate::natives::call(base, LOAD_SCENE_STOP, &[]);
            tracing::info!(at = ?[x, y, ground + WAYPOINT_ABOVE_GROUND], probes = t.probes, waited_ms = waited, "trainer: waypoint teleport done");
            *trip = None;
        } else if waited >= WAYPOINT_GIVE_UP_MS {
            freeze(base, t.target, false);
            if let Some(from) = t.from {
                move_to(base, t.target, from);
            }
            crate::natives::call(base, LOAD_SCENE_STOP, &[]);
            tracing::warn!(probes = t.probes, waited_ms = waited, back = ?t.from, "trainer: waypoint teleport gave up: no ground loaded under the waypoint; moved back");
            *trip = None;
        } else {
            if ground_ok && t.probes % 10 == 0 {
                tracing::debug!(ground, map_z = t.map_z, waited_ms = waited, "trainer: waypoint teleport: ground found well under the waypoint; waiting for the terrain");
            }
            ask_for_waypoint_ground(base, t, now);
        }
    }
}

/// Seats the player in the driver's seat of the last vehicle they were in.
///
/// # Safety
/// On the title's script thread between two natives; `base` the mapped image.
unsafe fn warp_into_last_vehicle(base: usize, player: [u64; 2]) {
    // SAFETY: the caller's promise; handles are the player's or one a native returned non-zero.
    unsafe {
        if using_vehicle(base, player).is_some() {
            tracing::info!("trainer: already in a vehicle; nothing to warp into");
            return;
        }
        let r = crate::natives::call(base, GET_PLAYERS_LAST_VEHICLE, &[]);
        let v = [r[0], r[1]];
        if v == [0, 0] || crate::natives::call(base, DOES_ENTITY_EXIST, &[v[0], v[1]])[0] as u32 == 0 {
            tracing::warn!("trainer: no last vehicle to warp into (none yet, or it is gone)");
            return;
        }
        let from = coords(base, player);
        crate::natives::call(base, SET_PED_INTO_VEHICLE, &[player[0], player[1], v[0], v[1], DRIVER_SEAT as u64]);
        let now = using_vehicle(base, player);
        tracing::info!(?from, vehicle_at = ?coords(base, v), seated = now.is_some(), "trainer: warped into the last vehicle");
    }
}

/// Sets the player's health to the maximum: when `only_alive_and_low`, only while alive and below it.
/// (health, max) read, or None when the maximum reads zero or less.
///
/// # Safety
/// `base` is the mapped image; the script thread.
unsafe fn heal(base: usize, player: [u64; 2], only_alive_and_low: bool) -> Option<(i32, i32)> {
    // SAFETY: (entity[, BOOL]) -> int, then (entity, int, killer entity 0, BOOL, BOOL).
    unsafe {
        let max = crate::natives::call(base, GET_ENTITY_MAX_HEALTH, &[player[0], player[1], 0])[0] as i32;
        let health = crate::natives::call(base, GET_ENTITY_HEALTH, &[player[0], player[1]])[0] as i32;
        if max <= 0 {
            return None;
        }
        if !only_alive_and_low || (1..max).contains(&health) {
            crate::natives::call(base, SET_ENTITY_HEALTH, &[player[0], player[1], max as u64, 0, 0, 0, 0]);
        }
        Some((health, max))
    }
}

/// Runs one of the native actions ([`STEP_FORWARD`] to [`WARP_LAST_VEHICLE`]); each does nothing,
/// with a log line (a few only, as the menu repeats toggles), when a handle or result is zero.
///
/// # Safety
/// On the title's script thread between two natives; `base` the mapped image.
unsafe fn run_native_action(base: usize, player: [u64; 2], id: usize, arg: u64) {
    static NOTED: AtomicUsize = AtomicUsize::new(0);
    let note = || NOTED.fetch_add(1, Ordering::Relaxed) < 60;
    if player == [0, 0] {
        if note() {
            tracing::warn!(id, "trainer: no player handle");
        }
        return;
    }
    // SAFETY: the caller's promise; every handle below is the player's or one a native returned
    // non-zero, and every native is given the cells its NativeDB entry names.
    unsafe {
        // What a teleport moves: the vehicle the player is using, else the player.
        let target = || using_vehicle(base, player).unwrap_or(player);
        match id {
            STEP_FORWARD | STEP_UP | STEP_DOWN => {
                if arg == 0 || arg > MAX_STEP {
                    tracing::warn!(id, arg, "trainer: a step of 1 to 500 m");
                    return;
                }
                let (t, d) = (target(), arg as f32);
                let Some(p) = coords(base, t) else {
                    if note() {
                        tracing::warn!(id, "trainer: no position to step from");
                    }
                    return;
                };
                let offset = match id {
                    STEP_UP => [0.0, 0.0, d],
                    STEP_DOWN => [0.0, 0.0, -d],
                    _ => match vector_result(&crate::natives::call(base, GET_ENTITY_FORWARD_VECTOR, &[t[0], t[1]])) {
                        Some(f) => [f[0] * d, f[1] * d, f[2] * d],
                        None => {
                            if note() {
                                tracing::warn!("trainer: no forward vector");
                            }
                            return;
                        }
                    },
                };
                let to = [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]];
                remember_before_teleport(p);
                move_to(base, t, to);
                if note() {
                    tracing::info!(id, from = ?p, to = ?to, "trainer: teleport step");
                }
            }
            SAVE_POSITION | GO_TO_POSITION => {
                let Some(slot) = (arg as usize).checked_sub(1).filter(|&s| s < SLOTS) else {
                    tracing::warn!(arg, "trainer: a position slot of 1 to 3");
                    return;
                };
                let t = target();
                let mut saved = SAVED.lock().unwrap_or_else(|e| e.into_inner());
                if id == SAVE_POSITION {
                    let Some(p) = coords(base, t) else {
                        tracing::warn!(slot = arg, "trainer: no position to save");
                        return;
                    };
                    let heading = crate::natives::call(base, GET_ENTITY_HEADING, &[t[0], t[1]])[0] as u32;
                    let heading = if f32::from_bits(heading).is_finite() { heading } else { 0 };
                    saved[slot] = Some((crate::natives::vector_cells(p[0], p[1], p[2]), heading));
                    tracing::info!(slot = arg, at = ?p, heading = f32::from_bits(heading), "trainer: position saved");
                } else if let Some((cells, heading)) = saved[slot] {
                    drop(saved);
                    if let Some(p) = coords(base, t) {
                        remember_before_teleport(p);
                    }
                    move_to(base, t, crate::natives::vector_from_cells(cells));
                    crate::natives::call(base, SET_ENTITY_HEADING, &[t[0], t[1], u64::from(heading)]);
                    tracing::info!(slot = arg, at = ?crate::natives::vector_from_cells(cells), "trainer: went to a saved position");
                } else {
                    tracing::warn!(slot = arg, "trainer: that position slot is empty");
                }
            }
            HEAL | KEEP_HEALTH_FULL => {
                if id == KEEP_HEALTH_FULL && arg == 0 {
                    return;
                }
                match heal(base, player, id == KEEP_HEALTH_FULL) {
                    Some((health, max)) if id == HEAL || (note() && health < max) => {
                        tracing::info!(id, health, max, "trainer: heal");
                    }
                    Some(_) => {}
                    None if note() => tracing::warn!(id, "trainer: no maximum health to heal to"),
                    None => {}
                }
            }
            STOP_FIRES | EXPLOSION_AHEAD => {
                let Some(p) = coords(base, player) else {
                    if note() {
                        tracing::warn!(id, "trainer: no player position");
                    }
                    return;
                };
                if id == STOP_FIRES {
                    if arg == 0 || arg > MAX_FIRE_RADIUS {
                        tracing::warn!(arg, "trainer: a fire radius of 1 to 500 m");
                        return;
                    }
                    let v = crate::natives::vector_cells(p[0], p[1], p[2]);
                    crate::natives::call(base, STOP_FIRE_IN_RANGE, &[v[0], v[1], u64::from((arg as f32).to_bits())]);
                    tracing::info!(radius = arg, at = ?p, "trainer: fires put out");
                } else {
                    if arg > MAX_EXPLOSION_TYPE {
                        tracing::warn!(arg, "trainer: an explosion type of 0 to 80");
                        return;
                    }
                    let Some(f) = vector_result(&crate::natives::call(base, GET_ENTITY_FORWARD_VECTOR, &[player[0], player[1]])) else {
                        tracing::warn!("trainer: no forward vector for the explosion");
                        return;
                    };
                    let d = EXPLOSION_AHEAD_M;
                    let at = [p[0] + f[0] * d, p[1] + f[1] * d, p[2] + f[2] * d];
                    let v = crate::natives::vector_cells(at[0], at[1], at[2]);
                    let one = u64::from(1.0f32.to_bits());
                    crate::natives::call(base, ADD_EXPLOSION, &[v[0], v[1], arg, one, 1, 0, one]);
                    tracing::info!(kind = arg, at = ?at, "trainer: explosion ahead");
                }
            }
            LAUNCH_VEHICLE => match using_vehicle(base, player) {
                Some(v) => {
                    set_velocity(base, v, [0.0, 0.0, LAUNCH_VEHICLE_MS]);
                    tracing::info!("trainer: vehicle launched");
                }
                None => tracing::warn!("trainer: not in a vehicle to launch"),
            },
            // Started at the end of this same hook call ([`waypoint_tick`]).
            TELEPORT_WAYPOINT => victory_gpu::native_asks::teleport_waypoint(),
            WARP_LAST_VEHICLE => warp_into_last_vehicle(base, player),
            UNDO_TELEPORT => {
                let t = target();
                let back = BEFORE_TELEPORT.lock().unwrap_or_else(|e| e.into_inner()).take();
                match (back, coords(base, t)) {
                    (Some(back), now) => {
                        if let Some(now) = now {
                            remember_before_teleport(now);
                        }
                        move_to(base, t, back);
                        tracing::info!(to = ?back, from = ?now, "trainer: teleport undone");
                    }
                    (None, _) => tracing::info!("trainer: no teleport to undo yet"),
                }
            }
            _ => {
                set_velocity(base, player, [0.0, 0.0, LAUNCH_PLAYER_MS]);
                tracing::info!("trainer: player launched");
            }
        }
    }
}

/// Runs action `id` (the asked RVA without [`ENGINE`]) with the player's handle.
///
/// # Safety
/// On the title's script thread between two natives; `base`/`size` the mapped image.
pub unsafe fn run(base: usize, size: usize, player: [u64; 2], id: usize, extra: &[u64]) {
    static LOGGED: AtomicUsize = AtomicUsize::new(0);
    let first = |n: usize| LOGGED.fetch_add(1, Ordering::Relaxed) < n;
    if (STEP_FORWARD..=WARP_LAST_VEHICLE).contains(&id) || id == UNDO_TELEPORT {
        // Natives only, no Z-ROX site: the natives hook already refuses another build.
        // SAFETY: the caller's promise (the script thread, the mapped image).
        unsafe { run_native_action(base, player, id, extra.first().copied().unwrap_or(0)) };
        return;
    }
    let ok = verified(base, size);
    if !ok.core {
        return;
    }
    if (CLOTHING_LIST..=CLOTHING_REMOVE).contains(&id) {
        let (hash, outfit) = (extra.first().copied().unwrap_or(0) as u32, extra.get(1).is_some_and(|&o| o != 0));
        // SAFETY: the caller's promise; `clothing` checks its own sites first.
        unsafe {
            match id {
                CLOTHING_LIST => crate::clothing::write_list(base, size),
                CLOTHING_EQUIP => crate::clothing::equip(base, size, hash, outfit),
                _ => crate::clothing::remove(base, size, hash, outfit),
            }
        }
        return;
    }
    if id == SKIP_CUTSCENE && !ok.cutscene {
        if first(40) {
            tracing::warn!("trainer: Skip Cutscene off, its sites differ (the other actions stay on)");
        }
        return;
    }
    let arg = extra.first().copied().unwrap_or(0);
    match id {
        // SAFETY: the image is verified and this is the script thread.
        GIVE_CASH => match unsafe { give_cash(base, arg) } {
            Ok(()) => tracing::info!(amount = arg, "trainer: cash given"),
            Err(why) => tracing::warn!(amount = arg, why, "trainer: cash not given"),
        },
        GIVE_ALL_WEAPONS => {
            // SAFETY: the image is verified.
            let Some(inv) = (unsafe { player_inventory(base) }) else {
                tracing::warn!("trainer: no player inventory for weapons");
                return;
            };
            // SAFETY: the player's inventory, just looked up; the script thread.
            let (all, given) = unsafe {
                set_carry(inv, true);
                let all = weapon_hashes(base);
                let given = all.iter().filter(|&&h| give_weapon(base, inv, h, arg as u32)).count();
                (all.len(), given)
            };
            tracing::info!(given, defined = all, ammo = arg, "trainer: weapons given (carry limits lifted)");
        }
        // SAFETY: the image is verified.
        CARRY => match unsafe { player_inventory(base) } {
            Some(inv) => {
                // SAFETY: the player's inventory, just looked up.
                unsafe { set_carry(inv, arg != 0) };
                if first(40) {
                    tracing::info!(lifted = arg != 0, "trainer: weapon carry limits");
                }
            }
            None => tracing::warn!("trainer: no player inventory for carry limits"),
        },
        // SAFETY: natives taking (f32) and () (Z-ROX `density`), on the script thread.
        NO_TRAFFIC => unsafe {
            if arg != 0 {
                let zero = u64::from(0.0f32.to_bits());
                crate::natives::call(base, SET_RANDOM_VEHICLE_DENSITY, &[zero]);
                crate::natives::call(base, SET_PARKED_VEHICLE_DENSITY, &[zero]);
            } else {
                crate::natives::call(base, RESET_RANDOM_VEHICLE_DENSITY, &[]);
                crate::natives::call(base, RESET_PARKED_VEHICLE_DENSITY, &[]);
            }
        },
        VEHICLE_REPAIR | VEHICLE_FLIP | VEHICLE_BOOST | VEHICLE_INVINCIBLE | VEHICLE_POWER => {
            let toggle = matches!(id, VEHICLE_INVINCIBLE | VEHICLE_POWER);
            // SAFETY: the image is verified.
            let Some(veh) = (unsafe { player_vehicle(base) }) else {
                // The toggles repeat every second, on foot too: log those a few times only.
                if !toggle || first(40) {
                    tracing::warn!(id, "trainer: not in a vehicle");
                }
                return;
            };
            // SAFETY: the player's vehicle, just looked up; the script thread.
            let done = unsafe {
                match id {
                    VEHICLE_REPAIR => {
                        repair_vehicle(base, veh);
                        true
                    }
                    VEHICLE_FLIP => flip_upright(base, veh),
                    VEHICLE_BOOST => arg <= MAX_BOOST && set_forward_speed(base, veh, arg as f32),
                    VEHICLE_INVINCIBLE => {
                        // Both: the natives from the start, Z-ROX's bits once the component exists.
                        let natives = set_vehicle_invincible_natives(base, veh, arg != 0);
                        set_vehicle_proof(base, veh, arg != 0) | natives
                    }
                    _ => {
                        set_vehicle_power(base, veh, if arg != 0 { POWER_PERCENT } else { 0.0 });
                        true
                    }
                }
            };
            if !toggle || first(40) {
                tracing::info!(id, arg, done, "trainer: vehicle action");
            }
        }
        RUN => {
            // SAFETY: the image is verified.
            let done = unsafe { set_run(base, if arg != 0 { FAST_RUN } else { 1.0 }) };
            if first(40) {
                tracing::info!(on = arg != 0, done, "trainer: fast run");
            }
        }
        SLOW => {
            // SAFETY: the image is verified; the script thread.
            let done = unsafe { set_time_scale(base, if arg != 0 { SLOW_MOTION } else { 1.0 }) };
            if first(40) {
                tracing::info!(on = arg != 0, done, "trainer: slow motion (refused while the game owns the time scale)");
            }
        }
        // SAFETY: the image is verified; the script thread.
        CLEAR_AREA if arg <= MAX_CLEAR => match unsafe { clear_area(base, arg as f32) } {
            Some((vehicles, peds)) => tracing::info!(radius = arg, vehicles, peds, "trainer: area cleared"),
            None => tracing::warn!("trainer: no player to clear around"),
        },
        SKIP_CUTSCENE => {
            // SAFETY: the image is verified; the script thread.
            let (playing, skipped) = unsafe { skip_cutscenes(base) };
            tracing::info!(playing, skipped, "trainer: cutscene skip");
        }
        _ if (PROOF..PROOF + DAMAGE_KINDS).contains(&id) => {
            let kind = (id - PROOF) as u64;
            let multiplier = u64::from(if arg != 0 { 0.0f32 } else { 1.0f32 }.to_bits());
            // SAFETY: (handle, u32 kind, f32), as Z-ROX calls it.
            unsafe { crate::natives::call(base, SET_PED_DAMAGE_TYPE_MULTIPLIER, &[player[0], player[1], kind, multiplier]) };
            if first(40) {
                tracing::info!(kind, on = arg != 0, "trainer: damage proof");
            }
        }
        _ => tracing::warn!(id = format_args!("{id:#x}"), "trainer: unknown action"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a_matches_the_reference_values() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn carry_lift_round_trips_and_ignores_strangers() {
        assert_eq!(unlifted(2), Some(2));
        assert_eq!(unlifted(2 + CARRY_LIFT), Some(2));
        assert_eq!(unlifted(-1), None);
        assert_eq!(unlifted(0x300), None);
    }

    #[test]
    fn action_ids_stay_clear_of_the_tag_bits() {
        let ids = [
            GIVE_CASH,
            GIVE_ALL_WEAPONS,
            CARRY,
            NO_TRAFFIC,
            VEHICLE_REPAIR,
            VEHICLE_FLIP,
            VEHICLE_BOOST,
            VEHICLE_INVINCIBLE,
            VEHICLE_POWER,
            RUN,
            SLOW,
            CLEAR_AREA,
            SKIP_CUTSCENE,
            STEP_FORWARD,
            STEP_UP,
            STEP_DOWN,
            SAVE_POSITION,
            GO_TO_POSITION,
            HEAL,
            KEEP_HEALTH_FULL,
            STOP_FIRES,
            EXPLOSION_AHEAD,
            LAUNCH_VEHICLE,
            LAUNCH_PLAYER,
            TELEPORT_WAYPOINT,
            WARP_LAST_VEHICLE,
            CLOTHING_LIST,
            CLOTHING_EQUIP,
            CLOTHING_REMOVE,
            UNDO_TELEPORT,
            PROOF + FALL,
        ];
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(id & (ENGINE | (1 << 63)), 0);
            assert!(!ids[..i].contains(id), "action {id} named twice");
        }
        const { assert!(UNDO_TELEPORT < PROOF) };
    }

    #[test]
    fn the_vehicle_site_loads_the_vehicle_global() {
        // `mov rdi, [rip + disp32]`: the 7 bytes' hash, and the global the displacement reaches.
        let bytes = [0x48, 0x8B, 0x3D, 0x30, 0x46, 0xB6, 0x07];
        let (rva, len, want) = PLAYER_VEHICLE_SITE;
        assert_eq!((len, fnv1a(&bytes)), (bytes.len(), want));
        let disp = i32::from_le_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]) as isize;
        assert_eq!((rva + len).wrapping_add_signed(disp), PLAYER_VEHICLE);
        assert!(SITES.iter().all(|s| s.1 != rva));
    }

    #[test]
    fn sites_are_named_once_and_inside_the_image() {
        for (i, (name, rva, len, _)) in SITES.iter().enumerate() {
            assert!(SITES[..i].iter().all(|s| s.1 != *rva), "{name} pinned twice");
            assert!(*len > 0 && rva + len < 0x0B06_D000, "{name} outside the image");
        }
    }

    #[test]
    fn headings_follow_the_zrox_convention() {
        // 0 north (+y), counter-clockwise: west is a quarter turn.
        assert_eq!(heading_of(0.0, 1.0), 0.0);
        assert!((heading_of(-1.0, 0.0) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!((heading_of(1.0, 0.0) + std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }

    #[test]
    fn packed_positions_add_their_cells() {
        assert_eq!(unpack_position([1.5, -2.0, 30.0], [2, -1]), [65.5, -34.0, 30.0]);
    }

    #[test]
    fn requests_land_inside_their_blocks() {
        let mut req = Block::<GIVE_REQ_SIZE>::new();
        req.put(GIVE_SLOT_HINT, SLOT_NONE);
        assert_eq!(&req.0[GIVE_SLOT_HINT..GIVE_SLOT_HINT + 4], &SLOT_NONE.to_le_bytes());
    }
}
