//! The pictures of the achievements kept on this PC (`crate::achievements`):
//! the list (F6) and the unlock notice, in Scorpion's own look: amber on
//! graphite, hexagon badges, the panel's dot letters (with small letters
//! of their own here). Painted on the CPU in dots, each dot `scale` pixels
//! square, and copied onto the frame by `panel::Trophies`.

use windows::Win32::Graphics::Dxgi::Common::*;

use super::font::glyph;
use crate::achievements::{Overview, Shown};

type Rgb = [u8; 3];

const PANEL: Rgb = [17, 18, 22];
const HEAD: Rgb = [22, 23, 28];
const CARD: Rgb = [28, 30, 36];
const CARD_DONE: Rgb = [38, 32, 22];
const AMBER: Rgb = [255, 176, 32];
const AMBER_DIM: Rgb = [140, 96, 22];
const WHITE: Rgb = [238, 238, 240];
const SOFT: Rgb = [206, 208, 214];
const GREY: Rgb = [140, 145, 154];
const TRACK: Rgb = [52, 55, 63];
const LINE: Rgb = [44, 46, 54];

/// The list's size in dots, and its achievements per page (two columns).
pub(super) const LIST: (u32, u32) = (600, 352);
pub(super) const PER_PAGE: usize = 12;
const PAD: i32 = 10;
const COLUMNS: i32 = 2;
const ROWS: i32 = 6;
const CARD_H: i32 = 38;
const GAP: i32 = 6;
const GRID_TOP: i32 = 64;

/// The notice's size in dots.
pub(super) const TOAST: (u32, u32) = (300, 52);

/// A picture in dots.
pub(super) struct Canvas {
    w: i32,
    h: i32,
    px: Vec<Rgb>,
}

impl Canvas {
    fn new((w, h): (u32, u32), fill: Rgb) -> Canvas {
        Canvas { w: w as i32, h: h as i32, px: vec![fill; (w * h) as usize] }
    }

    fn put(&mut self, x: i32, y: i32, c: Rgb) {
        if (0..self.w).contains(&x) && (0..self.h).contains(&y) {
            self.px[(y * self.w + x) as usize] = c;
        }
    }

    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.put(xx, yy, c);
            }
        }
    }

    /// A rectangle with its corners rounded by `r` dots.
    fn round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: Rgb) {
        for yy in 0..h {
            for xx in 0..w {
                let cx = if xx < r { r - xx } else if xx >= w - r { xx - (w - r - 1) } else { 0 };
                let cy = if yy < r { r - yy } else if yy >= h - r { yy - (h - r - 1) } else { 0 };
                if cx > 0 && cy > 0 && (cx - 1) * (cx - 1) + (cy - 1) * (cy - 1) > r * r {
                    continue;
                }
                self.put(x + xx, y + yy, c);
            }
        }
    }

    /// A bar of `w` x `h` dots, `percent` of it lit.
    fn bar(&mut self, x: i32, y: i32, w: i32, h: i32, percent: u8, lit: Rgb) {
        self.rect(x, y, w, h, TRACK);
        let done = (w * i32::from(percent) + 50) / 100;
        self.rect(x, y, done, h, lit);
    }

    /// A flat-topped hexagon of radius `r` around (`cx`, `cy`): filled, or its rim `rim` dots wide.
    fn hexagon(&mut self, cx: f32, cy: f32, r: f32, rim: Option<f32>, c: Rgb) {
        let inside = |dx: f32, dy: f32, r: f32| {
            let h = r * 0.866;
            dy.abs() <= h && dx.abs() * 0.866 + dy.abs() * 0.5 <= h
        };
        for y in (cy - r) as i32 - 1..=(cy + r) as i32 + 1 {
            for x in (cx - r) as i32 - 1..=(cx + r) as i32 + 1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                if inside(dx, dy, r) && rim.is_none_or(|rim| !inside(dx, dy, r - rim)) {
                    self.put(x, y, c);
                }
            }
        }
    }

    /// A tick in a badge of radius `r` around (`cx`, `cy`).
    fn tick(&mut self, cx: f32, cy: f32, r: f32, c: Rgb) {
        let s = r / 13.0;
        let points = [(-6.0 * s, 0.0), (-2.0 * s, 4.5 * s), (6.5 * s, -5.0 * s)];
        let near = |px: f32, py: f32, (ax, ay): (f32, f32), (bx, by): (f32, f32)| {
            let (vx, vy, wx, wy) = (bx - ax, by - ay, px - ax, py - ay);
            let t = ((wx * vx + wy * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
            let (qx, qy) = (wx - t * vx, wy - t * vy);
            (qx * qx + qy * qy).sqrt() <= 1.4 * s.max(1.0)
        };
        for y in (cy - r) as i32..=(cy + r) as i32 {
            for x in (cx - r) as i32..=(cx + r) as i32 {
                let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                if near(px, py, points[0], points[1]) || near(px, py, points[1], points[2]) {
                    self.put(x, y, c);
                }
            }
        }
    }

    /// A ring from `inner` to `outer` dots around (`cx`, `cy`), `percent` of it lit clockwise from the top.
    fn ring(&mut self, cx: f32, cy: f32, inner: f32, outer: f32, percent: u8) {
        for y in (cy - outer) as i32 - 1..=(cy + outer) as i32 + 1 {
            for x in (cx - outer) as i32 - 1..=(cx + outer) as i32 + 1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = (dx * dx + dy * dy).sqrt();
                if d < inner || d > outer {
                    continue;
                }
                let turn = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                self.put(x, y, if turn * 100.0 < f32::from(percent) { AMBER } else { TRACK });
            }
        }
    }

    /// `text` with its upper left corner at (`x`, `y`), each dot of a letter `size` dots square.
    fn text(&mut self, x: i32, y: i32, text: &str, c: Rgb, size: i32) {
        for (i, ch) in text.chars().enumerate() {
            let rows = letter(ch);
            let left = x + i as i32 * 6 * size;
            for (row, bits) in rows.iter().enumerate() {
                for col in 0..5 {
                    if bits >> (4 - col) & 1 != 0 {
                        self.rect(left + col * size, y + row as i32 * size, size, size, c);
                    }
                }
            }
        }
    }

    /// As [`Canvas::text`], its right edge at `right`.
    fn text_right(&mut self, right: i32, y: i32, text: &str, c: Rgb, size: i32) {
        self.text(right - width(text, size), y, text, c, size);
    }

    /// The picture as the bytes of `format`, each dot `scale` pixels square, rows `pitch` bytes apart.
    pub(super) fn encode(&self, format: DXGI_FORMAT, scale: u32, pitch: usize) -> Option<Vec<u8>> {
        let (bytes, encode) = encoder(format)?;
        let scale = scale as usize;
        let (w, h) = (self.w as usize, self.h as usize);
        let mut out = vec![0; pitch * h * scale];
        let mut pixel = [0u8; 8];
        for y in 0..h {
            let top = pitch * y * scale;
            for x in 0..w {
                encode(self.px[y * w + x], &mut pixel);
                for i in 0..scale {
                    let at = top + (x * scale + i) * bytes;
                    out[at..at + bytes].copy_from_slice(&pixel[..bytes]);
                }
            }
            for i in 1..scale {
                out.copy_within(top..top + pitch, top + i * pitch);
            }
        }
        Some(out)
    }
}

/// The width of `text` in dots.
fn width(text: &str, size: i32) -> i32 {
    (text.chars().count() as i32 * 6 - 1).max(0) * size
}

/// `text` cut to `room` dots, ending in `..` when cut.
fn fit(text: &str, room: i32, size: i32) -> String {
    let most = ((room / size + 1) / 6).max(0) as usize;
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(most.saturating_sub(2)).collect();
    cut.truncate(cut.trim_end().len());
    cut + ".."
}

/// A letter's nine rows of five dots (the last two below the line, for
/// small letters' tails): the panel font's, and small letters of our own.
#[rustfmt::skip]
fn letter(c: char) -> [u8; 9] {
    let small: Option<[u8; 9]> = match c {
        'a' => Some([0, 0, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111, 0, 0]),
        'b' => Some([0b10000, 0b10000, 0b10110, 0b11001, 0b10001, 0b10001, 0b11110, 0, 0]),
        'c' => Some([0, 0, 0b01110, 0b10000, 0b10000, 0b10001, 0b01110, 0, 0]),
        'd' => Some([0b00001, 0b00001, 0b01101, 0b10011, 0b10001, 0b10001, 0b01111, 0, 0]),
        'e' => Some([0, 0, 0b01110, 0b10001, 0b11111, 0b10000, 0b01110, 0, 0]),
        'f' => Some([0b00110, 0b01001, 0b01000, 0b11100, 0b01000, 0b01000, 0b01000, 0, 0]),
        'g' => Some([0, 0, 0b01111, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110]),
        'h' => Some([0b10000, 0b10000, 0b10110, 0b11001, 0b10001, 0b10001, 0b10001, 0, 0]),
        'i' => Some([0b00100, 0, 0b01100, 0b00100, 0b00100, 0b00100, 0b01110, 0, 0]),
        'j' => Some([0b00010, 0, 0b00110, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100]),
        'k' => Some([0b10000, 0b10000, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0, 0]),
        'l' => Some([0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110, 0, 0]),
        'm' => Some([0, 0, 0b11010, 0b10101, 0b10101, 0b10101, 0b10101, 0, 0]),
        'n' => Some([0, 0, 0b10110, 0b11001, 0b10001, 0b10001, 0b10001, 0, 0]),
        'o' => Some([0, 0, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110, 0, 0]),
        'p' => Some([0, 0, 0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000]),
        'q' => Some([0, 0, 0b01111, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b00001]),
        'r' => Some([0, 0, 0b10110, 0b11001, 0b10000, 0b10000, 0b10000, 0, 0]),
        's' => Some([0, 0, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110, 0, 0]),
        't' => Some([0b01000, 0b01000, 0b11100, 0b01000, 0b01000, 0b01001, 0b00110, 0, 0]),
        'u' => Some([0, 0, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101, 0, 0]),
        'v' => Some([0, 0, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100, 0, 0]),
        'w' => Some([0, 0, 0b10001, 0b10001, 0b10101, 0b10101, 0b01010, 0, 0]),
        'x' => Some([0, 0, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0, 0]),
        'y' => Some([0, 0, 0b10001, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110]),
        'z' => Some([0, 0, 0b11111, 0b00010, 0b00100, 0b01000, 0b11111, 0, 0]),
        _ => None,
    };
    small.unwrap_or_else(|| {
        let g = glyph(u8::try_from(c).unwrap_or(b'?'));
        [g[0], g[1], g[2], g[3], g[4], g[5], g[6], 0, 0]
    })
}

type Encode = fn(Rgb, &mut [u8; 8]);

/// The bytes of a pixel of `format`, and how to write one.
fn encoder(format: DXGI_FORMAT) -> Option<(usize, Encode)> {
    fn rgba8([r, g, b]: Rgb, out: &mut [u8; 8]) {
        out[..4].copy_from_slice(&[r, g, b, 0xFF]);
    }
    fn bgra8([r, g, b]: Rgb, out: &mut [u8; 8]) {
        out[..4].copy_from_slice(&[b, g, r, 0xFF]);
    }
    fn rgb10a2([r, g, b]: Rgb, out: &mut [u8; 8]) {
        let ten = |v: u8| u32::from(v) * 1023 / 255;
        out[..4].copy_from_slice(&(ten(r) | ten(g) << 10 | ten(b) << 20 | 3 << 30).to_le_bytes());
    }
    /// Linear halves (scRGB): 1.0 is the white the panels use.
    fn rgba16f(rgb: Rgb, out: &mut [u8; 8]) {
        for (i, v) in rgb.into_iter().enumerate() {
            out[2 * i..2 * i + 2].copy_from_slice(&half(linear(v)).to_le_bytes());
        }
        out[6..8].copy_from_slice(&0x3C00u16.to_le_bytes());
    }
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => (4, rgba8 as Encode),
        DXGI_FORMAT_B8G8R8A8_UNORM => (4, bgra8),
        DXGI_FORMAT_R10G10B10A2_UNORM => (4, rgb10a2),
        DXGI_FORMAT_R16G16B16A16_FLOAT => (8, rgba16f),
        _ => return None,
    })
}

/// An sRGB value's linear light.
fn linear(v: u8) -> f32 {
    let v = f32::from(v) / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// A value from 0 to 1 as a half (cut, not rounded; tiny values are 0).
fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exponent = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exponent <= 0 {
        return 0;
    }
    ((exponent.min(30) as u32) << 10 | (bits >> 13) & 0x3FF) as u16
}

/// A badge: amber with a tick once unlocked, else its rim and the progress (or `?` for a secret).
fn badge(c: &mut Canvas, cx: f32, cy: f32, r: f32, item: &Shown) {
    if item.unlocked.is_some() {
        c.hexagon(cx, cy, r, None, AMBER);
        c.hexagon(cx, cy, r - 3.0, Some(1.0), AMBER_DIM);
        c.tick(cx, cy, r, PANEL);
    } else {
        c.hexagon(cx, cy, r, None, CARD);
        c.hexagon(cx, cy, r, Some(2.0), TRACK);
        let label = if item.secret { "?".to_owned() } else { format!("{}%", item.percent) };
        let w = width(&label, 1);
        c.text(cx as i32 - w / 2, cy as i32 - 3, &label, GREY, 1);
    }
}

/// One achievement's card.
fn card(c: &mut Canvas, x: i32, y: i32, w: i32, item: &Shown) {
    let done = item.unlocked.is_some();
    c.round_rect(x, y, w, CARD_H, 3, if done { CARD_DONE } else { CARD });
    c.rect(x, y + 3, 2, CARD_H - 6, if done { AMBER } else { TRACK });
    badge(c, (x + 23) as f32, (y + CARD_H / 2) as f32, 14.0, item);
    let left = x + 44;
    let room = w - (left - x) - 8;
    c.text(left, y + 5, &fit(&item.name, room, 1), if done { WHITE } else { SOFT }, 1);
    c.text(left, y + 16, &fit(&item.description, room, 1), GREY, 1);
    match &item.unlocked {
        Some(day) => {
            let said = day.as_ref().map_or_else(|| "Unlocked".to_owned(), |d| format!("Unlocked {d}"));
            c.text(left, y + 27, &said, AMBER, 1);
        }
        None if item.secret => c.text(left, y + 27, "Hidden", GREY, 1),
        None => {
            c.bar(left, y + 29, room - 30, 3, item.percent, AMBER);
            c.text_right(left + room, y + 27, &format!("{}%", item.percent), GREY, 1);
        }
    }
}

/// The list's page `page` (from 0) of `pages`.
pub(super) fn list(view: &Overview, page: usize, pages: usize) -> Canvas {
    let mut c = Canvas::new(LIST, PANEL);
    let (w, h) = (LIST.0 as i32, LIST.1 as i32);
    c.rect(0, 0, w, 54, HEAD);
    c.rect(0, 0, w, 2, AMBER);
    // The head: the title and whose list it is on the left, the count and the ring on the right.
    c.hexagon(24.0, 26.0, 13.0, None, AMBER);
    c.hexagon(24.0, 26.0, 8.0, None, HEAD);
    c.hexagon(24.0, 26.0, 5.0, None, AMBER);
    c.text(46, 12, "ACHIEVEMENTS", WHITE, 2);
    let total = view.items.len();
    let sub = if view.named { "Scorpion  -  kept on this PC".to_owned() } else { "Names: put names.tsv in the achievements folder".to_owned() };
    c.text(46, 32, &sub, GREY, 1);
    let share = (view.unlocked * 100).checked_div(total).unwrap_or(0) as u8;
    let (rx, ry) = ((w - PAD - 20) as f32, 27.0);
    c.ring(rx, ry, 15.0, 19.0, share);
    let pct = format!("{share}%");
    c.text(rx as i32 - width(&pct, 1) / 2, ry as i32 - 3, &pct, WHITE, 1);
    let count = format!("{} / {}", view.unlocked, total);
    c.text_right(w - PAD - 48, 12, &count, AMBER, 2);
    c.text_right(w - PAD - 48, 32, "unlocked", GREY, 1);
    c.rect(PAD, 54, w - 2 * PAD, 1, LINE);
    // The cards: two columns, filled down the left then the right.
    let card_w = (w - 2 * PAD - (COLUMNS - 1) * 8) / COLUMNS;
    let first = page * PER_PAGE;
    if view.items.is_empty() {
        let s = "None yet: they fill in as you play";
        c.text((w - width(s, 1)) / 2, GRID_TOP + 100, s, GREY, 1);
    }
    for (i, item) in view.items.iter().skip(first).take(PER_PAGE).enumerate() {
        let (col, row) = (i as i32 / ROWS, i as i32 % ROWS);
        card(&mut c, PAD + col * (card_w + 8), GRID_TOP + row * (CARD_H + GAP), card_w, item);
    }
    // The foot: the key, the page dots and the page.
    let foot = h - 16;
    c.rect(PAD, foot - 6, w - 2 * PAD, 1, LINE);
    c.round_rect(PAD, foot - 1, 16, 11, 2, TRACK);
    c.text(PAD + 3, foot + 1, "F6", WHITE, 1);
    c.text(PAD + 22, foot + 1, "next page", GREY, 1);
    let dots = pages.max(1) as i32;
    let left = (w - (dots * 10 - 4)) / 2;
    for d in 0..dots {
        c.round_rect(left + d * 10, foot + 2, 6, 6, 2, if d as usize == page { AMBER } else { TRACK });
    }
    c.text_right(w - PAD, foot + 1, &format!("Page {} of {}", page + 1, pages.max(1)), GREY, 1);
    c
}

/// The notice of an unlock.
pub(super) fn toast(item: &Shown) -> Canvas {
    let mut c = Canvas::new(TOAST, PANEL);
    let (w, h) = (TOAST.0 as i32, TOAST.1 as i32);
    c.rect(0, 0, 3, h, AMBER);
    c.hexagon(28.0, (h / 2) as f32, 16.0, None, AMBER);
    c.hexagon(28.0, (h / 2) as f32, 13.0, Some(1.0), AMBER_DIM);
    c.tick(28.0, (h / 2) as f32, 16.0, PANEL);
    let left = 54;
    let room = w - left - 8;
    c.text(left, 8, "ACHIEVEMENT UNLOCKED", AMBER, 1);
    c.text(left, 20, &fit(&item.name, room, 1), WHITE, 1);
    c.text(left, 32, &fit(&item.description, room, 1), GREY, 1);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(percent: u8, unlocked: Option<Option<String>>) -> Shown {
        Shown { id: 1, name: "Just a name".into(), description: "What it asks".into(), percent, unlocked, secret: false }
    }

    #[test]
    fn pixels_are_written_in_the_back_buffers_order() {
        let (_, encode) = encoder(DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
        let mut out = [0; 8];
        encode([1, 2, 3], &mut out);
        assert_eq!(out[..4], [3, 2, 1, 0xFF]);
        let (bytes, encode) = encoder(DXGI_FORMAT_R16G16B16A16_FLOAT).unwrap();
        encode([255, 0, 255], &mut out);
        assert_eq!((bytes, out), (8, [0, 0x3C, 0, 0, 0, 0x3C, 0, 0x3C]));
        assert_eq!(half(0.5), 0x3800);
    }

    #[test]
    fn a_picture_fills_its_rows_at_any_scale() {
        let c = list(&Overview { items: vec![item(40, None), item(100, Some(Some("1 Jan 2026".into())))], unlocked: 1, named: true }, 0, 1);
        for scale in 1..=3 {
            let pitch = (LIST.0 * scale * 4).next_multiple_of(256) as usize;
            let bytes = c.encode(DXGI_FORMAT_R8G8B8A8_UNORM, scale, pitch).unwrap();
            assert_eq!(bytes.len(), pitch * (LIST.1 * scale) as usize);
        }
        assert!(c.px.contains(&AMBER) && c.px.contains(&WHITE));
        assert!(toast(&item(100, Some(None))).px.contains(&AMBER));
    }

    /// `VICTORY_TROPHY_PREVIEW=<folder> cargo test ... trophies::tests::preview -- --ignored`
    /// writes the list and the notice as pictures (`list.bmp`, `toast.bmp`), with made-up achievements.
    #[test]
    #[ignore = "writes pictures to look at"]
    fn preview() {
        let Some(dir) = std::env::var_os("VICTORY_TROPHY_PREVIEW") else { return };
        let dir = std::path::PathBuf::from(dir);
        let names = ["First steps", "On the road", "Night owl", "Sharp shooter", "Long haul", "Big spender", "Explorer", "Collector"];
        let items: Vec<Shown> = (1..=30)
            .map(|id| {
                let percent = [100, 100, 40, 100, 0, 75, 100, 12][id as usize % 8];
                Shown {
                    id,
                    name: names[id as usize % 8].to_owned(),
                    description: format!("Do the thing number {id} somewhere in the city."),
                    percent,
                    unlocked: (percent == 100).then(|| (id % 3 == 0).then(|| "14 Dec 2026".to_owned())),
                    secret: id == 13,
                }
            })
            .collect();
        let unlocked = items.iter().filter(|s| s.unlocked.is_some()).count();
        let view = Overview { items, unlocked, named: true };
        let bmp = |name: &str, c: &Canvas| {
            let scale = 2;
            let (w, h) = (c.w as usize * scale, c.h as usize * scale);
            let row = (w * 3).next_multiple_of(4);
            let mut out = Vec::new();
            out.extend(b"BM");
            out.extend(((54 + row * h) as u32).to_le_bytes());
            out.extend([0u8; 4]);
            out.extend(54u32.to_le_bytes());
            out.extend(40u32.to_le_bytes());
            out.extend((w as i32).to_le_bytes());
            out.extend((h as i32).to_le_bytes());
            out.extend(1u16.to_le_bytes());
            out.extend(24u16.to_le_bytes());
            out.extend([0u8; 24]);
            for y in (0..h).rev() {
                let start = out.len();
                for x in 0..w {
                    let [r, g, b] = c.px[(y / scale) * c.w as usize + x / scale];
                    out.extend([b, g, r]);
                }
                out.resize(start + row, 0);
            }
            std::fs::write(dir.join(name), out).unwrap();
        };
        bmp("list.bmp", &list(&view, 0, 3));
        bmp("toast.bmp", &toast(&view.items[3]));
    }

    #[test]
    fn long_text_is_cut_to_its_room() {
        assert_eq!(fit("Short", 60, 1), "Short");
        assert_eq!(fit("A rather long name for this", 59, 1), "A rather..");
        assert_eq!(width("ab", 2), 22);
        assert_eq!(letter('g')[8], 0b01110);
        assert_eq!(letter('A')[..7], glyph(b'A'));
    }
}
