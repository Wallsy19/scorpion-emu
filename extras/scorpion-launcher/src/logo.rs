//! The Scorpion logo, taken from the program's own icon (also used by the setup).

use eframe::egui;

static ICON: &[u8] = include_bytes!("../scorpion.ico");

/// The icon's picture `size` pixels wide (16, 24, 32, 48, 64, 128 or 256).
pub fn picture(size: usize) -> Option<egui::IconData> {
    let count = usize::from(u16::from_le_bytes([ICON[4], ICON[5]]));
    let number = |b: &[u8]| Some(u32::from_le_bytes(b.try_into().ok()?) as usize);
    // A width of 256 is written as 0.
    let e = (0..count).filter_map(|i| ICON.get(6 + 16 * i..22 + 16 * i)).find(|e| usize::from(e[0]) == size % 256)?;
    let (len, at) = (number(&e[8..12])?, number(&e[12..16])?);
    eframe::icon_data::from_png_bytes(ICON.get(at..at + len)?).ok()
}

/// The logo to draw in a window, about 48 points wide.
pub fn texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let p = picture(64)?;
    let image = egui::ColorImage::from_rgba_unmultiplied([p.width as usize, p.height as usize], &p.rgba);
    Some(ctx.load_texture("scorpion-logo", image, egui::TextureOptions::LINEAR))
}

/// `builder` with the logo as its window's icon.
pub fn on_window(builder: egui::ViewportBuilder) -> egui::ViewportBuilder {
    match picture(256) {
        Some(p) => builder.with_icon(p),
        None => builder,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_holds_every_size_asked_for() {
        for size in [16, 24, 32, 48, 64, 128, 256] {
            let p = super::picture(size).unwrap();
            assert_eq!((p.width as usize, p.height as usize, p.rgba.len()), (size, size, size * size * 4));
        }
        assert!(super::picture(20).is_none());
    }
}
