//! The title's 4K interface targets at half size for a 1080p output
//! (`VICTORY_UI_HALF=1`; off unless asked for).
//!
//! Whatever the output, the title draws its interface (start screen, menus,
//! HUD) into 3840x2160 RGBA8 targets and hands one to the display with each
//! present, which stretches it over the scene's plane ([`crate::compose`]).
//! With a plane of 1080 lines three of four of its pixels are thrown away
//! there, and each host copy takes 33 MB for what shows as 8.
//!
//! Here those copies are made 1920x1080, and what the title says in pixels
//! of the target is halved on its way to the host: viewports and scissors
//! ([`crate::draw`]), the rectangles of a clear, the plane's source
//! rectangle at the present. The flag is the host copy's own
//! ([`crate::resource::ui_halved`]), so no other target is touched. A copy
//! between a half copy and a whole one is left out by the check every
//! texture copy goes through, and said.
//!
//! The title asked for an interface of the output's size does not do this:
//! it lays the interface out in the target's pixels.
//!
//! From VODKA's pull request 944, a port of the larp project's 5694
//! (GPL-3.0-or-later), written anew for this tree.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

/// The title's interface target, and its half copy.
const FULL: (u64, u32) = (3840, 2160);
pub(crate) const HALF: (u64, u32) = (1920, 1080);
/// RGBA8 UNORM, and the family it is made in.
const FORMATS: [u32; 2] = [27, 28];
/// Render target and unordered access.
const TARGET_UNORDERED: u32 = 5;

/// Whether the interface's targets are made half size: asked for, and the
/// title renders for a display of no more than 1080 lines.
fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        if !std::env::var("VICTORY_UI_HALF").is_ok_and(|v| v.trim() == "1") {
            return false;
        }
        let (_, lines) = crate::dxgi::display_size();
        let fits = lines <= HALF.1;
        tracing::info!(lines, fits, "interface targets at half size (VICTORY_UI_HALF)");
        fits
    })
}

/// Whether any copy was made half size: nothing looks further while none is.
static ANY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn any() -> bool {
    ANY.load(std::sync::atomic::Ordering::Relaxed)
}

/// A copy was made half size.
pub(crate) fn made() {
    if !ANY.swap(true, std::sync::atomic::Ordering::Relaxed) {
        tracing::info!("an interface target was made 1920x1080 instead of 3840x2160 (VICTORY_UI_HALF)");
    }
}

/// Whether a texture of this description is an interface target.
fn is_interface(width: u64, height: u32, format: u32, flags: u32, mips: u32, samples: u32) -> bool {
    (width, height) == FULL && FORMATS.contains(&format) && flags & 7 == TARGET_UNORDERED && mips == 1 && samples <= 1
}

/// Whether the host copy of a texture of this description is made half
/// size.
pub(crate) fn wanted(width: u64, height: u32, format: u32, flags: u32, mips: u32, samples: u32) -> bool {
    // The size first: nearly every texture leaves there.
    is_interface(width, height, format, flags, mips, samples) && on()
}

/// A viewport of the whole target on the half copy.
pub(crate) fn viewport(v: &D3D12_VIEWPORT) -> D3D12_VIEWPORT {
    D3D12_VIEWPORT { TopLeftX: v.TopLeftX * 0.5, TopLeftY: v.TopLeftY * 0.5, Width: v.Width * 0.5, Height: v.Height * 0.5, ..*v }
}

/// A rectangle of the whole target on the half copy, rounded out: every
/// pixel it touched is touched.
pub(crate) fn rect(r: &RECT) -> RECT {
    let up = |v: i32| v.div_euclid(2) + v.rem_euclid(2);
    RECT { left: r.left.div_euclid(2), top: r.top.div_euclid(2), right: up(r.right), bottom: up(r.bottom) }
}

/// The rectangles of a clear as the host copy has them.
pub(crate) fn rects(rects: &[RECT]) -> Vec<RECT> {
    rects.iter().map(rect).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_interface_targets_are_halved() {
        assert!(is_interface(3840, 2160, 28, 5, 1, 1));
        // Depth, sRGB, no unordered access, levels, another size.
        assert!(!is_interface(3840, 2160, 19, 2, 1, 1));
        assert!(!is_interface(3840, 2160, 29, 5, 1, 1));
        assert!(!is_interface(3840, 2160, 28, 1, 1, 1));
        assert!(!is_interface(3840, 2160, 28, 5, 2, 1));
        assert!(!is_interface(1920, 1080, 28, 5, 1, 1));
    }

    #[test]
    fn viewports_and_rectangles_land_on_the_half_copy() {
        let v = viewport(&D3D12_VIEWPORT { TopLeftX: 100.0, TopLeftY: 50.0, Width: 3840.0, Height: 2160.0, MinDepth: 0.0, MaxDepth: 1.0 });
        assert_eq!((v.TopLeftX, v.TopLeftY, v.Width, v.Height, v.MaxDepth), (50.0, 25.0, 1920.0, 1080.0, 1.0));
        let r = rect(&RECT { left: 101, top: 7, right: 3001, bottom: 2160 });
        assert_eq!((r.left, r.top, r.right, r.bottom), (50, 3, 1501, 1080));
        // "No scissor" rectangles do not overflow.
        assert_eq!(rect(&RECT { left: 0, top: 0, right: i32::MAX, bottom: i32::MAX }).right, 1 << 30);
    }
}