//! Which keys are down, whatever program they are meant for, and what they are called.
//!
//! Only ever asked about the keys that matter. Nothing is taken away from the game.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAsyncKeyState(key: i32) -> i16;
    fn MapVirtualKeyW(code: u32, kind: u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn Beep(hertz: u32, milliseconds: u32) -> i32;
    fn LoadLibraryA(name: *const u8) -> *mut std::ffi::c_void;
    fn GetProcAddress(library: *mut std::ffi::c_void, name: *const u8) -> *const std::ffi::c_void;
}

pub const SHIFT: u16 = 16;
pub const CTRL: u16 = 17;
pub const ALT: u16 = 18;
pub const ESCAPE: u16 = 27;

/// The buttons of a controller, as Windows numbers them, with their bits in what XInput reports.
/// The triggers have none.
const PAD: [(u16, u16, &str); 16] = [
    (0x5800, 0x1000, "Pad A"),
    (0x5801, 0x2000, "Pad B"),
    (0x5802, 0x4000, "Pad X"),
    (0x5803, 0x8000, "Pad Y"),
    (0x5804, 0x0200, "Pad RB"),
    (0x5805, 0x0100, "Pad LB"),
    (LEFT_TRIGGER, 0, "Pad LT"),
    (RIGHT_TRIGGER, 0, "Pad RT"),
    (0x5810, 0x0001, "Pad Up"),
    (0x5811, 0x0002, "Pad Down"),
    (0x5812, 0x0004, "Pad Left"),
    (0x5813, 0x0008, "Pad Right"),
    (0x5814, 0x0010, "Pad Start"),
    (0x5815, 0x0020, "Pad Back"),
    (0x5816, 0x0040, "Pad left stick"),
    (0x5817, 0x0080, "Pad right stick"),
];
const LEFT_TRIGGER: u16 = 0x5806;
const RIGHT_TRIGGER: u16 = 0x5807;

pub fn is_down(key: u16) -> bool {
    match key {
        1..=254 => unsafe { GetAsyncKeyState(key as i32) < 0 },
        _ => pads().iter().any(|pad| pad.has(key)),
    }
}

/// All keys that one can choose. Left and right Shift are only Shift, and the mouse buttons that press
/// things are left out.
pub fn choices() -> impl Iterator<Item = u16> {
    let keys = (4..=6).chain(8..=159).chain(166..=254);
    keys.chain(PAD.iter().map(|p| p.0))
}

/// The program whose window is in front. 0 when there is none.
pub fn front() -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    pid
}

/// Plays tones one after the other, and waits for them.
pub fn play(tones: &[(u32, u32)]) {
    for (hertz, milliseconds) in tones {
        unsafe { Beep(*hertz, *milliseconds) };
    }
}

pub fn name(key: u16) -> String {
    let name = match key {
        1 => "Left mouse",
        2 => "Right mouse",
        4 => "Middle mouse",
        5 => "Mouse 4",
        6 => "Mouse 5",
        8 => "Backspace",
        9 => "Tab",
        13 => "Enter",
        SHIFT => "Shift",
        CTRL => "Ctrl",
        ALT => "Alt",
        19 => "Pause",
        20 => "Caps Lock",
        ESCAPE => "Escape",
        32 => "Space",
        33 => "Page Up",
        34 => "Page Down",
        35 => "End",
        36 => "Home",
        37 => "Left",
        38 => "Up",
        39 => "Right",
        40 => "Down",
        44 => "Print Screen",
        45 => "Insert",
        46 => "Delete",
        91 | 92 => "Windows",
        93 => "Menu",
        106 => "Num *",
        107 => "Num +",
        109 => "Num -",
        110 => "Num .",
        111 => "Num /",
        144 => "Num Lock",
        145 => "Scroll Lock",
        160 => "Left Shift",
        161 => "Right Shift",
        162 => "Left Ctrl",
        163 => "Right Ctrl",
        164 => "Left Alt",
        165 => "Right Alt",
        96..=105 => return format!("Num {}", key - 96),
        112..=135 => return format!("F{}", key - 111),
        _ => match PAD.iter().find(|p| p.0 == key) {
            Some(pad) => pad.2,
            None => return letter(key).map_or(format!("Key {key}"), String::from),
        },
    };
    name.into()
}

/// What the key types on this keyboard.
fn letter(key: u16) -> Option<char> {
    const TO_LETTER: u32 = 2;
    // The highest bit is for keys that wait for a second one, such as accents.
    let letter = unsafe { MapVirtualKeyW(key as u32, TO_LETTER) } & 0x7fff_ffff;
    char::from_u32(letter).filter(|c| !c.is_control() && !c.is_whitespace())
}

/// Several keys as one writes them: Ctrl+F10.
pub fn names(keys: &[u16]) -> String {
    keys.iter().map(|k| name(*k)).collect::<Vec<_>>().join("+")
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Pad {
    pub packet: u32,
    pub buttons: u16,
    /// Left and right.
    pub triggers: [u8; 2],
    /// Left across and up, then the same of the right one.
    pub sticks: [i16; 4],
}

impl Pad {
    fn has(&self, key: u16) -> bool {
        const PULLED: u8 = 30;
        match key {
            LEFT_TRIGGER => self.triggers[0] > PULLED,
            RIGHT_TRIGGER => self.triggers[1] > PULLED,
            _ => PAD.iter().any(|(code, bit, _)| *code == key && self.buttons & bit != 0),
        }
    }
}

type GetState = unsafe extern "system" fn(u32, *mut Pad) -> u32;

fn get_state() -> Option<GetState> {
    static FOUND: std::sync::OnceLock<Option<GetState>> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| unsafe {
        let library = LoadLibraryA(c"xinput1_4.dll".as_ptr().cast());
        if library.is_null() {
            return None;
        }
        let found = GetProcAddress(library, c"XInputGetState".as_ptr().cast());
        // SAFETY: this is how Windows declares it.
        (!found.is_null()).then(|| std::mem::transmute::<*const std::ffi::c_void, GetState>(found))
    })
}

/// A controller as it is now, by its number from 0 to 3. None when it is not there, or has never been touched.
pub fn pad(number: usize) -> Option<Pad> {
    pads().get(number).copied().filter(|pad| pad.packet != 0)
}

/// The controllers now. Asking for one that is not there takes long, so that is done only now and then.
fn pads() -> [Pad; 4] {
    static LAST: Mutex<[(Pad, Option<Instant>); 4]> =
        Mutex::new([(Pad { packet: 0, buttons: 0, triggers: [0; 2], sticks: [0; 4] }, None); 4]);
    let Some(get_state) = get_state() else { return Default::default() };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    for (index, (pad, again)) in last.iter_mut().enumerate() {
        if again.is_some_and(|at| Instant::now() < at) {
            continue;
        }
        let mut now = Pad::default();
        let is_there = unsafe { get_state(index as u32, &mut now) } == 0;
        *pad = if is_there { now } else { Pad::default() };
        *again = Some(Instant::now() + Duration::from_millis(if is_there { 5 } else { 3000 }));
    }
    last.map(|(pad, _)| pad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_names() {
        assert_eq!(names(&[CTRL, ALT, 77]), "Ctrl+Alt+M");
        assert_eq!((name(113), name(97), name(0x5816)), ("F2".into(), "Num 1".into(), "Pad left stick".into()));
        assert_eq!(name(0x5820), "Key 22560");
    }

    #[test]
    fn a_controller_has_the_buttons_that_are_down() {
        let pad = Pad { buttons: 0x1040, triggers: [200, 0], ..Default::default() };
        let down: Vec<u16> = PAD.iter().map(|p| p.0).filter(|k| pad.has(*k)).collect();
        assert_eq!(down, [0x5800, LEFT_TRIGGER, 0x5816]);
    }
}
