//! The preload screen: how far preparing the shaders is (the engine's `prepare-shaders`
//! says `PROGRESS done/total` as it goes), drawn over a picture: one the player picked on
//! their own PC, or ours, drawn here. No picture is shipped with the launcher.

use std::path::Path;

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke};

/// How far it is, after how many seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    pub elapsed: f64,
}

/// The two numbers of a `PROGRESS done/total` line; none of any other.
pub fn counted(line: &str) -> Option<(u64, u64)> {
    let (done, total) = line.trim().strip_prefix("PROGRESS ")?.split_once('/')?;
    Some((done.trim().parse().ok()?, total.trim().parse().ok()?))
}

/// `1234567` as `1,234,567`.
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl Progress {
    fn detail(&self) -> String {
        if self.total == 0 { "Looking for the game's shaders".to_owned() } else { format!("{} of {} shaders", grouped(self.done), grouped(self.total)) }
    }

    pub fn share(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32 }
    }

    /// Seconds left at its pace so far, once it has one.
    pub fn time_left(&self) -> Option<f64> {
        (self.done > 0 && self.done < self.total && self.elapsed >= 5.0)
            .then(|| self.elapsed * (self.total - self.done) as f64 / self.done as f64)
    }
}

/// "about 4 min left", "under a minute left", "about 1 h 20 min left".
pub fn said(secs: f64) -> String {
    if secs < 45.0 {
        return "under a minute left".to_owned();
    }
    let min = ((secs / 60.0).round() as u64).max(1);
    match min {
        1..=59 => format!("about {min} min left"),
        _ => format!("about {} h {} min left", min / 60, min % 60),
    }
}

/// A picture file decoded by Windows (WIC: PNG, JPEG, BMP, GIF, TIFF, and what
/// codecs are installed, such as WebP, HEIF or AVIF), at most `max_w` wide.
pub fn load_picture(path: &Path, max_w: u32) -> Result<egui::ColorImage, String> {
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone,
        WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
    use windows::core::HSTRING;
    let why = |e: windows::core::Error| {
        if e.code().0 as u32 == 0xC00D_5212 || e.code().0 as u32 == 0x8898_2F50 {
            "Windows cannot open this kind of picture here (for AVIF it needs Microsoft's free AV1 Video Extension): pick a PNG or JPG".to_owned()
        } else {
            e.message().to_string()
        }
    };
    // SAFETY: COM calls on this thread, each object used as documented.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(why)?;
        let decoder = factory
            .CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .map_err(why)?;
        let frame = decoder.GetFrame(0).map_err(why)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).map_err(why)?;
        if w == 0 || h == 0 {
            return Err("the picture is empty".into());
        }
        let (tw, th) = if w > max_w { (max_w, ((h as u64 * max_w as u64) / w as u64).max(1) as u32) } else { (w, h) };
        let scaler = factory.CreateBitmapScaler().map_err(why)?;
        scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).map_err(why)?;
        let converter = factory.CreateFormatConverter().map_err(why)?;
        converter
            .Initialize(&scaler, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)
            .map_err(why)?;
        let mut pixels = vec![0u8; tw as usize * th as usize * 4];
        converter.CopyPixels(std::ptr::null(), tw * 4, &mut pixels).map_err(why)?;
        Ok(egui::ColorImage::from_rgba_unmultiplied([tw as usize, th as usize], &pixels))
    }
}

/// Our own picture, drawn: a dusk sky, a striped sun on the horizon and a
/// glowing grid running to it. Made here, no one's art.
pub fn paint_own_art(painter: &egui::Painter, rect: Rect) {
    let horizon = rect.top() + rect.height() * 0.62;
    // The sky: deep violet at the top to orange at the horizon.
    let stops = [
        (0.0, Color32::from_rgb(18, 8, 40)),
        (0.45, Color32::from_rgb(88, 24, 110)),
        (0.8, Color32::from_rgb(196, 54, 120)),
        (1.0, Color32::from_rgb(255, 128, 72)),
    ];
    let mut mesh = egui::Mesh::default();
    for pair in stops.windows(2) {
        let (a, ca) = pair[0];
        let (b, cb) = pair[1];
        let ya = rect.top() + (horizon - rect.top()) * a;
        let yb = rect.top() + (horizon - rect.top()) * b;
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(Pos2::new(rect.left(), ya), ca);
        mesh.colored_vertex(Pos2::new(rect.right(), ya), ca);
        mesh.colored_vertex(Pos2::new(rect.right(), yb), cb);
        mesh.colored_vertex(Pos2::new(rect.left(), yb), cb);
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i, i + 2, i + 3);
    }
    painter.add(egui::Shape::mesh(mesh));
    // The sun, half below the horizon, cut by bands of sky in its lower half.
    let r = rect.height() * 0.26;
    let centre = Pos2::new(rect.center().x, horizon - r * 0.35);
    painter.circle_filled(centre, r, Color32::from_rgb(255, 196, 90));
    painter.circle_filled(centre + egui::vec2(0.0, r * 0.35), r * 0.85, Color32::from_rgba_unmultiplied(255, 110, 80, 90));
    for k in 0..6 {
        let y = centre.y + r * (0.1 + k as f32 * 0.15);
        let gap = 2.0 + k as f32 * 1.6;
        painter.rect_filled(Rect::from_min_max(Pos2::new(centre.x - r, y), Pos2::new(centre.x + r, y + gap)), 0.0, Color32::from_rgb(214, 70, 110));
    }
    // The ground under the horizon, and its grid in perspective.
    let ground = Rect::from_min_max(Pos2::new(rect.left(), horizon), rect.right_bottom());
    painter.rect_filled(ground, 0.0, Color32::from_rgb(16, 6, 30));
    let line = Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 70, 200, 170));
    painter.line_segment([Pos2::new(rect.left(), horizon), Pos2::new(rect.right(), horizon)], Stroke::new(2.0, Color32::from_rgb(255, 120, 220)));
    for k in 1..12 {
        let t = (k as f32 / 12.0).powf(2.2);
        let y = horizon + (rect.bottom() - horizon) * t;
        painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], line);
    }
    let vanish = Pos2::new(rect.center().x, horizon);
    for k in -14..=14 {
        let x = rect.center().x + k as f32 * rect.width() / 14.0;
        painter.line_segment([vanish, Pos2::new(x, rect.bottom())], line);
    }
}

/// `image` stretched to cover `rect` (cropped, never squashed).
pub fn paint_cover(painter: &egui::Painter, rect: Rect, texture: &egui::TextureHandle) {
    let [w, h] = texture.resolution();
    let (iw, ih) = (w as f32, h as f32);
    let scale = (rect.width() / iw).max(rect.height() / ih);
    let (sw, sh) = (rect.width() / (iw * scale), rect.height() / (ih * scale));
    let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), egui::vec2(sw, sh));
    painter.image(texture.id(), rect, uv, Color32::WHITE);
}

/// The screen's text and bar over the picture, in `ui` (a child of the card).
pub fn show_text(ui: &mut egui::Ui, p: &Progress) {
    ui.label(RichText::new("Preparing shaders").size(30.0).strong().color(Color32::WHITE));
    ui.add_space(8.0);
    let pct = p.share() * 100.0;
    ui.add(egui::ProgressBar::new(p.share()).desired_height(22.0).text(RichText::new(format!("{pct:.0}%")).strong()).fill(Color32::from_rgb(255, 94, 91)));
    ui.add_space(4.0);
    let left = p.time_left().map_or_else(|| "working out the time left".to_owned(), said);
    ui.label(RichText::new(format!("{}  ·  {left}", p.detail())).size(15.0).color(Color32::WHITE));
    ui.add_space(6.0);
    ui.label(
        RichText::new("The game starts by itself when this is done. Stopped (Stop, below), what is done is kept and the next preload goes on from there.")
            .size(13.0)
            .color(Color32::from_gray(225)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_engine_says_while_it_prepares() {
        assert_eq!(counted("PROGRESS 1234/5000"), Some((1234, 5000)));
        assert_eq!(counted("PROGRESS 0/0\r"), Some((0, 0)));
        for other in ["prepared     10/10 shaders (0 cached)", "PROGRESS x/5", "PROGRESS 5", ""] {
            assert_eq!(counted(other), None, "{other}");
        }
        let p = Progress { done: 1234, total: 5000, elapsed: 60.0 };
        assert_eq!(p.detail(), "1,234 of 5,000 shaders");
        assert!((p.share() - 0.2468).abs() < 1e-4);
        assert!((p.time_left().unwrap() - 60.0 * 3766.0 / 1234.0).abs() < 1e-6);
        assert_eq!((Progress::default().share(), Progress::default().time_left()), (0.0, None));
        assert_eq!((grouped(7), grouped(1_234_567)), ("7".to_owned(), "1,234,567".to_owned()));
        assert_eq!(said(30.0), "under a minute left");
        assert_eq!(said(600.0), "about 10 min left");
    }
}
