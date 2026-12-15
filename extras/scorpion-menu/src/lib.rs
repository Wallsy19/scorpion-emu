//! Scorpion: a single-player mod menu for Scorpion EMU, drawn with Dear ImGui on the back buffer
//! victory.exe lends it each frame (`crates/victory-gpu/src/host/plugin.rs` in scorpion-nvidia
//! has the other side of the contract).
//!
//! F4 opens it (with a five-second banner), Up/Down pick, Enter confirms or switches, Left/Right
//! change a value or move ten rows, Backspace/Esc go back. Letters search the vehicle list.

mod input;
mod menu;
mod render;

use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use imgui::{FontConfig, FontId, FontSource};
use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

/// victory's side (`host/plugin.rs`), version 1.
#[repr(C)]
pub struct Frame {
    pub version: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub device: *mut c_void,
    pub list: *mut c_void,
    pub back: *mut c_void,
    pub calls: *const Calls,
}

#[repr(C)]
pub struct Calls {
    pub version: u32,
    pub cheat: extern "C" fn(*const u8, usize),
    pub pad_macro: extern "C" fn(*const u8, usize),
    pub log: extern "C" fn(*const u8, usize),
    /// Version 2 on: 0 off, 1 on, anything else asks; answers the switch (1 on).
    pub unlock_cheats: extern "C" fn(u32) -> u32,
    /// Version 3 on: a native by RVA with the player first and `n` more slots; once (0) or every
    /// `ms` until `native_stop`.
    pub native: extern "C" fn(u64, *const u64, usize, u32),
    pub native_stop: extern "C" fn(u64),
    /// Version 4 on: teleports the player to the active waypoint. Unused now: the menu asks for
    /// the trainer's waypoint action through `native`, which shows in the log. Kept for the layout.
    pub teleport_waypoint: extern "C" fn(),
    /// Version 5 on: 1 when natives asked for are called, 0 when they are off this session.
    pub natives_ready: extern "C" fn() -> u32,
}

const SPLASH: Duration = Duration::from_secs(5);
const SPLASH_TEXT: &str = "LET'S FUCK SOME SHIT UP";
const CREDIT: &str = "Proudly produced by Claude Code";
/// The credit NOTICE asks every copy and fork to keep (GPL section 7(b)).
const REPO: &str = "Scorpion EMU by Wallsy - github.com/Wallsy19/scorpion-emu";

struct State {
    ctx: imgui::Context,
    renderer: Option<render::Renderer>,
    fonts: [FontId; 3],
    built_for: u32,
    menu: menu::Menu,
    last: Instant,
    splash: Option<Instant>,
    /// The font atlas's pixels, until the renderer has them.
    font_tex: Option<(u32, u32, Vec<u8>)>,
}

/// The ImGui context is used by one thread at a time, under [`STATE`]'s lock.
struct Shared(Option<State>);
// SAFETY: every use of the context and renderer is under the mutex; ImGui keeps no thread
// affinity of its own.
unsafe impl Send for Shared {}

static STATE: Mutex<Shared> = Mutex::new(Shared(None));

fn new_state(height: u32) -> State {
    let mut ctx = imgui::Context::create();
    ctx.set_ini_filename(None);
    ctx.set_log_filename(None);
    let s = height as f32 / 1080.0;
    let font = |px: f32| FontSource::DefaultFontData { config: Some(FontConfig { size_pixels: (px * s).round(), oversample_h: 2, ..FontConfig::default() }) };
    let fonts = [ctx.fonts().add_font(&[font(22.0)]), ctx.fonts().add_font(&[font(52.0)]), ctx.fonts().add_font(&[font(96.0)])];
    let atlas = ctx.fonts().build_rgba32_texture();
    let tex = (atlas.width, atlas.height, atlas.data.to_vec());
    ctx.fonts().tex_id = imgui::TextureId::new(0);
    State { ctx, renderer: None, fonts, built_for: height, menu: menu::Menu::new(), last: Instant::now(), splash: None, font_tex: Some(tex) }
}

fn col(r: u8, g: u8, b: u8, a: f32) -> [f32; 4] {
    [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, a]
}

/// Text with a hard black outline, the way the game writes its banners.
fn outlined(dl: &imgui::DrawListMut<'_>, at: [f32; 2], colour: [f32; 4], thick: f32, text: &str) {
    let shadow = [0.0, 0.0, 0.0, colour[3]];
    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7)] {
        dl.add_text([at[0] + dx * thick, at[1] + dy * thick], shadow, text);
    }
    dl.add_text(at, colour, text);
}

fn draw_ui(ui: &imgui::Ui, fonts: [FontId; 3], m: &menu::Menu, splash: Option<f32>, [w, h]: [f32; 2]) {
    let dl = ui.get_foreground_draw_list();
    let s = h / 1080.0 * m.size as f32 / 100.0;

    // The banner: a dark band across the screen, the line in outlined gold; fades in and out.
    if let Some(t) = splash {
        let fade = (t / 0.4).min(1.0).min(((SPLASH.as_secs_f32() - t) / 0.8).max(0.0));
        let band = h * 0.16;
        let top = h * 0.40;
        dl.add_rect([0.0, top], [w, top + band], col(0, 0, 0, 0.72 * fade)).filled(true).build();
        dl.add_rect([0.0, top], [w, top + 3.0 * s], col(240, 200, 80, fade)).filled(true).build();
        dl.add_rect([0.0, top + band - 3.0 * s], [w, top + band], col(240, 200, 80, fade)).filled(true).build();
        let _big = ui.push_font(fonts[2]);
        let size = ui.calc_text_size(SPLASH_TEXT);
        outlined(&dl, [(w - size[0]) / 2.0, top + (band - size[1]) / 2.0], col(240, 200, 80, fade), 4.0 * s, SPLASH_TEXT);
    }

    if !m.open {
        return;
    }
    let width = 460.0 * s;
    let x = if m.right_side { w - width - 60.0 * h / 1080.0 } else { 60.0 * h / 1080.0 };
    let mut y = 60.0 * h / 1080.0;

    // Header.
    let header = 104.0 * s;
    dl.add_rect_filled_multicolor([x, y], [x + width, y + header], col(120, 20, 30, 1.0), col(30, 10, 60, 1.0), col(10, 5, 30, 1.0), col(80, 10, 20, 1.0));
    {
        let _f = ui.push_font(fonts[1]);
        let t = "SCORPION";
        let size = ui.calc_text_size(t);
        outlined(&dl, [x + (width - size[0]) / 2.0, y + (header - size[1]) / 2.0], col(255, 255, 255, 1.0), 2.5 * s, t);
    }
    y += header;

    // The page's bar: its title, and which row of how many.
    let rows = m.rows();
    let bar = 34.0 * s;
    let _f = ui.push_font(fonts[0]);
    dl.add_rect([x, y], [x + width, y + bar], col(0, 0, 0, 0.92)).filled(true).build();
    let title = if matches!(m.page, menu::Page::Vehicles | menu::Page::VehicleClass(_)) && !m.search.is_empty() { format!("{}  [{}]", m.title(), m.search.to_uppercase()) } else { m.title() };
    dl.add_text([x + 12.0 * s, y + (bar - ui.text_line_height()) / 2.0], col(110, 170, 255, 1.0), &title);
    let count = format!("{} / {}", (m.at + 1).min(rows.len()), rows.len());
    let cw = ui.calc_text_size(&count)[0];
    dl.add_text([x + width - cw - 12.0 * s, y + (bar - ui.text_line_height()) / 2.0], col(255, 255, 255, 1.0), &count);
    y += bar;

    // The rows, twelve at a time around the selection.
    const SHOWN: usize = 12;
    let row_h = 36.0 * s;
    let first = m.at.saturating_sub(SHOWN / 2).min(rows.len().saturating_sub(SHOWN));
    for (i, r) in rows.iter().enumerate().skip(first).take(SHOWN) {
        let sel = i == m.at;
        let heading = matches!(r.does, menu::Does::Heading);
        dl.add_rect([x, y], [x + width, y + row_h], if sel { col(240, 240, 240, 0.96) } else { col(0, 0, 0, 0.70) }).filled(true).build();
        let ty = y + (row_h - ui.text_line_height()) / 2.0;
        let fg = if sel { col(0, 0, 0, 1.0) } else if heading { col(240, 200, 80, 1.0) } else if matches!(r.does, menu::Does::Soon) { col(150, 150, 150, 1.0) } else { col(255, 255, 255, 1.0) };
        dl.add_text([x + 14.0 * s, ty], fg, &r.label);
        let right = match r.does {
            menu::Does::Open(_) => ">>",
            menu::Does::Soon => "SOON",
            menu::Does::Size | menu::Does::Hour | menu::Does::Wanted | menu::Does::Density | menu::Does::Population(_) => "< >",
            menu::Does::NativeToggle(rva, ..) => {
                if m.repeating.contains(&rva) {
                    "ON"
                } else {
                    "OFF"
                }
            }
            menu::Does::NativeSwitch(rva, ..) => {
                if m.repeating.contains(&rva) {
                    "ON"
                } else {
                    "OFF"
                }
            }
            menu::Does::NativeEachFrame(rva, _) => {
                if m.repeating.contains(&rva) {
                    "ON"
                } else {
                    "OFF"
                }
            }
            menu::Does::InfiniteAmmo => {
                if m.repeating.contains(&0x4a90c30) {
                    "ON"
                } else {
                    "OFF"
                }
            }
            menu::Does::NeverWanted => {
                if m.repeating.contains(&0x3e90ff0) {
                    "ON"
                } else {
                    "OFF"
                }
            }
            menu::Does::UnlockCheats => match m.unlocked {
                Some(true) => "ON",
                Some(false) => "OFF",
                None => "N/A",
            },
            _ => "",
        };
        if !right.is_empty() {
            let rw = ui.calc_text_size(right)[0];
            dl.add_text([x + width - rw - 14.0 * s, ty], fg, right);
        }
        y += row_h;
    }

    // What the selected row does.
    if let Some(r) = rows.get(m.at).filter(|r| !r.note.is_empty()) {
        y += 6.0 * s;
        let wrap = width - 24.0 * s;
        let lines = wrap_text(ui, &r.note, wrap);
        let box_h = lines.len() as f32 * ui.text_line_height() + 16.0 * s;
        dl.add_rect([x, y], [x + width, y + box_h], col(0, 0, 0, 0.85)).filled(true).build();
        dl.add_rect([x, y], [x + width, y + 3.0 * s], col(120, 20, 30, 1.0)).filled(true).build();
        let mut ly = y + 8.0 * s;
        for l in &lines {
            dl.add_text([x + 12.0 * s, ly], col(220, 220, 220, 1.0), l);
            ly += ui.text_line_height();
        }
        y += box_h;
    }

    // Keys, then the credit.
    y += 6.0 * s;
    let foot = 3.0 * ui.text_line_height() + 22.0 * s;
    dl.add_rect([x, y], [x + width, y + foot], col(0, 0, 0, 0.85)).filled(true).build();
    let keys = "UP/DOWN Select   ENTER OK   BACKSPACE Back   F4 Close";
    let kw = ui.calc_text_size(keys)[0];
    dl.add_text([x + (width - kw).max(0.0) / 2.0, y + 6.0 * s], col(170, 170, 170, 1.0), keys);
    let crw = ui.calc_text_size(CREDIT)[0];
    dl.add_text([x + (width - crw) / 2.0, y + 10.0 * s + ui.text_line_height()], col(217, 119, 87, 1.0), CREDIT);
    let rw = ui.calc_text_size(REPO)[0];
    dl.add_text([x + (width - rw).max(0.0) / 2.0, y + 14.0 * s + 2.0 * ui.text_line_height()], col(110, 170, 255, 1.0), REPO);
    y += foot;

    // A note after an action, for three seconds.
    if let Some((text, since)) = &m.toast {
        if since.elapsed() < Duration::from_secs(3) {
            y += 6.0 * s;
            let tw = ui.calc_text_size(text)[0];
            dl.add_rect([x, y], [x + width, y + bar], col(30, 30, 30, 0.9)).filled(true).build();
            dl.add_text([x + (width - tw) / 2.0, y + (bar - ui.text_line_height()) / 2.0], col(255, 255, 255, 1.0), text);
        }
    }
}

fn wrap_text(ui: &imgui::Ui, text: &str, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let next = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if ui.calc_text_size(&next)[0] > width && !line.is_empty() {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = next;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn send(calls: &Calls, ask: menu::Ask) {
    match ask {
        menu::Ask::Log(line) => (calls.log)(line.as_ptr(), line.len()),
        // u32::MAX: stop the repeat, then call once (a toggle's "off").
        menu::Ask::Native(rva, extra, every) if calls.version >= 3 => {
            if every == u32::MAX {
                (calls.native_stop)(rva);
                (calls.native)(rva, extra.as_ptr(), extra.len(), 0);
            } else {
                (calls.native)(rva, extra.as_ptr(), extra.len(), every);
            }
        }
        menu::Ask::NativeStop(rva) if calls.version >= 3 => (calls.native_stop)(rva),
        menu::Ask::Native(..) | menu::Ask::NativeStop(_) => {}
        menu::Ask::Many(asks) => {
            for a in asks {
                send(calls, a);
            }
        }
        menu::Ask::UnlockCheats(on) => {
            if calls.version >= 2 {
                (calls.unlock_cheats)(u32::from(on));
            }
        }
    }
}

/// victory calls this once a frame; bit 0 of the answer: the menu has the keyboard.
///
/// # Safety
/// `frame` points to a [`Frame`] whose pointers are live for the call, `list` open and `back`
/// in the render-target state.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scorpion_menu_frame(frame: *const Frame) -> u32 {
    // A panic must not cross into victory.
    std::panic::catch_unwind(|| {
        // SAFETY: the caller's contract above.
        let Some(f) = (unsafe { frame.as_ref() }) else { return 0 };
        // SAFETY: the caller lends `calls` for the call.
        let Some(calls) = (unsafe { f.calls.as_ref() }) else { return 0 };
        if f.version != 1 || f.height == 0 {
            return 0;
        }
        input::start();
        let mut shared = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if shared.0.as_ref().is_some_and(|s| s.built_for != f.height) {
            // A new size: fonts made again; the menu's place is kept.
            let old = shared.0.take().map(|s| s.menu);
            let mut fresh = new_state(f.height);
            if let Some(m) = old {
                fresh.menu = m;
            }
            shared.0 = Some(fresh);
        }
        if shared.0.is_none() {
            shared.0 = Some(new_state(f.height));
        }
        let Some(st) = shared.0.as_mut() else { return 0 };
        let off = calls.version >= 5 && (calls.natives_ready)() == 0;
        st.menu.natives = calls.version >= 3 && !off;
        st.menu.no_natives = if off { "Off this session: see the log" } else { "Needs a newer victory.exe" };
        st.menu.unlocked = (calls.version >= 2).then(|| (calls.unlock_cheats)(2) == 1);
        for key in input::take() {
            let was_open = st.menu.open;
            if let Some(ask) = st.menu.key(key) {
                send(calls, ask);
            }
            if !was_open && st.menu.open {
                st.splash = Some(Instant::now());
            }
        }
        let splash = st.splash.map(|t| t.elapsed().as_secs_f32()).filter(|&t| t < SPLASH.as_secs_f32());
        let toast = st.menu.toast.as_ref().is_some_and(|(_, t)| t.elapsed() < Duration::from_secs(3));
        if !st.menu.open && splash.is_none() && !toast {
            return 0;
        }
        let (Some(device), Some(list), Some(back)) = (
            render::borrow::<ID3D12Device>(&f.device),
            render::borrow::<ID3D12GraphicsCommandList>(&f.list),
            render::borrow::<ID3D12Resource>(&f.back),
        ) else {
            return u32::from(st.menu.open);
        };
        if let Some(tex) = st.font_tex.take() {
            match render::Renderer::new(device, tex) {
                Ok(r) => st.renderer = Some(r),
                Err(e) => {
                    let line = format!("renderer not made: {e}");
                    (calls.log)(line.as_ptr(), line.len());
                    return u32::from(st.menu.open);
                }
            }
        }
        let now = Instant::now();
        let io = st.ctx.io_mut();
        io.display_size = [f.width as f32, f.height as f32];
        io.delta_time = now.duration_since(st.last).as_secs_f32().max(1.0 / 1000.0);
        st.last = now;
        let State { ctx, renderer, fonts, menu, .. } = st;
        let ui = ctx.new_frame();
        draw_ui(ui, *fonts, menu, splash, [f.width as f32, f.height as f32]);
        let data = ctx.render();
        if let Some(r) = renderer.as_mut() {
            if let Err(e) = r.draw(list, back, DXGI_FORMAT(f.format as i32), data) {
                let line = format!("menu not drawn: {e}");
                (calls.log)(line.as_ptr(), line.len());
            }
        }
        u32::from(menu.open)
    })
    .unwrap_or(0)
}
