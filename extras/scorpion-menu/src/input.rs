//! Keys, read by a thread of their own every 10 ms: a frame lasts ~100 ms here, and a short
//! press would fall between two frames. Only while one of our process's windows is in front.

use std::sync::Mutex;
use std::time::Duration;

use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Toggle,
    Up,
    Down,
    Left,
    Right,
    Enter,
    Back,
    /// A letter, digit or space for the search line.
    Char(char),
}

static PRESSED: Mutex<Vec<Key>> = Mutex::new(Vec::new());

fn ours() -> bool {
    let mut process = 0;
    // SAFETY: plain queries; room for the answer.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process)) };
    // SAFETY: a plain query.
    process == unsafe { GetCurrentProcessId() }
}

/// Starts the reading thread (once).
pub fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("scorpion-menu keys".into()).spawn(|| {
            let mut watched: Vec<(u16, Key)> = vec![
                (VK_F4.0, Key::Toggle),
                (VK_UP.0, Key::Up),
                (VK_DOWN.0, Key::Down),
                (VK_LEFT.0, Key::Left),
                (VK_RIGHT.0, Key::Right),
                (VK_RETURN.0, Key::Enter),
                (VK_BACK.0, Key::Back),
                (VK_ESCAPE.0, Key::Back),
                (VK_SPACE.0, Key::Char(' ')),
            ];
            watched.extend((b'A'..=b'Z').map(|c| (u16::from(c), Key::Char(c as char))));
            watched.extend((b'0'..=b'9').map(|c| (u16::from(c), Key::Char(c as char))));
            let mut was = vec![false; watched.len()];
            loop {
                std::thread::sleep(Duration::from_millis(10));
                let front = ours();
                for (i, &(vk, key)) in watched.iter().enumerate() {
                    // SAFETY: a plain query.
                    let down = front && unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
                    if down && !was[i] {
                        PRESSED.lock().unwrap_or_else(|e| e.into_inner()).push(key);
                    }
                    was[i] = down;
                }
            }
        });
    });
}

/// The keys pressed since the last call, in order.
pub fn take() -> Vec<Key> {
    std::mem::take(&mut *PRESSED.lock().unwrap_or_else(|e| e.into_inner()))
}
