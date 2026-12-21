//! Keyboard shortcuts written like "cmd+shift+k", the system's own shortcuts, and macOS key codes.

/// The system the app runs on. Shortcuts read a little differently on each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os { Mac, Windows, Linux }
pub const OS: Os = if cfg!(target_os = "windows") { Os::Windows } else if cfg!(target_os = "linux") { Os::Linux } else { Os::Mac };
impl Os {
    pub fn name(self) -> &'static str { match self { Os::Mac => "Mac", Os::Windows => "Windows", Os::Linux => "Linux" } }
}

/// A shortcut. On Windows and Linux, "cmd" means Ctrl, so one setup reads the same everywhere,
/// and "super" (or "win") is the Windows or Super key; on a Mac "super" means Command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Combo { pub cmd: bool, pub ctrl: bool, pub alt: bool, pub shift: bool, pub sup: bool, pub key: String, pub code: u16 }

/// Keys a Mac keyboard doesn't have. They have no Mac key code.
const NOT_ON_MAC: &[&str] = &["insert", "print", "menu"];
/// The key code for keys a Mac doesn't have.
pub const NO_CODE: u16 = u16::MAX;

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
    let t = lone_modifier_name(text)?;
    MODIFIERS.iter().find(|(n, _, _)| *n == t).map(|&(_, code, flags)| (code, flags))
}
/// A modifier key on its own, by its usual name: "right option", "left command", "fn" and so on.
/// "alt", "super" and "win" read as option and command.
pub fn lone_modifier_name(text: &str) -> Option<&'static str> {
    let t = format!(" {}", text.trim().to_lowercase().replace(['_', '-'], " "))
        .replace(" alt", " option").replace(" cmd", " command").replace(" ctrl", " control")
        .replace(" super", " command").replace(" windows", " command").replace(" win", " command");
    MODIFIERS.iter().find(|(n, _, _)| *n == t.trim()).map(|(n, _, _)| *n)
}

/// Every key name a shortcut can use, then the modifier keys that can be pressed on their own.
pub fn key_names() -> (Vec<&'static str>, Vec<&'static str>) {
    let extra = if OS == Os::Mac { &[][..] } else { NOT_ON_MAC };
    (CODES.iter().map(|(n, _)| *n).chain(extra.iter().copied()).collect(), MODIFIERS.iter().map(|(n, _, _)| *n).collect())
}

/// Whether a shortcut is one that can be pressed: a combo such as "cmd+shift+d", or a modifier alone.
pub fn valid(text: &str) -> Result<(), String> {
    if lone_modifier(text).is_some() { Ok(()) } else { parse(text).map(|_| ()) }
}

pub fn parse(text: &str) -> Result<Combo, String> { parse_for(text, OS) }

/// Reads a shortcut as it would be pressed on that system.
pub fn parse_for(text: &str, os: Os) -> Result<Combo, String> {
    let mut c = Combo { cmd: false, ctrl: false, alt: false, shift: false, sup: false, key: String::new(), code: 0 };
    for part in text.split('+').map(|p| p.trim().to_lowercase()) {
        match (part.as_str(), os) {
            ("cmd" | "command", Os::Mac) | ("super" | "win" | "windows" | "meta", Os::Mac) => c.cmd = true,
            ("cmd" | "command" | "ctrl" | "control", _) => c.ctrl = true,
            ("super" | "win" | "windows" | "meta", _) => c.sup = true,
            ("alt" | "option", _) => c.alt = true,
            ("shift", _) => c.shift = true,
            (key, _) => {
                let key = match key { "enter" => "return", "esc" => "escape", "pgup" => "pageup", "pgdn" => "pagedown", "del" => "delete", k => k };
                let found = CODES.iter().copied().find(|(k, _)| *k == key)
                    .or_else(|| NOT_ON_MAC.iter().find(|k| **k == key && os != Os::Mac).map(|k| (*k, NO_CODE)));
                let Some((name, code)) = found else { return Err(format!("Unknown key \"{key}\"")) };
                if !c.key.is_empty() { return Err(format!("\"{text}\" has two keys")) }
                (c.key, c.code) = (name.to_string(), code);
            }
        }
    }
    if c.key.is_empty() { Err(format!("\"{text}\" needs a key")) } else { Ok(c) }
}

/// A shortcut written the usual way, such as "ctrl+shift+t", keeping its modifiers as written, so
/// a settings file means the same on every system ("cmd" stays "cmd" rather than becoming Ctrl).
pub fn tidy(text: &str) -> Result<String, String> {
    let (mut mods, mut key) = ([false; 5], None);
    for part in text.split('+').map(|p| p.trim().to_lowercase()) {
        let slot = match part.as_str() {
            "ctrl" | "control" => 0, "alt" | "option" => 1, "shift" => 2, "super" | "win" | "windows" | "meta" => 3, "cmd" | "command" => 4,
            k => {
                let k = match k { "enter" => "return", "esc" => "escape", "pgup" => "pageup", "pgdn" => "pagedown", "del" => "delete", k => k };
                if !CODES.iter().any(|(n, _)| *n == k) && !NOT_ON_MAC.contains(&k) { return Err(format!("Unknown key \"{k}\"")) }
                if key.is_some() { return Err(format!("\"{text}\" has two keys")) }
                key = Some(k.to_string());
                continue;
            }
        };
        mods[slot] = true;
    }
    let key = key.ok_or_else(|| format!("\"{text}\" needs a key"))?;
    let names = ["ctrl+", "alt+", "shift+", "super+", "cmd+"];
    Ok(names.iter().zip(mods).filter(|(_, on)| *on).map(|(n, _)| *n).collect::<String>() + &key)
}

/// A key's name from its key code, such as "left" for 123.
pub fn name_of(code: u16) -> Option<&'static str> { CODES.iter().find(|(_, c)| *c == code).map(|(n, _)| *n) }

/// A menu's shortcut as text such as "cmd+shift+t", from the character a menu shows, its
/// modifiers (macOS's mask: 1 shift, 2 option, 4 control, 8 no command) and its key code if it has one.
pub fn from_menu(ch: &str, modifiers: i64, code: Option<u16>) -> Option<String> {
    let glyph = match ch.chars().next() {
        Some('\u{F700}') => Some("up"), Some('\u{F701}') => Some("down"), Some('\u{F702}') => Some("left"), Some('\u{F703}') => Some("right"),
        Some('\u{8}') => Some("backspace"), Some('\u{7f}') => Some("delete"), Some('\r') | Some('\u{3}') => Some("return"),
        Some('\u{1b}') => Some("escape"), Some('\t') => Some("tab"), Some(' ') => Some("space"),
        _ => None,
    };
    let plain = ch.trim().to_lowercase();
    let key = glyph.map(String::from)
        .or_else(|| (plain.chars().count() == 1 && CODES.iter().any(|(k, _)| *k == plain)).then_some(plain))
        .or_else(|| code.and_then(name_of).map(String::from))?;
    let c = Combo { cmd: modifiers & 8 == 0, shift: modifiers & 1 != 0, alt: modifiers & 2 != 0, ctrl: modifiers & 4 != 0, sup: false, code: 0, key };
    tidy(&c.text()).ok()
}

impl Combo {
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (on, name) in [(self.ctrl, "ctrl+"), (self.alt, "alt+"), (self.shift, "shift+"), (self.sup, "super+"), (self.cmd, "cmd+")] {
            if on { out += name }
        }
        out + &self.key
    }

    /// The way the system's menus write it: "⌘⇧T" on a Mac, "Ctrl+Shift+T" elsewhere.
    pub fn symbols(&self) -> String { self.symbols_for(OS) }
    pub fn symbols_for(&self, os: Os) -> String {
        if os != Os::Mac {
            let mut out = String::new();
            let sup = if os == Os::Windows { "Win+" } else { "Super+" };
            for (on, s) in [(self.ctrl || self.cmd, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+"), (self.sup, sup)] {
                if on { out += s }
            }
            return out + &match self.key.as_str() {
                "return" => "Enter".into(), "escape" => "Esc".into(), "pageup" => "Page Up".into(), "pagedown" => "Page Down".into(),
                "left" => "←".into(), "right" => "→".into(), "up" => "↑".into(), "down" => "↓".into(),
                k if k.len() > 1 => crate::controller::capital(k), k => k.to_uppercase(),
            };
        }
        let mut out = String::new();
        for (on, s) in [(self.ctrl, "⌃"), (self.alt, "⌥"), (self.shift, "⇧"), (self.cmd || self.sup, "⌘")] {
            if on { out += s }
        }
        out + &match self.key.as_str() {
            "return" => "↩".into(), "tab" => "⇥".into(), "escape" => "Esc".into(), "space" => "Space".into(),
            "left" => "←".into(), "right" => "→".into(), "up" => "↑".into(), "down" => "↓".into(),
            "backspace" => "⌫".into(), k => k.to_uppercase(),
        }
    }
}

/// The system's own actions that have a shortcut out of the box, for the action menu. The first
/// four are what the swipes do at first.
pub fn system() -> &'static [(&'static str, &'static str)] { system_for(OS) }
pub fn system_for(os: Os) -> &'static [(&'static str, &'static str)] {
    match os {
        Os::Mac => &[
            ("Previous desktop", "ctrl+left"), ("Next desktop", "ctrl+right"), ("Mission Control", "ctrl+up"),
            ("This app's windows", "ctrl+down"), ("Show desktop", "f11"), ("Spotlight", "cmd+space"),
            ("Switch to last app", "cmd+tab"), ("Next window of this app", "cmd+`"), ("Full screen", "ctrl+cmd+f"),
            ("Minimize window", "cmd+m"), ("Hide app", "cmd+h"), ("Close window", "cmd+w"), ("Quit app", "cmd+q"),
            ("Screenshot of an area", "cmd+shift+4"), ("Screenshot tools", "cmd+shift+5"), ("Lock screen", "ctrl+cmd+q"),
            ("Emoji and symbols", "ctrl+cmd+space"),
        ],
        Os::Windows => &[
            ("Previous desktop", "ctrl+super+left"), ("Next desktop", "ctrl+super+right"), ("Task view", "super+tab"),
            ("Show desktop", "super+d"), ("Search", "super+s"), ("Switch to last app", "alt+tab"),
            ("Maximize window", "super+up"), ("Minimize window", "super+down"), ("Snap window left", "super+left"),
            ("Snap window right", "super+right"), ("Close window", "alt+f4"), ("File Explorer", "super+e"),
            ("Screenshot of an area", "shift+super+s"), ("Emoji", "super+."), ("Voice typing", "super+h"), ("Settings", "super+i"),
        ],
        Os::Linux => &[
            ("Previous workspace", "super+pageup"), ("Next workspace", "super+pagedown"), ("Activities overview", "super+s"),
            ("All apps", "super+a"), ("Switch to last app", "alt+tab"),
            ("Maximize window", "super+up"), ("Hide window", "super+h"), ("Snap window left", "super+left"),
            ("Snap window right", "super+right"), ("Close window", "alt+f4"), ("Screenshot", "print"), ("Lock screen", "super+l"),
        ],
    }
}

/// Editing text, for the action menu.
pub fn editing() -> &'static [(&'static str, &'static str)] { editing_for(OS) }
pub fn editing_for(os: Os) -> &'static [(&'static str, &'static str)] {
    match os {
        Os::Mac => &[
            ("Backspace", "backspace"), ("Delete word", "alt+backspace"), ("Delete line", "cmd+backspace"), ("Select all", "cmd+a"),
            ("Undo", "cmd+z"), ("Redo", "cmd+shift+z"), ("Copy", "cmd+c"), ("Cut", "cmd+x"), ("Paste", "cmd+v"),
        ],
        Os::Windows => &[
            ("Backspace", "backspace"), ("Delete word", "ctrl+backspace"), ("Select all", "ctrl+a"),
            ("Undo", "ctrl+z"), ("Redo", "ctrl+y"), ("Copy", "ctrl+c"), ("Cut", "ctrl+x"), ("Paste", "ctrl+v"),
        ],
        Os::Linux => &[
            ("Backspace", "backspace"), ("Delete word", "ctrl+backspace"), ("Select all", "ctrl+a"),
            ("Undo", "ctrl+z"), ("Redo", "ctrl+shift+z"), ("Copy", "ctrl+c"), ("Cut", "ctrl+x"), ("Paste", "ctrl+v"),
        ],
    }
}

/// The shortcut for one of the system or editing actions by name, such as "Undo".
pub fn named(name: &str) -> Option<&'static str> { named_for(name, OS) }
pub fn named_for(name: &str, os: Os) -> Option<&'static str> {
    system_for(os).iter().chain(editing_for(os)).find(|(n, _)| *n == name).map(|(_, k)| *k)
}
/// Whether two shortcuts press the same keys.
pub fn same(a: &str, b: &str) -> bool { matches!((parse(a), parse(b)), (Ok(a), Ok(b)) if a == b) }
/// The swipes' shortcuts at first: previous and next desktop, then up and down.
pub fn desktop_moves(os: Os) -> [&'static str; 4] {
    let s = system_for(os);
    [s[0].1, s[1].1, s[2].1, s[3].1]
}

/// The system or editing action a shortcut stands for, if it's one of those.
pub fn system_name(combo: &str) -> Option<&'static str> {
    let c = parse(combo).ok()?;
    system().iter().chain(editing()).find(|(_, k)| parse(k).is_ok_and(|m| m == c)).map(|(n, _)| *n)
}
/// Deleting keys repeat while the gesture is held, as the key does.
pub fn repeats(combo: &str) -> bool {
    parse(combo).is_ok_and(|c| c.key == "backspace" || c.key == "delete")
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
