//! Scorpion EMU: the F4 menu's clothing changer. The menu asks for it through the trainer
//! (`trainer.rs`, [`crate::trainer::CLOTHING_LIST`] to [`crate::trainer::CLOTHING_REMOVE`]):
//!
//! - the list: every outfit and clothing item the game holds for the character played, named
//!   as the game's wardrobe and shops name them, written to `clothing.tsv` in the victory home
//!   folder, which the menu reads (as it reads `vehicles.tsv`);
//! - putting one on, through the game's own equip call (streaming its asset first when it is
//!   not loaded, and putting it on when the stream is done);
//! - taking one off again.
//!
//! Ported from the jaxe project's trainer (GPL-3.0, the licence of this repository too): its
//! wardrobe functions and globals for this build, the layouts of the outfit and clothing
//! stores, the item database's UI tables and the wardrobe catalog, the order it names things
//! in, and the clothing category names it knows. As there, every function and global is
//! checked first against the bytes the jaxe project expects ([`SITES`]; we keep only an FNV-1a
//! hash of them, nothing of the game in the repository), and when one differs the clothing
//! changer turns off and nothing else does. Our own code: reads go through
//! `ReadProcessMemory`, so a pointer that went stale fails a read instead of faulting.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::trainer::{fnv1a, read_bytes};

// Globals (RVAs in the image), each pinned by a site below.
/// `CPed*` of the local player (pinned by the trainer's "FindPlayerPed" site).
const LOCAL_PLAYER_PED: usize = 0x0AB5_6E38;
/// The item database (the trainer's item registry; pinned by its "item registry read" site).
const ITEM_DATABASE: usize = 0x0ABB_75A0;
/// The outfit and clothing stores: a pointer to one store per clothing bucket, 0x30 apart
/// (pinned by the two store getters, which add or load them).
const OUTFIT_STORE: usize = 0x0AB5_6730;
const CLOTHING_STORE: usize = 0x0AB5_66C0;
/// The wardrobe catalog: the shops' and wardrobe's tree of categories (pinned by its getter).
const WARDROBE_CATALOG: usize = 0x0ABB_8E50;

// Functions.
const COPY_12_BYTES: usize = 0x00AC_0700;
const NOTHING: usize = 0x0000_4380;
const TEXT_GET_LOCALIZED: usize = 0x010F_BF80;
const PED_CLOTHING_BUCKET: usize = 0x0279_9490;
const PED_GENDER_COMPONENT: usize = 0x04E5_9150;
const CLOTHING_BUILD_ID: usize = 0x01A6_78A0;
const CLOTHING_IS_LOADED: usize = 0x0036_9730;
const CLOTHING_STREAM_ASYNC: usize = 0x007A_0E80;
const CLOTHING_EQUIP: usize = 0x019E_4E60;
const CLOTHING_REMOVE_ITEM: usize = 0x019E_50C0;
const CLOTHING_REMOVE_OUTFIT: usize = 0x027A_B790;
const OUTFIT_STORE_GET: usize = 0x03E4_ADE0;
const CLOTHING_STORE_GET: usize = 0x0026_A9E0;
const CATALOG_GET_CATEGORIES: usize = 0x03E9_B500;

/// (name, RVA, length, FNV-1a 64 of the bytes the jaxe project expects there).
const SITES: [(&str, usize, usize, u64); 14] = [
    ("copy 12 bytes", COPY_12_BYTES, 18, 0x6FC0_AEDC_934C_E97C),
    ("empty function", NOTHING, 1, 0xAF64_7E4C_8602_FFD2),
    ("localized text", TEXT_GET_LOCALIZED, 32, 0xB08C_DA18_E307_8BBA),
    ("ped clothing bucket", PED_CLOTHING_BUCKET, 44, 0xA70A_960D_4096_9A0D),
    ("clothing build id", CLOTHING_BUILD_ID, 48, 0x832D_B7FF_1F55_141C),
    ("clothing is loaded", CLOTHING_IS_LOADED, 32, 0x7354_E570_A5CE_8E87),
    ("clothing stream async", CLOTHING_STREAM_ASYNC, 48, 0x7218_381E_7D49_A63C),
    ("clothing equip", CLOTHING_EQUIP, 48, 0xB14D_813C_EF25_1B60),
    ("clothing remove item", CLOTHING_REMOVE_ITEM, 32, 0xBA9A_85CD_1ACC_459E),
    ("clothing remove outfit", CLOTHING_REMOVE_OUTFIT, 32, 0x8AC2_6649_CF52_B66A),
    ("outfit store (pins the outfit stores)", OUTFIT_STORE_GET, 18, 0xBABD_4BE5_5FF8_C218),
    ("clothing store (pins the clothing stores)", CLOTHING_STORE_GET, 32, 0x5FDC_CD3B_6747_5723),
    ("ped gender component", PED_GENDER_COMPONENT, 48, 0x2EE3_8A21_6D53_1FDD),
    ("wardrobe catalog (pins it)", CATALOG_GET_CATEGORIES, 48, 0x2347_A121_1329_1C8A),
];

// Offsets and values.
/// `CEntity`: the ECS entity id (`u32`), the model info, and in it the `u64` model hash.
const ENTITY_ID: usize = 0x9C;
const MODEL_INFO: usize = 0x20;
const MODEL_HASH: usize = 0x60;
/// Gender component: the flag byte, bit 3 set for a woman.
const GENDER_FLAGS: usize = 0x2B;
const GENDER_FEMALE: u8 = 8;
/// A store: `u32` count and the entries, which start with their `u32` hash.
const STORE_SIZE: usize = 0x30;
const STORE_COUNT: usize = 0x0C;
const STORE_ENTRIES: usize = 0x10;
const OUTFIT_SIZE: usize = 0x50;
/// A clothing entry: hash, parent's hash, and the category hash (0: the parent's).
const ITEM_SIZE: usize = 0x58;
const ITEM_PARENT: usize = 0x04;
const ITEM_CATEGORY: usize = 0x18;
const MAX_OUTFITS: usize = 32_768;
const MAX_ITEMS: usize = 65_536;
/// Item database tables: (pointer, `u16` count, entry size).
const DB_ITEMS: (usize, usize, usize) = (0x58, 0x60, 0x68);
const DB_BUNDLES: (usize, usize, usize) = (0x70, 0x78, 0x20);
const DB_ITEM_UI: (usize, usize, usize) = (0x110, 0x118, 0x30);
const DB_BUNDLE_UI: (usize, usize, usize) = (0x128, 0x130, 0x30);
/// UI label group kinds: the preferred name and the plain name.
const LABEL_PREFERRED: u32 = 0x00DC_A6E6;
const LABEL_NAME: u32 = 0x7318_6832;
/// The wardrobe catalog's roots for the man's and the woman's wardrobe.
const ROOT_MALE: u32 = 0x78A1_6518;
const ROOT_FEMALE: u32 = 0x18A9_3C8A;
/// Longest text read for a name, and the most unnamed entries listed.
const NAME_MAX: usize = 160;
const UNNAMED_OUTFITS: usize = 2048;
const UNNAMED_ITEMS: usize = 4000;
/// The stream kind the jaxe project passes.
const STREAM_KIND: u32 = 6;

/// Clothing category keys the game uses, as their `joaat` hashes (the keys themselves are the
/// jaxe project's list), and how the list names them.
const KNOWN_CATEGORIES: &[(u32, &str)] = &[
    (0x8453_3F51, "Head"),
    (0x864B_03AE, "Hair"),
    (0x44D2_709F, "Facial Hair"),
    (0x1950_75E9, "Facial Hair"),
    (0x973D_E809, "Hats"),
    (0x9925_C067, "Hats"),
    (0xF9AD_1A06, "Headwear"),
    (0x05CB_9F45, "Eyewear"),
    (0x05E4_7CA6, "Eyewear"),
    (0xFAF8_F32F, "Masks"),
    (0x7505_EF42, "Masks"),
    (0x3B67_65C5, "Neckwear"),
    (0x7EDD_389A, "Necklaces"),
    (0x8AC8_0303, "Earrings"),
    (0x7EA8_C1D8, "Tops"),
    (0x4C5D_D09A, "Tops"),
    (0x4DA2_C7F1, "Tops"),
    (0x74D6_FEC5, "Shirts"),
    (0xACF6_1FA2, "Jackets"),
    (0xA13F_4D28, "Coats"),
    (0xB871_9F3E, "Vests"),
    (0xE067_789F, "Dresses"),
    (0xAC41_B8DE, "Suits"),
    (0x410B_21A2, "Outfits"),
    (0x1D4C_528A, "Pants"),
    (0xDE08_EE07, "Bottoms"),
    (0x9173_11A8, "Shorts"),
    (0x4856_ABEB, "Skirts"),
    (0x1889_D3B0, "Footwear"),
    (0x0070_9F57, "Footwear"),
    (0xD7C6_BADD, "Shoes"),
    (0x777E_C6EF, "Boots"),
    (0xEABE_0032, "Gloves"),
    (0x446A_712A, "Watches"),
    (0x3611_681C, "Bracelets"),
    (0x3582_B8D4, "Rings"),
    (0x0199_13B4, "Bags"),
    (0x44ED_15BF, "Belts"),
    (0x79D7_DF96, "Accessories"),
    (0x6F3D_9CF4, "Underwear"),
    (0x70DD_E480, "Swimwear"),
    (0x53A1_EC2C, "Makeup"),
    (0x43D7_60CB, "Tattoos"),
    (0xAABE_8B83, "Head"),
    (0x51F8_D7D9, "Footwear"),
    (0x8012_F367, "Accessories"),
    (0xFFC6_7501, "Tops"),
    (0x43A6_C414, "Bottoms"),
    (0xCCA9_BF91, "Cosmetics"),
    (0xECF9_8EA0, "Hair"),
    (0xDC54_6A40, "Outfits"),
];

/// The image, for the stream callbacks.
static BASE: AtomicUsize = AtomicUsize::new(0);

/// The game's 12-byte clothing item id.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ItemId([u32; 3]);

/// A callback as the game's async calls take it: the capture, the function, the capture's
/// copier and its finisher.
#[repr(C)]
struct Closure {
    data: *const u8,
    invoke: usize,
    manage: usize,
    finish: usize,
}

#[cfg(test)]
fn joaat(s: &str) -> u32 {
    let mut h = 0u32;
    for b in s.bytes() {
        h = h.wrapping_add(u32::from(b.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    let mut x = [0u8; 8];
    x.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(x)
}

fn peek_u64(at: usize) -> Option<u64> {
    read_bytes(at, 8).map(|b| u64_at(&b, 0))
}

fn peek_u32(at: usize) -> Option<u32> {
    read_bytes(at, 4).map(|b| u32_at(&b, 0))
}

fn peek_u16(at: usize) -> Option<u16> {
    read_bytes(at, 2).map(|b| u16_at(&b, 0))
}

/// Whether the sites hold what the jaxe project expects (checked once), each that differs named.
fn verified(base: usize, size: usize) -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        let mut ok = true;
        for (name, rva, len, want) in SITES {
            let got = (rva + len <= size).then(|| read_bytes(base + rva, len)).flatten().map(|b| fnv1a(&b));
            if got != Some(want) {
                tracing::warn!(site = name, rva = format_args!("{rva:#x}"), readable = got.is_some(), "clothing: the title differs here; the clothing changer is off");
                ok = false;
            }
        }
        if ok {
            BASE.store(base, Ordering::Relaxed);
            tracing::info!(sites = SITES.len(), "clothing changer ready");
        }
        ok
    })
}

/// Text the game holds as a C string at `at`, at most [`NAME_MAX`] bytes.
fn c_string(at: usize) -> Option<String> {
    if at < 0x1_0000 {
        return None;
    }
    let mut out = Vec::new();
    while out.len() < NAME_MAX {
        // Small reads, so the end of a readable page does not fail the whole name.
        let piece = read_bytes(at + out.len(), 16)?;
        if let Some(end) = piece.iter().position(|&b| b == 0) {
            out.extend_from_slice(&piece[..end]);
            return Some(String::from_utf8_lossy(&out).into_owned());
        }
        out.extend_from_slice(&piece);
    }
    None
}

/// The game's text with its inline tags (`~s~`, `~n~` ...) taken out and the spaces tidied;
/// None when nothing is left or it reads NULL.
fn clean_text(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        if c == '~'
            && let Some(close) = rest[1..].find('~').filter(|&n| (1..=16).contains(&n))
        {
            if rest[1..1 + close].eq_ignore_ascii_case("n") {
                out.push(' ');
            }
            rest = &rest[close + 2..];
            continue;
        }
        out.push(if c.is_control() { ' ' } else { c });
        rest = &rest[c.len_utf8()..];
    }
    let tidy = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (!tidy.is_empty() && !tidy.eq_ignore_ascii_case("NULL")).then_some(tidy)
}

/// The game's text for `hash`, if it has one.
///
/// # Safety
/// `base` is the verified image; the script thread.
unsafe fn text(base: usize, hash: u32) -> Option<String> {
    if hash == 0 {
        return None;
    }
    // SAFETY: the verified function: (hash, 0) -> a C string or null.
    let at = unsafe {
        let get: extern "C" fn(u32, u32) -> usize = std::mem::transmute(base + TEXT_GET_LOCALIZED);
        get(hash, 0)
    };
    clean_text(&c_string(at)?)
}

fn known_category(hash: u32) -> Option<&'static str> {
    (hash != 0).then(|| KNOWN_CATEGORIES.iter().find_map(|&(key, label)| (key == hash).then_some(label))).flatten()
}

/// `count` entries of `size` bytes from the table whose pointer and `u16` count sit at
/// `(ptr, count)` in `object`.
fn table(object: usize, (ptr, count, size): (usize, usize, usize)) -> Vec<u8> {
    let (Some(at), Some(n)) = (peek_u64(object + ptr), peek_u16(object + count)) else { return Vec::new() };
    if at == 0 || n == 0 {
        return Vec::new();
    }
    read_bytes(at as usize, usize::from(n) * size).unwrap_or_default()
}

/// A UI entry of the item database: its title hash and its label groups (pointer, count).
type UiEntry = (u32, usize, u16);

/// What the item database says of items: their category and group hashes, and the UI entries
/// that name them.
struct ItemDb {
    categories: HashMap<u32, (u32, u32)>,
    bundle_ui_keys: HashMap<u32, u32>,
    item_ui: HashMap<u32, UiEntry>,
    bundle_ui: HashMap<u32, UiEntry>,
}

impl ItemDb {
    fn load(base: usize) -> Self {
        let mut db = Self { categories: HashMap::new(), bundle_ui_keys: HashMap::new(), item_ui: HashMap::new(), bundle_ui: HashMap::new() };
        let Some(at) = peek_u64(base + ITEM_DATABASE).filter(|&a| a != 0).map(|a| a as usize) else { return db };
        for e in table(at, DB_ITEMS).chunks_exact(DB_ITEMS.2) {
            if u32_at(e, 0) != 0 {
                db.categories.insert(u32_at(e, 0), (u32_at(e, 0x14), u32_at(e, 0x18)));
            }
        }
        for e in table(at, DB_BUNDLES).chunks_exact(DB_BUNDLES.2) {
            if u32_at(e, 0) != 0 && u32_at(e, 8) != 0 {
                db.bundle_ui_keys.insert(u32_at(e, 0), u32_at(e, 8));
            }
        }
        for (spec, into) in [(DB_ITEM_UI, &mut db.item_ui), (DB_BUNDLE_UI, &mut db.bundle_ui)] {
            for e in table(at, spec).chunks_exact(spec.2) {
                if u32_at(e, 0) != 0 {
                    into.insert(u32_at(e, 0), (u32_at(e, 8), u64_at(e, 0x10) as usize, u16_at(e, 0x18)));
                }
            }
        }
        db
    }

    /// The name of a UI entry: its preferred name, its plain name, its title, else the shortest
    /// short label of its other groups.
    ///
    /// # Safety
    /// `base` is the verified image; the script thread.
    unsafe fn ui_name(&self, base: usize, (title, groups, n): UiEntry) -> Option<String> {
        let (mut preferred, mut plain, mut others) = (0, 0, Vec::new());
        let n = usize::from(n).min(32);
        if groups != 0 && n > 0
            && let Some(raw) = read_bytes(groups, n * 0x18)
        {
            for g in raw.chunks_exact(0x18) {
                let (kind, hashes, count) = (u32_at(g, 0), u64_at(g, 8) as usize, u16_at(g, 0x10));
                let Some(first) = (hashes != 0 && count != 0).then(|| peek_u32(hashes)).flatten().filter(|&h| h != 0) else { continue };
                match kind {
                    LABEL_PREFERRED => {
                        preferred = first;
                        break;
                    }
                    LABEL_NAME if plain == 0 => plain = first,
                    _ => others.push(first),
                }
            }
        }
        // SAFETY: the caller's promise.
        unsafe {
            for h in [preferred, plain, title] {
                if let Some(s) = text(base, h) {
                    return Some(s);
                }
            }
            others.into_iter().filter_map(|h| text(base, h)).min_by_key(String::len).filter(|s| s.len() <= 72)
        }
    }

    /// # Safety
    /// `base` is the verified image; the script thread.
    unsafe fn name(&self, base: usize, key: u32) -> Option<String> {
        if key == 0 {
            return None;
        }
        let entries = [self.item_ui.get(&key), self.bundle_ui_keys.get(&key).and_then(|k| self.bundle_ui.get(k)), self.bundle_ui.get(&key)];
        // SAFETY: the caller's promise.
        entries.into_iter().flatten().find_map(|&e| unsafe { self.ui_name(base, e) })
    }

    /// A category's name: the database's, the game's text, else a known key's.
    ///
    /// # Safety
    /// `base` is the verified image; the script thread.
    unsafe fn category(&self, base: usize, hash: u32) -> Option<String> {
        // SAFETY: the caller's promise.
        unsafe { self.name(base, hash).or_else(|| text(base, hash)) }.or_else(|| known_category(hash).map(str::to_owned))
    }
}

/// The wardrobe catalog read: each item's category as the wardrobe and shops show it, and
/// which items are in the man's and the woman's wardrobe.
#[derive(Default)]
struct Catalog {
    categories: HashMap<u32, String>,
    male: HashSet<u32>,
    female: HashSet<u32>,
}

impl Catalog {
    /// # Safety
    /// `base` is the verified image; the script thread.
    unsafe fn load(base: usize, db: &ItemDb, female: Option<bool>) -> Self {
        let mut cat = Self::default();
        let Some(at) = peek_u64(base + WARDROBE_CATALOG).filter(|&a| a != 0).map(|a| a as usize) else { return cat };
        let roots = table(at, (0x10, 0x18, 0x28));
        let mut order: Vec<&[u8]> = roots.chunks_exact(0x28).collect();
        // The character's own wardrobe first, so its categories win.
        let own = match female {
            Some(true) => ROOT_FEMALE,
            Some(false) => ROOT_MALE,
            None => 0,
        };
        order.sort_by_key(|r| match u32_at(r, 0) {
            k if k == own => 0u8,
            ROOT_MALE | ROOT_FEMALE => 1,
            _ => 2,
        });
        let mut seen = HashSet::new();
        for r in order {
            let root = u32_at(r, 0);
            // SAFETY: the caller's promise.
            let label = unsafe { db.category(base, root) };
            cat.record(u64_at(r, 0x18) as usize, usize::from(u16_at(r, 0x20)).min(4096), root, label.as_deref());
            let children = usize::from(u16_at(r, 0x10)).min(512);
            if let Some(raw) = (children > 0).then(|| read_bytes(u64_at(r, 8) as usize, children * 8)).flatten() {
                for c in raw.chunks_exact(8) {
                    // SAFETY: the caller's promise.
                    unsafe { cat.walk(base, db, u64_at(c, 0) as usize, root, label.as_deref(), 0, &mut seen) };
                }
            }
        }
        cat
    }

    fn record(&mut self, items: usize, n: usize, root: u32, label: Option<&str>) {
        let Some(raw) = (items != 0 && n > 0).then(|| read_bytes(items, n * 0x18)).flatten() else { return };
        for e in raw.chunks_exact(0x18) {
            let item = u32_at(e, 0);
            if item == 0 {
                continue;
            }
            match root {
                ROOT_MALE => _ = self.male.insert(item),
                ROOT_FEMALE => _ = self.female.insert(item),
                _ => {}
            }
            if let Some(l) = label {
                self.categories.entry(item).or_insert_with(|| l.to_owned());
            }
        }
    }

    /// # Safety
    /// `base` is the verified image; the script thread.
    #[allow(clippy::too_many_arguments)]
    unsafe fn walk(&mut self, base: usize, db: &ItemDb, node: usize, root: u32, parent: Option<&str>, depth: usize, seen: &mut HashSet<usize>) {
        if node == 0 || depth > 8 || !seen.insert(node) {
            return;
        }
        let Some(h) = read_bytes(node, 0x34) else { return };
        // SAFETY: the caller's promise.
        let own = unsafe {
            db.category(base, u32_at(&h, 0))
                .or_else(|| text(base, u32_at(&h, 4)))
                .or_else(|| text(base, u32_at(&h, 8)))
                .or_else(|| text(base, u32_at(&h, 0xC)))
        };
        let label = own.as_deref().or(parent);
        self.record(u64_at(&h, 0x28) as usize, usize::from(u16_at(&h, 0x30)).min(4096), root, label);
        let subs = usize::from(u16_at(&h, 0x20)).min(512);
        if let Some(raw) = (subs > 0).then(|| read_bytes(u64_at(&h, 0x18) as usize, subs * 8)).flatten() {
            for c in raw.chunks_exact(8) {
                // SAFETY: the caller's promise.
                unsafe { self.walk(base, db, u64_at(c, 0) as usize, root, label, depth + 1, seen) };
            }
        }
    }

    /// Whether `hash` is only in the other character's wardrobe.
    fn other_characters(&self, hash: u32, female: Option<bool>) -> bool {
        let (own, other) = match female {
            Some(true) => (&self.female, &self.male),
            Some(false) => (&self.male, &self.female),
            None => return false,
        };
        !own.is_empty() && other.contains(&hash) && !own.contains(&hash)
    }
}

/// One row of `clothing.tsv`.
struct Entry {
    outfit: bool,
    category: String,
    name: String,
    hash: u32,
}

/// The player's ped, its clothing bucket (which store is theirs) and whether it is a woman.
///
/// # Safety
/// `base` is the verified image; the script thread.
unsafe fn character(base: usize) -> Option<(usize, u8, Option<bool>)> {
    let ped = peek_u64(base + LOCAL_PLAYER_PED).filter(|&p| p != 0)? as usize;
    let model = peek_u64(ped + MODEL_INFO).filter(|&m| m != 0)? as usize;
    let hash = peek_u64(model + MODEL_HASH)?;
    let id = peek_u32(ped + ENTITY_ID)?;
    // SAFETY: the verified functions: (u64 model hash) -> bucket; (entity id) -> component or null.
    unsafe {
        let bucket: extern "C" fn(u64) -> u8 = std::mem::transmute(base + PED_CLOTHING_BUCKET);
        let gender: extern "C" fn(u32) -> usize = std::mem::transmute(base + PED_GENDER_COMPONENT);
        let comp = gender(id);
        let female = (comp != 0).then(|| read_bytes(comp + GENDER_FLAGS, 1)).flatten().map(|b| b[0] & GENDER_FEMALE != 0);
        Some((ped, bucket(hash) & 1, female))
    }
}

/// A store's entries (`size` bytes each) for `bucket`.
fn store(base: usize, global: usize, bucket: u8, size: usize, most: usize) -> Vec<u8> {
    let Some(root) = peek_u64(base + global).filter(|&r| r != 0).map(|r| r as usize) else { return Vec::new() };
    let at = root + usize::from(bucket) * STORE_SIZE;
    let n = peek_u32(at + STORE_COUNT).unwrap_or(0) as usize;
    let Some(entries) = peek_u64(at + STORE_ENTRIES).filter(|&e| e != 0) else { return Vec::new() };
    if n == 0 {
        return Vec::new();
    }
    read_bytes(entries as usize, n.min(most) * size).unwrap_or_default()
}

/// Every outfit and item for the character played, named.
///
/// # Safety
/// `base` is the verified image; the script thread.
unsafe fn entries(base: usize) -> Option<(Vec<Entry>, u8, Option<bool>)> {
    // SAFETY: the caller's promise, throughout.
    unsafe {
        let (_, bucket, female) = character(base)?;
        let db = ItemDb::load(base);
        let catalog = Catalog::load(base, &db, female);
        let (mut named, mut unnamed) = ((Vec::new(), Vec::new()), (Vec::new(), Vec::new()));
        let mut seen = HashSet::new();
        for e in store(base, OUTFIT_STORE, bucket, OUTFIT_SIZE, MAX_OUTFITS).chunks_exact(OUTFIT_SIZE) {
            let hash = u32_at(e, 0);
            if hash == 0 || !seen.insert(hash) || catalog.other_characters(hash, female) {
                continue;
            }
            let category = catalog.categories.get(&hash).cloned().unwrap_or_else(|| "Outfits".into());
            match db.name(base, hash).or_else(|| text(base, hash)) {
                Some(name) => named.0.push(Entry { outfit: true, category, name, hash }),
                None if unnamed.0.len() < UNNAMED_OUTFITS => {
                    let name = format!("Outfit {:03} ({hash:08X})", unnamed.0.len() + 1);
                    unnamed.0.push(Entry { outfit: true, category, name, hash });
                }
                None => {}
            }
        }
        let raw = store(base, CLOTHING_STORE, bucket, ITEM_SIZE, MAX_ITEMS);
        // An entry with no category takes its parent's (as the game's own lookup walks up).
        let mut tree = HashMap::new();
        let mut order = Vec::new();
        for e in raw.chunks_exact(ITEM_SIZE) {
            let hash = u32_at(e, 0);
            if hash != 0 && tree.insert(hash, (u32_at(e, ITEM_PARENT), u32_at(e, ITEM_CATEGORY))).is_none() {
                order.push(hash);
            }
        }
        let inherited = |mut at: u32| {
            for _ in 0..16 {
                let Some(&(parent, cat)) = tree.get(&at) else { break };
                if cat != 0 {
                    return cat;
                }
                if parent == 0 || parent == at {
                    break;
                }
                at = parent;
            }
            0
        };
        for hash in order {
            if catalog.other_characters(hash, female) {
                continue;
            }
            let cat = inherited(hash);
            let (db_cat, db_group) = db.categories.get(&hash).copied().unwrap_or((0, 0));
            let category = catalog
                .categories
                .get(&hash)
                .cloned()
                .or_else(|| db.category(base, cat))
                .or_else(|| db.category(base, db_cat))
                .or_else(|| db.category(base, db_group))
                .unwrap_or_else(|| if cat != 0 { format!("Slot {cat:08X}") } else { "Other".into() });
            match db.name(base, hash).or_else(|| text(base, hash)) {
                Some(name) => named.1.push(Entry { outfit: false, category, name, hash }),
                None if unnamed.1.len() < UNNAMED_ITEMS => {
                    let name = format!("{category} {:03} ({hash:08X})", unnamed.1.len() + 1);
                    unnamed.1.push(Entry { outfit: false, category, name, hash });
                }
                None => {}
            }
        }
        tracing::info!(
            bucket,
            ?female,
            outfits_named = named.0.len(),
            outfits_unnamed = unnamed.0.len(),
            items_named = named.1.len(),
            items_unnamed = unnamed.1.len(),
            catalog_items = catalog.categories.len(),
            "clothing: the game's lists read"
        );
        // The named ones when there are any (as the jaxe project does), else the unnamed.
        let mut outfits = if named.0.is_empty() { unnamed.0 } else { named.0 };
        let mut items = if named.1.is_empty() { unnamed.1 } else { named.1 };
        outfits.sort_by_cached_key(|e| (e.name.to_lowercase(), e.hash));
        items.sort_by_cached_key(|e| (e.category.to_lowercase(), e.name.to_lowercase(), e.hash));
        outfits.append(&mut items);
        number_repeats(&mut outfits);
        Some((outfits, bucket, female))
    }
}

/// Adds " (2)", " (3)" ... to entries whose kind, category and name repeat an earlier one's.
fn number_repeats(entries: &mut [Entry]) {
    let mut seen: HashMap<(bool, String, String), usize> = HashMap::new();
    for e in entries.iter_mut() {
        let n = seen.entry((e.outfit, e.category.to_lowercase(), e.name.to_lowercase())).or_insert(0);
        *n += 1;
        if *n > 1 {
            e.name = format!("{} ({n})", e.name);
        }
    }
}

/// `clothing.tsv`: a header, then kind (`outfit` or `item`), category, name, hash (hex).
fn tsv(entries: &[Entry]) -> String {
    let field = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let mut out = String::from("kind\tcategory\tname\thash\n");
    for e in entries {
        out.push_str(&format!("{}\t{}\t{}\t{:08X}\n", if e.outfit { "outfit" } else { "item" }, field(&e.category), field(&e.name), e.hash));
    }
    out
}

/// Writes `clothing.tsv` for the character played, in the victory home folder.
///
/// # Safety
/// `base`/`size` the mapped image; the script thread.
pub(crate) unsafe fn write_list(base: usize, size: usize) {
    if !verified(base, size) {
        return;
    }
    let Some(home) = std::env::var_os("VICTORY_HOME").filter(|h| !h.is_empty()) else {
        tracing::warn!("clothing: no VICTORY_HOME to write clothing.tsv into");
        return;
    };
    let started = std::time::Instant::now();
    // SAFETY: verified; the caller's promise.
    let Some((list, bucket, female)) = (unsafe { entries(base) }) else {
        tracing::warn!("clothing: no player to list clothing for");
        return;
    };
    let path = std::path::PathBuf::from(home).join("clothing.tsv");
    let categories: BTreeSet<&str> = list.iter().filter(|e| !e.outfit).map(|e| e.category.as_str()).collect();
    match std::fs::write(&path, tsv(&list)) {
        Ok(()) => tracing::info!(
            path = %path.display(),
            rows = list.len(),
            categories = categories.len(),
            bucket,
            ?female,
            ms = started.elapsed().as_millis() as u64,
            "clothing: clothing.tsv written"
        ),
        Err(e) => tracing::warn!(path = %path.display(), error = %e, "clothing: clothing.tsv not written"),
    }
}

/// Puts the item on the ped now; whether the game took it.
///
/// # Safety
/// `base` is the verified image, `ped` live; the game's thread.
unsafe fn equip_now(base: usize, ped: usize, id: &ItemId) -> bool {
    let (ok, failed) = ([0u64; 4], [0u64; 4]);
    // SAFETY: the verified equip: (ped, id, 1 = now, 0, callbacks none).
    unsafe {
        let equip: extern "C" fn(usize, *const ItemId, u8, usize, *const [u64; 4], *const [u64; 4]) -> u8 = std::mem::transmute(base + CLOTHING_EQUIP);
        equip(ped, id, 1, 0, &ok, &failed) != 0
    }
}

/// Called by the game when an item's asset has streamed in: puts it on the player.
extern "C" fn streamed(id: *const ItemId) {
    let _ = std::panic::catch_unwind(|| {
        let base = BASE.load(Ordering::Relaxed);
        let Some(ped) = (base != 0 && !id.is_null()).then(|| peek_u64(base + LOCAL_PLAYER_PED)).flatten().filter(|&p| p != 0) else { return };
        // SAFETY: the game's 12-byte copy of our capture; the verified image (BASE is set only then).
        let (id, on) = unsafe { (*id, equip_now(base, ped as usize, &*id)) };
        tracing::info!(hash = format_args!("{:08X}", id.0[0]), on, "clothing: streamed in and put on");
    });
}

/// Called by the game when an item's asset could not be streamed.
extern "C" fn stream_failed(id: *const ItemId) {
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: the game's 12-byte copy of our capture.
        let hash = if id.is_null() { 0 } else { unsafe { (*id).0[0] } };
        tracing::warn!(hash = format_args!("{hash:08X}"), "clothing: the game could not stream it in");
    });
}

/// Puts on the outfit or item `hash` (an outfit when `outfit`).
///
/// # Safety
/// `base`/`size` the mapped image; the script thread.
pub(crate) unsafe fn equip(base: usize, size: usize, hash: u32, outfit: bool) {
    if !verified(base, size) {
        return;
    }
    // SAFETY: verified; the caller's promise, throughout.
    unsafe {
        let Some((ped, bucket, _)) = character(base) else {
            tracing::warn!("clothing: no player to dress");
            return;
        };
        let mut id = ItemId::default();
        let build: extern "C" fn(*mut ItemId, u32, u32) -> *mut ItemId = std::mem::transmute(base + CLOTHING_BUILD_ID);
        build(&mut id, hash, u32::from(bucket));
        if id.0[0] == 0 {
            tracing::warn!(hash = format_args!("{hash:08X}"), outfit, bucket, "clothing: not for this character");
            return;
        }
        let loaded: extern "C" fn(*const ItemId) -> u8 = std::mem::transmute(base + CLOTHING_IS_LOADED);
        if loaded(&id) != 0 {
            let on = equip_now(base, ped, &id);
            tracing::info!(hash = format_args!("{hash:08X}"), outfit, on, "clothing: put on");
            return;
        }
        // The game copies the 12-byte capture before the call returns.
        let callback = |invoke: usize| Closure { data: (&id as *const ItemId).cast(), invoke, manage: base + COPY_12_BYTES, finish: base + NOTHING };
        let as_address = |f: extern "C" fn(*const ItemId)| f as usize;
        let (on_ok, on_fail) = (callback(as_address(streamed)), callback(as_address(stream_failed)));
        let mut queued = ItemId::default();
        let context = [0u64; 2];
        let stream: extern "C" fn(*mut ItemId, *const ItemId, u32, *const [u64; 2], *const Closure, *const Closure) =
            std::mem::transmute(base + CLOTHING_STREAM_ASYNC);
        stream(&mut queued, &id, STREAM_KIND, &context, &on_ok, &on_fail);
        if queued.0[0] == 0 {
            tracing::warn!(hash = format_args!("{hash:08X}"), outfit, "clothing: the game would not stream it in");
        } else {
            tracing::info!(hash = format_args!("{hash:08X}"), outfit, "clothing: streaming it in, to put on when loaded");
        }
    }
}

/// Takes off the outfit or item `hash`.
///
/// # Safety
/// `base`/`size` the mapped image; the script thread.
pub(crate) unsafe fn remove(base: usize, size: usize, hash: u32, outfit: bool) {
    if !verified(base, size) {
        return;
    }
    // SAFETY: verified; the caller's promise; (ped id, hash[, 0]) as the jaxe project calls them.
    unsafe {
        let Some(id) = peek_u64(base + LOCAL_PLAYER_PED).filter(|&p| p != 0).and_then(|p| peek_u32(p as usize + ENTITY_ID)) else {
            tracing::warn!("clothing: no player to undress");
            return;
        };
        if outfit {
            let take_off: extern "C" fn(u32, u32) = std::mem::transmute(base + CLOTHING_REMOVE_OUTFIT);
            take_off(id, hash);
        } else {
            let take_off: extern "C" fn(u32, u32, u32) = std::mem::transmute(base + CLOTHING_REMOVE_ITEM);
            take_off(id, hash, 0);
        }
        tracing::info!(hash = format_args!("{hash:08X}"), outfit, "clothing: taken off");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joaat_matches_the_known_hashes() {
        // Weather hashes the menu already uses.
        assert_eq!(joaat("SUNNY"), 0x614A_1F91);
        assert_eq!(joaat("overcast"), 0xBB89_8D2D);
        assert_eq!(known_category(joaat("HEAD")), Some("Head"));
        assert_eq!(known_category(0), None);
    }

    #[test]
    fn game_text_loses_its_tags() {
        assert_eq!(clean_text("~s~Denim  Jacket~n~Blue").as_deref(), Some("Denim Jacket Blue"));
        assert_eq!(clean_text("NULL"), None);
        assert_eq!(clean_text("~h~"), None);
        assert_eq!(clean_text("5~ off").as_deref(), Some("5~ off"));
    }

    #[test]
    fn repeats_are_numbered_and_the_tsv_holds_one_row_each() {
        let e = |outfit, name: &str| Entry { outfit, category: "Tops".into(), name: name.into(), hash: 0xAB };
        let mut list = vec![e(false, "Tee"), e(false, "Tee"), e(true, "Tee")];
        number_repeats(&mut list);
        assert_eq!(list.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Tee", "Tee (2)", "Tee"]);
        list[0].name = "A\tB".into();
        let t = tsv(&list);
        assert_eq!(t.lines().count(), 4);
        assert_eq!(t.lines().nth(1), Some("item\tTops\tA B\t000000AB"));
    }

    #[test]
    fn sites_are_named_once() {
        for (i, (name, rva, len, _)) in SITES.iter().enumerate() {
            assert!(SITES[..i].iter().all(|s| s.1 != *rva), "{name} pinned twice");
            assert!(*len > 0);
        }
    }
}
