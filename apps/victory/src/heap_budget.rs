//! Room for a full-size scene in the supported Series X retail image (the
//! game, 1.0.2.1). With the scene drawn at the output's 3840x2160
//! (`VICTORY_DLSS_MODE=dlaa`, or `VICTORY_NATIVE_4K=1`) the title stops a
//! few seconds in at its out-of-memory break (+0x2219650): two of its memory
//! budgets are sized for the console's 2560x1440 scene, and both are
//! constants of the image, so telling the title of more memory changes
//! nothing. The two switches below make them bigger before the image is
//! mapped. Every place is checked against the stock image first: another
//! build is refused, not patched.
//!
//! Series S has budgets of its own beside them (the first table, the other
//! immediate), sized for its 1280x720 scene: a 1920x1080 one (DLAA on its
//! 1080p picture) stops at the same break, asking 0x882000 bytes of heap 2
//! (#663, #707, #710). `VICTORY_SERIES_S_1080P=1` makes both bigger there
//! (the two switches below, or [`SERIES_S_1080P_RT_HEAP_MB`] and the Series
//! X's scene pool unless they are set).
//!
//! 1. The render-target heap (`VICTORY_RT_HEAP_MB=<MB>`). The title makes
//!    nine heaps at start from one of two tables of sizes in its read-only
//!    data (+0x6186250: 0x50 bytes each, a total and then nine sizes; the
//!    second is the Series X's, 13,312 MB in all). Heap 2 of it (2,199 MB) is
//!    where the scene's render targets go (+0x1e1d4bd: committed at once,
//!    then handed to the allocator at +0x71c2808). A 3840x2160 scene has
//!    2.25 times the pixels and does not fit: the break is reached from
//!    +0x4fac3c0, which found no room for 2 MB or 32 MB. Heap 2 is made the
//!    size asked and the total raised by as much. On an RTX 5090: 6,000 MB
//!    still ran out, 8,000 MB runs, 12,000 MB upset the title's allocator.
//!
//! 2. The scene pool (`VICTORY_SCENE_POOL_MB=<MB>`). A second pool of
//!    64 KiB units (+0x1d488a0: 0x2c60 units, 710 MB, on Series X; reserved
//!    there and checked at +0x2473e83, whose `int3` at +0x2473e88 stopped a
//!    full-size start asking 1,357 MB of it once heap 2 had room). Its
//!    array of one 8-byte entry per unit lies in the title's data, sized
//!    for the stock count (+0x75eaee0): more units ran past it, over a
//!    lookup table's count at +0x760b030, which the next lookup read 60 MB
//!    past the image (an access violation at +0x5524010). So the array
//!    goes to a new zeroed section of its own, big enough, and the four
//!    places that take its address are pointed there, before the count is
//!    raised. 1,600 MB runs.

use anyhow::{Context, Result, ensure};
use victory_loader::PreparedImage;

use super::native_1440p::{RETAIL_BUILD, same};

/// The Series S's table: its total, then nine heap sizes (8,572 MB in all).
const SERIES_S_TABLE: u32 = 0x0618_6250;
/// The Series X's, right after it.
const SERIES_X_TABLE: u32 = SERIES_S_TABLE + 0x50;
const STOCK_TOTAL: u64 = 13_312 << 20;
const STOCK_RT_HEAP: u64 = 2_199 << 20;
const STOCK_S_TOTAL: u64 = 8_572 << 20;
const STOCK_S_RT_HEAP: u64 = 1_277 << 20;
/// Heap 2 for a 1920x1080 Series S scene when `VICTORY_RT_HEAP_MB` does not
/// say: the Series X's 2,199 MB is for a 2560x1440 one, and a bigger scene
/// took more than its share of pixels there (8,000 MB for 2.25 times them).
pub(super) const SERIES_S_1080P_RT_HEAP_MB: u64 = 3_072;

/// Each console's table, its stock total and its stock heap 2.
fn table(series_s: bool) -> (u32, u64, u64) {
    if series_s { (SERIES_S_TABLE, STOCK_S_TOTAL, STOCK_S_RT_HEAP) } else { (SERIES_X_TABLE, STOCK_TOTAL, STOCK_RT_HEAP) }
}

/// Heap 2's size in a table.
const fn rt_heap(table: u32) -> u32 {
    table + 8 + 2 * 8
}

/// `VICTORY_SERIES_S_1080P=1`: room for a 1920x1080 scene on Series S.
pub(super) fn series_s_1080p() -> bool {
    std::env::var("VICTORY_SERIES_S_1080P").as_deref() == Ok("1")
}

/// The size asked for (`VICTORY_RT_HEAP_MB`), if it is more than this
/// console's stock one and no more than 24 GB.
pub(super) fn rt_heap_asked(series_s: bool) -> Option<u64> {
    let mb: u64 = std::env::var("VICTORY_RT_HEAP_MB").ok()?.trim().parse().ok()?;
    let bytes = mb.checked_mul(1 << 20)?;
    (bytes > table(series_s).2 && mb <= 24 * 1024).then_some(bytes)
}

/// Patches `image`: this console's heap 2 is `bytes` long and its total
/// grows by as much.
pub(super) fn prepare_rt_heap(image: &mut PreparedImage, bytes: u64, series_s: bool) -> Result<()> {
    ensure!(
        image.original_hash.to_hex().as_str() == RETAIL_BUILD,
        "the render-target heap is only known for the retail build {RETAIL_BUILD}"
    );
    let (at, stock_total, stock_heap) = table(series_s);
    let total = u64::from_le_bytes(*field::<8>(image, at)?);
    let heap = u64::from_le_bytes(*field::<8>(image, rt_heap(at))?);
    ensure!(
        total == stock_total && heap == stock_heap,
        "the {} heap table is not the stock one (total {total:#x}, heap 2 {heap:#x})",
        if series_s { "Series S" } else { "Series X" }
    );
    ensure!(bytes > heap, "the render-target heap asked for is not bigger than the stock one");
    *field::<8>(image, rt_heap(at))? = bytes.to_le_bytes();
    *field::<8>(image, at)? = (total + (bytes - heap)).to_le_bytes();
    Ok(())
}

/// The two loads of the pool's unit count (`mov eax, <Series S>; mov esi,
/// <Series X>`, 10 bytes): the Series S count is bytes 1 to 4, the Series X
/// count its last four.
const SCENE_POOL_UNITS: u32 = 0x01d4_88ac;
const STOCK_SCENE_POOL: &str = "24ee573f2d52472e3a964bcf583618cb9f02f00ec4d9d98735fdab6bd3034a88";
/// The Series X's count (710 MB), which the per-unit array is sized for.
const STOCK_UNITS: u32 = 0x2c60;
/// The Series S's (297 MB).
const STOCK_S_UNITS: u32 = 0x1290;

/// `VICTORY_SCENE_POOL_MB=<MB>`: the pool's size, as its count of 64 KiB
/// units (more than this console's stock one, less than 4,096 MB).
pub(super) fn scene_pool_asked(series_s: bool) -> Option<u32> {
    let mb: u32 = std::env::var("VICTORY_SCENE_POOL_MB").ok()?.trim().parse().ok()?;
    let units = mb.checked_mul(16)?;
    (units > if series_s { STOCK_S_UNITS } else { STOCK_UNITS } && units <= 0xffff).then_some(units)
}

/// The Series S's scene pool for a 1920x1080 scene when
/// `VICTORY_SCENE_POOL_MB` does not say: the Series X's 710 MB, which the
/// title's own array already has room for.
pub(super) const SERIES_S_1080P_UNITS: u32 = STOCK_UNITS;

/// Patches `image`: this console's scene pool is `units` of 64 KiB. Past the
/// Series X's count its per-unit array moves to a section of its own, whose
/// RVA is returned; up to it, the title's own array has room (the Series X
/// runs with that many), and nothing moves.
pub(super) fn prepare_scene_pool(image: &mut PreparedImage, units: u32, series_s: bool) -> Result<Option<u32>> {
    ensure!(
        image.original_hash.to_hex().as_str() == RETAIL_BUILD,
        "the scene pool is only known for the retail build {RETAIL_BUILD}"
    );
    let (stock, count) = if series_s { (STOCK_S_UNITS, 1..5) } else { (STOCK_UNITS, 6..10) };
    ensure!(units > stock && units <= 0xffff, "the scene pool asked for is not bigger than the stock one");
    ensure!(same(&field::<10>(image, SCENE_POOL_UNITS)?[..], STOCK_SCENE_POOL), "unexpected scene pool unit counts");
    let array = if units > STOCK_UNITS { Some(relocate_unit_array(image, units)?) } else { None };
    field::<10>(image, SCENE_POOL_UNITS)?[count].copy_from_slice(&units.to_le_bytes());
    Ok(array)
}

/// The only four places that take the per-unit array's address, each a
/// 7-byte `lea reg, [rip+disp]` (its RVA and the stock bytes' hash): the
/// pool's allocation and check (three) and its reservation, which fills the
/// array. Nothing else in the code addresses the array or inside it (every
/// RIP-relative displacement of `.text` into its range was looked at).
const UNIT_ARRAY_LEAS: [(u32, &str); 4] = [
    (0x0247_3fa1, "b7518a48bc0007deaa9966263959502315c9561f0fbc5ef8bb2623f6f104ab2a"),
    (0x0247_4079, "16882fd85dc4b9c44488bb550045230deb00eadcb0221819e2a1b67b845321bb"),
    (0x0247_40ec, "4a927d3bf20744b6f3eb7094de6a6ac4fb05b379da6857c8e201b614de915c4a"),
    (0x05eb_278d, "91f9b4974217482cdbfa4505b428080afa2e8b1fb49d5e8b22983da0ef30bdf8"),
];

/// Points the four `lea`s at a new uninitialised section of `units` entries
/// and returns its RVA. Everything is checked before anything is written.
fn relocate_unit_array(image: &mut PreparedImage, units: u32) -> Result<u32> {
    for &(rva, stock) in &UNIT_ARRAY_LEAS {
        ensure!(same(&field::<7>(image, rva)?[..], stock), "the scene pool's array is not taken where the stock image takes it (+{rva:#x})");
    }
    let section = add_section(image, b".vicpool", units as usize * 8 + 0x1000)?;
    for &(rva, _) in &UNIT_ARRAY_LEAS {
        let disp = i32::try_from(i64::from(section) - (i64::from(rva) + 7)).context("the new array is out of reach")?;
        field::<7>(image, rva)?[3..7].copy_from_slice(&disp.to_le_bytes());
    }
    Ok(section)
}

/// Appends an uninitialised read-write section of at least `size` bytes
/// after the image's last one and returns its RVA. The Windows loader maps
/// it zeroed. Refused unless the headers have an empty slot for it and the
/// last section ends at the image's size.
fn add_section(image: &mut PreparedImage, name: &[u8; 8], size: usize) -> Result<u32> {
    const UNINITIALISED_READ_WRITE: u32 = 0xc000_0080;
    let b = &mut image.bytes;
    let u16_at = |b: &[u8], o: usize| b.get(o..o + 2).map(|v| u16::from_le_bytes([v[0], v[1]]));
    let u32_at = |b: &[u8], o: usize| b.get(o..o + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]));
    let short = "incomplete image headers";
    let pe = u32_at(b, 0x3c).context(short)? as usize;
    ensure!(b.get(pe..pe + 4) == Some(b"PE\0\0".as_slice()), "no PE header");
    let file = pe + 4;
    let count = usize::from(u16_at(b, file + 2).context(short)?);
    let optional = file + 20;
    ensure!(u16_at(b, optional) == Some(0x20b), "not a PE32+ image");
    let align = u32_at(b, optional + 32).context(short)?;
    ensure!(align.is_power_of_two(), "unexpected section alignment");
    let size_of_image_at = optional + 56;
    let headers = u32_at(b, optional + 60).context(short)? as usize;
    let table = optional + usize::from(u16_at(b, file + 16).context(short)?);
    let slot = table + count * 40;
    ensure!(slot + 40 <= headers && headers <= b.len(), "no room in the headers for another section");
    ensure!(b[slot..slot + 40].iter().all(|&x| x == 0), "the next section header slot is not empty");
    // Each section's virtual address plus its virtual size.
    let end = (0..count)
        .filter_map(|i| u32_at(b, table + i * 40 + 12)?.checked_add(u32_at(b, table + i * 40 + 8)?))
        .max()
        .context("no sections")?;
    let rva = end.checked_next_multiple_of(align).context("image too big")?;
    ensure!(Some(rva) == u32_at(b, size_of_image_at), "the last section does not end at the image's size");
    let virtual_size = u32::try_from(size).ok().and_then(|s| s.checked_next_multiple_of(align)).context("section too big")?;
    let new_size = rva.checked_add(virtual_size).context("image too big")?;
    b[slot..slot + 8].copy_from_slice(name);
    b[slot + 8..slot + 12].copy_from_slice(&virtual_size.to_le_bytes());
    b[slot + 12..slot + 16].copy_from_slice(&rva.to_le_bytes());
    // (No raw data: its size and pointer stay zero.)
    b[slot + 36..slot + 40].copy_from_slice(&UNINITIALISED_READ_WRITE.to_le_bytes());
    b[file + 2..file + 4].copy_from_slice(&u16::try_from(count + 1).context("too many sections")?.to_le_bytes());
    b[size_of_image_at..size_of_image_at + 4].copy_from_slice(&new_size.to_le_bytes());
    image.info.size_of_image = new_size;
    Ok(rva)
}

fn field<const N: usize>(image: &mut PreparedImage, rva: u32) -> Result<&mut [u8; N]> {
    let offset = image.info.rva_to_file_offset(rva).context("memory budget field missing")? as usize;
    image
        .bytes
        .get_mut(offset..offset + N)
        .context("incomplete memory budget field")?
        .try_into()
        .context("invalid memory budget field length")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retail() -> Option<Vec<u8>> {
        Some(std::fs::read(std::env::var_os("VICTORY_DISPLAY_PROFILE_TEST_IMAGE")?).unwrap())
    }

    /// With the retail executable named by `VICTORY_DISPLAY_PROFILE_TEST_IMAGE`
    /// (not part of the repository): heap 2 and the total grow by the same
    /// amount, and a patched image is refused; without it, nothing is checked.
    #[test]
    fn grows_the_render_target_heap() {
        let Some(bytes) = retail() else { return };
        for series_s in [false, true] {
            let (at, stock_total, stock_heap) = table(series_s);
            let mut image = victory_loader::prepare(&bytes).unwrap();
            prepare_rt_heap(&mut image, 8_000 << 20, series_s).unwrap();
            assert_eq!(u64::from_le_bytes(*field::<8>(&mut image, rt_heap(at)).unwrap()), 8_000 << 20);
            assert_eq!(u64::from_le_bytes(*field::<8>(&mut image, at).unwrap()), stock_total + (8_000 << 20) - stock_heap);
            // The other eight heaps, and the other console's table, are as they were.
            let mut fresh = victory_loader::prepare(&bytes).unwrap();
            let other = table(!series_s).0;
            for place in (0..10).filter(|&n| n != 0 && n != 3).map(|n| at + n * 8).chain((0..10).map(|n| other + n * 8)) {
                assert_eq!(field::<8>(&mut fresh, place).unwrap(), field::<8>(&mut image, place).unwrap());
            }
            assert!(prepare_rt_heap(&mut image, 9_000 << 20, series_s).is_err());
        }
    }

    /// With the retail executable (as above): Series S's stock budgets are
    /// the ones written down here.
    #[test]
    fn series_s_budgets_are_the_stock_ones() {
        let Some(bytes) = retail() else { return };
        let mut image = victory_loader::prepare(&bytes).unwrap();
        assert_eq!(u64::from_le_bytes(*field::<8>(&mut image, SERIES_S_TABLE).unwrap()), STOCK_S_TOTAL);
        assert_eq!(u64::from_le_bytes(*field::<8>(&mut image, rt_heap(SERIES_S_TABLE)).unwrap()), STOCK_S_RT_HEAP);
        assert_eq!(field::<10>(&mut image, SCENE_POOL_UNITS).unwrap()[1..5], STOCK_S_UNITS.to_le_bytes());
        // Up to the Series X's count nothing moves, and only the Series S count changes.
        let before = image.info.size_of_image;
        assert_eq!(prepare_scene_pool(&mut image, SERIES_S_1080P_UNITS, true).unwrap(), None);
        assert_eq!(image.info.size_of_image, before);
        let now = *field::<10>(&mut image, SCENE_POOL_UNITS).unwrap();
        assert_eq!(now[1..5], SERIES_S_1080P_UNITS.to_le_bytes());
        assert_eq!(now[6..], STOCK_UNITS.to_le_bytes());
    }

    /// With the retail executable (as above): the scene pool's count is the
    /// one asked, the four `lea`s name the new section, which is the image's
    /// last, zero-filled by the loader and big enough; the Series S count is
    /// untouched.
    #[test]
    fn grows_the_scene_pool() {
        let Some(bytes) = retail() else { return };
        let mut image = victory_loader::prepare(&bytes).unwrap();
        let before = image.info.size_of_image;
        let stock = *field::<10>(&mut image, SCENE_POOL_UNITS).unwrap();
        let units = 1_600 * 16;
        assert_eq!(prepare_scene_pool(&mut image, units, false).unwrap(), Some(before));
        let now = *field::<10>(&mut image, SCENE_POOL_UNITS).unwrap();
        assert_eq!(now[..6], stock[..6]);
        assert_eq!(now[6..], units.to_le_bytes());
        assert!(image.info.size_of_image >= before + units * 8);
        for (rva, _) in UNIT_ARRAY_LEAS {
            let lea = *field::<7>(&mut image, rva).unwrap();
            let disp = i32::from_le_bytes(lea[3..].try_into().unwrap());
            assert_eq!(rva.wrapping_add(7).wrapping_add_signed(disp), before);
        }
        // Patched once, the image is no longer the stock one: refused.
        assert!(prepare_scene_pool(&mut image, units, false).is_err());
    }

    /// With the retail executable (as above): a section is added after the
    /// image's last one, at the image's size rounded up to the section
    /// alignment, and the next one after it.
    #[test]
    fn adds_sections_after_the_last() {
        let Some(bytes) = retail() else { return };
        let mut image = victory_loader::prepare(&bytes).unwrap();
        let before = image.info.size_of_image;
        let rva = add_section(&mut image, b".victest", 0x2345).unwrap();
        assert_eq!(rva, before);
        assert_eq!(image.info.size_of_image, before + 0x3000);
        // The next one goes after it.
        assert_eq!(add_section(&mut image, b".victwo\0", 1).unwrap(), before + 0x3000);
    }
}
