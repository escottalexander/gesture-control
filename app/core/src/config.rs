//! The settings file: what each gesture does in each app, plus timing.
use crate::custom::{Custom, Kind};
use crate::keys;
use serde::{Deserialize, Serialize, Deserializer, Serializer, de::Error};
use std::{collections::BTreeMap, fmt, path::Path, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gesture {
    SwipeLeft, SwipeRight, SwipeUp, SwipeDown, One, Two, Three, Four, ThumbsUp, ThumbsDown, Chin, BothPalms,
    /// One you made, by its number.
    Custom(u32),
}

impl Gesture {
    pub const ALL: [Gesture; 12] = [
        Gesture::Chin,
        Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown,
        Gesture::One, Gesture::Two, Gesture::Three, Gesture::Four, Gesture::ThumbsUp,
        Gesture::ThumbsDown, Gesture::BothPalms,
    ];
    /// What the settings file calls it.
    pub fn name(self) -> String {
        match self {
            Gesture::Custom(n) => return format!("custom {n}"),
            Gesture::ThumbsDown => "thumbs down", Gesture::Chin => "finger on chin", Gesture::BothPalms => "both palms",
            Gesture::SwipeLeft => "swipe left", Gesture::SwipeRight => "swipe right",
            Gesture::SwipeUp => "swipe up", Gesture::SwipeDown => "swipe down",
            Gesture::One => "one finger", Gesture::Two => "two fingers",
            Gesture::Three => "three fingers", Gesture::Four => "four fingers",
            Gesture::ThumbsUp => "thumbs up",
        }.into()
    }
    pub fn parse(t: &str) -> Option<Gesture> {
        if let Some(n) = t.strip_prefix("custom ") { return n.parse().ok().map(Gesture::Custom) }
        Gesture::ALL.into_iter().find(|g| g.name() == t)
    }
    pub fn is_swipe(self) -> bool {
        matches!(self, Gesture::SwipeLeft | Gesture::SwipeRight | Gesture::SwipeUp | Gesture::SwipeDown)
    }
    /// Scrolling needs a pose you can hold while moving.
    pub fn can_scroll(self) -> bool {
        matches!(self, Gesture::One | Gesture::Two | Gesture::Three | Gesture::Four)
    }
}

/// Written in the file as short text such as "keys cmd+k", "scroll" or "open com.apple.Safari".
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Nothing,
    Keys(String),
    Type(String),
    Scroll,
    /// Send the waiting transcript, or press Return if there isn't one.
    Confirm,
    OpenApp(String),
    OpenUrl(String),
    Run(String),
    Session(usize),
    NextSession,
    PreviousSession,
    /// Dictate for as long as the gesture is held.
    Record,
    /// Start dictating, or finish if already dictating.
    ToggleRecord,
    /// Show what every gesture does.
    Help,
    /// Keep a shortcut pressed for as long as the gesture is held.
    HoldKeys(String),
    /// Press a shortcut again and again for as long as the gesture is held.
    RepeatKeys(String),
    Steps(Vec<Action>),
}

impl Action {
    /// Only makes sense for something you can keep doing, so not for swipes or movements.
    pub fn needs_holding(&self) -> bool { matches!(self, Action::Record | Action::HoldKeys(_) | Action::RepeatKeys(_)) }
    fn is_single(&self) -> bool { self.needs_holding() || matches!(self, Action::Scroll | Action::ToggleRecord | Action::Help) }
    /// The editor's one-line form for several steps: "keys cmd+k; type general; keys return".
    pub fn parse_steps(text: &str) -> Result<Action, String> {
        let steps = text.split(';').filter(|s| !s.trim().is_empty()).map(str::parse).collect::<Result<Vec<Action>, _>>()?;
        if steps.len() > 1 && let Some(a) = steps.iter().find(|a| a.is_single()) { return Err(format!("\"{a}\" can't be one of several steps")) }
        match steps.len() {
            0 => Err("Write at least one step".into()),
            1 => Ok(steps.into_iter().next().unwrap()),
            _ => Ok(Action::Steps(steps)),
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Action::Nothing => write!(f, "nothing"),
            Action::Keys(k) => write!(f, "keys {k}"),
            Action::Type(t) => write!(f, "type {t}"),
            Action::Scroll => write!(f, "scroll"),
            Action::Confirm => write!(f, "send"),
            Action::OpenApp(b) => write!(f, "open {b}"),
            Action::OpenUrl(u) => write!(f, "url {u}"),
            Action::Run(c) => write!(f, "run {c}"),
            Action::Session(n) => write!(f, "session {n}"),
            Action::NextSession => write!(f, "next session"),
            Action::PreviousSession => write!(f, "previous session"),
            Action::Record => write!(f, "record"),
            Action::ToggleRecord => write!(f, "toggle recording"),
            Action::Help => write!(f, "show gestures"),
            Action::HoldKeys(k) => write!(f, "hold {k}"),
            Action::RepeatKeys(k) => write!(f, "repeat {k}"),
            Action::Steps(s) => write!(f, "{}", s.iter().map(|a| a.to_string()).collect::<Vec<_>>().join("; ")),
        }
    }
}

impl FromStr for Action {
    type Err = String;
    fn from_str(s: &str) -> Result<Action, String> {
        let s = s.trim();
        let (word, rest) = s.split_once(char::is_whitespace).map_or((s, ""), |(a, b)| (a, b.trim()));
        let need = |what: &str| if rest.is_empty() { Err(format!("\"{s}\" needs {what}")) } else { Ok(rest.to_string()) };
        Ok(match (word, rest) {
            ("nothing", "") => Action::Nothing,
            ("scroll", "") => Action::Scroll,
            ("send", "") => Action::Confirm,
            ("next", "session") => Action::NextSession,
            ("previous", "session") => Action::PreviousSession,
            ("session", n) => match n.parse() {
                Ok(n) if n >= 1 => Action::Session(n),
                _ => return Err(format!("\"{s}\" needs a session number")),
            },
            ("record", "") => Action::Record,
            ("toggle", "recording") => Action::ToggleRecord,
            ("show", "gestures") => Action::Help,
            ("hold", _) => Action::HoldKeys(keys::parse(&need("a shortcut")?)?.text()),
            ("repeat", _) => Action::RepeatKeys(keys::parse(&need("a shortcut")?)?.text()),
            ("keys", _) => Action::Keys(keys::parse(&need("a shortcut")?)?.text()),
            ("type", _) => Action::Type(need("text")?),
            ("open", _) => Action::OpenApp(need("an app")?),
            ("url", _) => Action::OpenUrl(need("a link")?),
            ("run", _) => Action::Run(need("a command")?),
            _ => return Err(format!("Unknown action \"{s}\"")),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum ActionText { One(String), Many(Vec<String>) }

impl Serialize for Action {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Action::Steps(steps) => ActionText::Many(steps.iter().map(|a| a.to_string()).collect()).serialize(s),
            a => ActionText::One(a.to_string()).serialize(s),
        }
    }
}
impl<'de> Deserialize<'de> for Action {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match ActionText::deserialize(d)? {
            ActionText::One(t) => t.parse().map_err(D::Error::custom),
            ActionText::Many(v) => {
                let steps = v.iter().map(|t| t.parse()).collect::<Result<Vec<Action>, _>>().map_err(D::Error::custom)?;
                if let Some(a) = steps.iter().find(|a| a.is_single()) { return Err(D::Error::custom(format!("\"{a}\" can't be one of several steps"))) }
                Ok(Action::Steps(steps))
            }
        }
    }
}
impl Serialize for Gesture {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&self.name()) }
}
impl<'de> Deserialize<'de> for Gesture {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let t = String::deserialize(d)?;
        Gesture::parse(&t).ok_or_else(|| D::Error::custom(format!("Unknown gesture \"{t}\"")))
    }
}

pub type Gestures = BTreeMap<Gesture, Action>;

/// The finger you flick to click while pinching.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClickFinger { Off, Middle, Ring, Little }
impl ClickFinger {
    pub const ALL: [ClickFinger; 4] = [ClickFinger::Middle, ClickFinger::Ring, ClickFinger::Little, ClickFinger::Off];
    pub fn name(self) -> &'static str {
        match self { ClickFinger::Off => "Off", ClickFinger::Middle => "Middle", ClickFinger::Ring => "Ring", ClickFinger::Little => "Little" }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppProfile {
    pub name: String,
    pub bundle_id: String,
    #[serde(default)]
    pub gestures: Gestures,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timing {
    pub wake_hold: f64, pub pinch_hold: f64, pub chin_hold: f64,
    /// How long your finger can leave your chin before recording stops.
    pub chin_release: f64, pub fist_hold: f64, pub count_hold: f64,
    pub thumb_hold: f64, pub scroll_hold: f64,
    /// A shorter recording than this is thrown away.
    pub min_recording: f64,
}
impl Default for Timing {
    fn default() -> Self {
        Timing { wake_hold: 0.5, pinch_hold: 0.1, chin_hold: 0.2, chin_release: 0.45, fist_hold: 0.4, count_hold: 0.5,
                 thumb_hold: 0.7, scroll_hold: 0.25, min_recording: 0.4 }
    }
}

/// Distances are in palm lengths, so how far you stand from the camera doesn't matter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    pub swipe_distance: f32, pub swipe_window: f64, pub swipe_cooldown: f64,
    pub scroll_deadzone: f32, pub scroll_speed: f32,
    /// Screen points the cursor moves per palm length.
    pub cursor_speed: f32,
}
impl Default for Motion {
    fn default() -> Self {
        Motion { swipe_distance: 1.1, swipe_window: 0.4, swipe_cooldown: 1.0, scroll_deadzone: 0.25, scroll_speed: 1400.0, cursor_speed: 420.0 }
    }
}

pub const GHOSTEX: &str = "com.madda.ghostex.host";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Goes up when new gestures get a built-in action, so an older file gains them once.
    #[serde(default = "no_version")]
    pub version: u32,
    /// Practice mode shows what would be sent, run or submitted without doing it.
    pub practice: bool,
    /// Camera name, or empty for the Mac's default.
    pub camera: String,
    /// Ghostex session refs that always come first, so finger numbers stay put.
    pub pinned_sessions: Vec<String>,
    pub hex_path: String,
    /// Ignore gestures while your head is turned away.
    pub pause_when_away: bool,
    /// Jump to the nearest button or text box when you let go of the cursor.
    pub snap: bool,
    pub click_finger: ClickFinger,
    pub timing: Timing,
    pub motion: Motion,
    /// Used in any app that doesn't set the gesture itself.
    pub everywhere: Gestures,
    pub apps: Vec<AppProfile>,
    /// Gestures you made. Kept in their own file, because the recordings are long.
    #[serde(skip)]
    pub custom: Vec<Custom>,
}

const VERSION: u32 = 1;
fn no_version() -> u32 { 0 }
fn newer_gestures() -> Gestures {
    gestures(&[(Gesture::Chin, "record"), (Gesture::ThumbsDown, "keys cmd+z"), (Gesture::BothPalms, "show gestures")])
}
#[derive(Default, Serialize, Deserialize)]
struct CustomFile { #[serde(default)] gesture: Vec<Custom> }

fn gestures(list: &[(Gesture, &str)]) -> Gestures {
    list.iter().map(|(g, a)| (*g, a.parse().expect("built-in action"))).collect()
}

/// Ready-made setups offered when you add an app.
pub fn preset(bundle_id: &str) -> Option<AppProfile> {
    use Gesture::*;
    let browser = [(SwipeLeft, "keys ctrl+shift+tab"), (SwipeRight, "keys ctrl+tab"),
                   (One, "keys cmd+l"), (Two, "scroll"), (Three, "keys cmd+[")];
    let (name, list): (&str, &[(Gesture, &str)]) = match bundle_id {
        GHOSTEX => ("Ghostex", &[(SwipeLeft, "previous session"), (SwipeRight, "next session"), (One, "session 1"),
                                 (Two, "session 2"), (Three, "session 3"), (Four, "session 4")]),
        "com.brave.Browser" | "com.brave.browser" => ("Brave", &browser),
        "com.google.Chrome" => ("Chrome", &browser),
        "com.apple.Safari" => ("Safari", &browser),
        "com.tinyspeck.slackmacgap" => ("Slack", &[(SwipeLeft, "keys alt+shift+up"), (SwipeRight, "keys alt+shift+down"),
                                                   (One, "keys cmd+k"), (Two, "scroll")]),
        _ => return None,
    };
    Some(AppProfile { name: name.into(), bundle_id: bundle_id.into(), gestures: gestures(list) })
}

impl Default for Config {
    fn default() -> Self {
        let mut everywhere = gestures(&[(Gesture::SwipeUp, "open com.madda.ghostex.host"),
                                        (Gesture::SwipeDown, "open com.brave.Browser"), (Gesture::ThumbsUp, "send")]);
        everywhere.extend(newer_gestures());
        Config {
            version: VERSION,
            practice: true,
            camera: String::new(),
            pinned_sessions: vec![],
            hex_path: "/Applications/Hex.app/Contents/MacOS/hex".into(),
            timing: Timing::default(),
            motion: Motion::default(),
            pause_when_away: true,
            snap: true,
            click_finger: ClickFinger::Ring,
            everywhere,
            custom: vec![],
            apps: [GHOSTEX, "com.brave.Browser", "com.tinyspeck.slackmacgap"].into_iter().filter_map(preset).collect(),
        }
    }
}

impl Config {
    pub fn app(&self, bundle_id: &str) -> Option<&AppProfile> {
        self.apps.iter().find(|a| a.bundle_id.eq_ignore_ascii_case(bundle_id))
    }
    /// What a gesture does with this app in front. An app's own setting wins, even if it is "nothing".
    pub fn action(&self, bundle_id: &str, gesture: Gesture) -> Option<&Action> {
        self.app(bundle_id).and_then(|a| a.gestures.get(&gesture))
            .or_else(|| self.everywhere.get(&gesture))
            .filter(|a| **a != Action::Nothing)
    }
    pub fn custom(&self, id: u32) -> Option<&Custom> { self.custom.iter().find(|c| c.id == id) }
    /// Built-in gestures, then your own.
    pub fn all_gestures(&self) -> Vec<Gesture> {
        Gesture::ALL.into_iter().chain(self.custom.iter().map(|c| Gesture::Custom(c.id))).collect()
    }
    /// What to call a gesture on screen.
    pub fn gesture_name(&self, g: Gesture) -> String {
        match g { Gesture::Custom(id) => self.custom(id).map_or_else(|| g.name(), |c| c.name.clone()), _ => g.name() }
    }
    pub fn can_hold(&self, g: Gesture) -> bool {
        match g { Gesture::Custom(id) => self.custom(id).is_some_and(|c| c.kind == Kind::Hold), _ => !g.is_swipe() }
    }
    pub fn remove_custom(&mut self, id: u32) {
        self.custom.retain(|c| c.id != id);
        self.everywhere.remove(&Gesture::Custom(id));
        for a in &mut self.apps { a.gestures.remove(&Gesture::Custom(id)); }
    }
    pub fn parse(text: &str) -> Result<Config, String> {
        let mut c: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        if c.version < 1 { for (g, a) in newer_gestures() { c.everywhere.entry(g).or_insert(a); } }
        c.version = c.version.max(VERSION);
        let all = c.apps.iter().map(|a| &a.gestures).chain([&c.everywhere]);
        for (g, a) in all.flatten() {
            if *a == Action::Scroll && !g.can_scroll() {
                return Err(format!("\"{}\" can't scroll; use one to four fingers", g.name()));
            }
            if a.needs_holding() && g.is_swipe() { return Err(format!("\"{}\" is over too fast for \"{a}\"", g.name())) }
        }
        Ok(c)
    }
    /// A missing file means a first run. A broken one is an error, so it never gets overwritten.
    pub fn load(path: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e.to_string()),
        }.and_then(|mut c| {
            match std::fs::read_to_string(custom_path(path)) {
                Ok(text) => c.custom = toml::from_str::<CustomFile>(&text).map_err(|e| format!("Your own gestures: {e}"))?.gesture,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
            Ok(c)
        })
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())? }
        let custom = custom_path(path);
        if !self.custom.is_empty() || custom.exists() {
            replace(&custom, &toml::to_string(&CustomFile { gesture: self.custom.clone() }).map_err(|e| e.to_string())?)?;
        }
        replace(path, &text)
    }
}

fn custom_path(config: &Path) -> std::path::PathBuf { config.with_file_name("my-gestures.toml") }
/// Never leaves a half-written file behind.
fn replace(path: &Path, text: &str) -> Result<(), String> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) { return Ok(()) }
    let temp = path.with_extension("toml.new");
    std::fs::write(&temp, text).and_then(|_| std::fs::rename(&temp, path)).map_err(|e| e.to_string())
}
