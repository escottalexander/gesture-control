//! Keyboard shortcuts written like "cmd+shift+k", and their macOS key codes.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Combo { pub cmd: bool, pub ctrl: bool, pub alt: bool, pub shift: bool, pub key: String, pub code: u16 }

const CODES: &[(&str, u16)] = &[
    ("a", 0), ("s", 1), ("d", 2), ("f", 3), ("h", 4), ("g", 5), ("z", 6), ("x", 7), ("c", 8), ("v", 9),
    ("b", 11), ("q", 12), ("w", 13), ("e", 14), ("r", 15), ("y", 16), ("t", 17), ("1", 18), ("2", 19),
    ("3", 20), ("4", 21), ("6", 22), ("5", 23), ("=", 24), ("9", 25), ("7", 26), ("-", 27), ("8", 28),
    ("0", 29), ("]", 30), ("o", 31), ("u", 32), ("[", 33), ("i", 34), ("p", 35), ("return", 36),
    ("l", 37), ("j", 38), ("'", 39), ("k", 40), (";", 41), ("\\", 42), (",", 43), ("/", 44), ("n", 45),
    ("m", 46), (".", 47), ("tab", 48), ("space", 49), ("`", 50), ("backspace", 51), ("escape", 53),
    ("f5", 96), ("f6", 97), ("f7", 98), ("f3", 99), ("f8", 100), ("f9", 101), ("f11", 103), ("f10", 109),
    ("f12", 111), ("home", 115), ("pageup", 116), ("delete", 117), ("f4", 118), ("end", 119), ("f2", 120),
    ("pagedown", 121), ("f1", 122), ("left", 123), ("right", 124), ("down", 125), ("up", 126),
    ("f13", 105), ("f14", 107), ("f15", 113), ("f16", 106), ("f17", 64), ("f18", 79), ("f19", 80), ("f20", 90),
];

/// Modifier keys pressed on their own, as dictation apps often use: name, key code, and the flags
/// macOS reports while it's down (the modifier plus which side it is).
const MODIFIERS: &[(&str, u16, u64)] = &[
    ("right option", 61, (1 << 19) | 0x40), ("left option", 58, (1 << 19) | 0x20),
    ("right command", 54, (1 << 20) | 0x10), ("left command", 55, (1 << 20) | 0x08),
    ("right shift", 60, (1 << 17) | 0x04), ("left shift", 56, (1 << 17) | 0x02),
    ("right control", 62, (1 << 18) | 0x2000), ("left control", 59, (1 << 18) | 0x01),
    ("fn", 63, 1 << 23),
];

/// A modifier key on its own, such as "right option": its key code and the flags while it's down.
pub fn lone_modifier(text: &str) -> Option<(u16, u64)> {
    let t = text.trim().to_lowercase().replace(['_', '-'], " ").replace(" alt", " option").replace(" cmd", " command").replace(" ctrl", " control");
    MODIFIERS.iter().find(|(n, _, _)| *n == t).map(|&(_, code, flags)| (code, flags))
}

/// Whether a shortcut is one that can be pressed: a combo such as "cmd+shift+d", or a modifier alone.
pub fn valid(text: &str) -> Result<(), String> {
    if lone_modifier(text).is_some() { Ok(()) } else { parse(text).map(|_| ()) }
}

pub fn parse(text: &str) -> Result<Combo, String> {
    let mut c = Combo { cmd: false, ctrl: false, alt: false, shift: false, key: String::new(), code: 0 };
    for part in text.split('+').map(|p| p.trim().to_lowercase()) {
        match part.as_str() {
            "cmd" | "command" => c.cmd = true,
            "ctrl" | "control" => c.ctrl = true,
            "alt" | "option" => c.alt = true,
            "shift" => c.shift = true,
            key => {
                let key = match key { "enter" => "return", "esc" => "escape", k => k };
                let found = CODES.iter().find(|(k, _)| *k == key);
                let Some((name, code)) = found else { return Err(format!("Unknown key \"{key}\"")) };
                if !c.key.is_empty() { return Err(format!("\"{text}\" has two keys")) }
                (c.key, c.code) = (name.to_string(), *code);
            }
        }
    }
    if c.key.is_empty() { Err(format!("\"{text}\" needs a key")) } else { Ok(c) }
}

impl Combo {
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (on, name) in [(self.ctrl, "ctrl+"), (self.alt, "alt+"), (self.shift, "shift+"), (self.cmd, "cmd+")] {
            if on { out += name }
        }
        out + &self.key
    }

    /// The way macOS menus write it.
    pub fn symbols(&self) -> String {
        let mut out = String::new();
        for (on, s) in [(self.ctrl, "⌃"), (self.alt, "⌥"), (self.shift, "⇧"), (self.cmd, "⌘")] {
            if on { out += s }
        }
        out + &match self.key.as_str() {
            "return" => "↩".into(), "tab" => "⇥".into(), "escape" => "Esc".into(), "space" => "Space".into(),
            "left" => "←".into(), "right" => "→".into(), "up" => "↑".into(), "down" => "↓".into(),
            "backspace" => "⌫".into(), k => k.to_uppercase(),
        }
    }
}

/// Mac actions that have a keyboard shortcut out of the box, for the action menu.
pub const MAC: &[(&str, &str)] = &[
    ("Next desktop", "ctrl+right"), ("Previous desktop", "ctrl+left"), ("Mission Control", "ctrl+up"),
    ("This app's windows", "ctrl+down"), ("Show desktop", "f11"), ("Spotlight", "cmd+space"),
    ("Switch to last app", "cmd+tab"), ("Next window of this app", "cmd+`"), ("Full screen", "ctrl+cmd+f"),
    ("Minimize window", "cmd+m"), ("Hide app", "cmd+h"), ("Close window", "cmd+w"), ("Quit app", "cmd+q"),
    ("Screenshot of an area", "cmd+shift+4"), ("Screenshot tools", "cmd+shift+5"), ("Lock screen", "ctrl+cmd+q"),
    ("Emoji and symbols", "ctrl+cmd+space"),
];

/// The Mac action a shortcut stands for, if it's one of those.
pub fn mac_name(combo: &str) -> Option<&'static str> {
    let c = parse(combo).ok()?;
    MAC.iter().find(|(_, k)| parse(k).is_ok_and(|m| m == c)).map(|(n, _)| *n)
}

impl Combo {
    /// Arrows, function and page keys only reach macOS's own shortcuts (switching desktops and
    /// the like) when marked as such, as a real keyboard does.
    pub fn special_flags(&self) -> u64 {
        const FN: u64 = 1 << 23;
        const KEYPAD: u64 = 1 << 21;
        match self.code {
            123..=126 => FN | KEYPAD,
            96..=122 => FN,
            _ => 0,
        }
    }
}
