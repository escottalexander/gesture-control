//! The settings file: what each gesture does in each app, plus timing.
use crate::keys;
use serde::{Deserialize, Serialize, Deserializer, Serializer, de::Error};
use std::{collections::BTreeMap, fmt, path::Path, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gesture { SwipeLeft, SwipeRight, SwipeUp, SwipeDown, One, Two, Three, Four, ThumbsUp }

impl Gesture {
    pub const ALL: [Gesture; 9] = [
        Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown,
        Gesture::One, Gesture::Two, Gesture::Three, Gesture::Four, Gesture::ThumbsUp,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Gesture::SwipeLeft => "swipe left", Gesture::SwipeRight => "swipe right",
            Gesture::SwipeUp => "swipe up", Gesture::SwipeDown => "swipe down",
            Gesture::One => "one finger", Gesture::Two => "two fingers",
            Gesture::Three => "three fingers", Gesture::Four => "four fingers",
            Gesture::ThumbsUp => "thumbs up",
        }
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
    Steps(Vec<Action>),
}

impl Action {
    /// The editor's one-line form for several steps: "keys cmd+k; type general; keys return".
    pub fn parse_steps(text: &str) -> Result<Action, String> {
        let steps = text.split(';').filter(|s| !s.trim().is_empty()).map(str::parse).collect::<Result<Vec<Action>, _>>()?;
        if steps.len() > 1 && steps.contains(&Action::Scroll) { return Err("Scroll can't be one of several steps".into()) }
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
                if steps.contains(&Action::Scroll) { return Err(D::Error::custom("scroll can't be one of several steps")) }
                Ok(Action::Steps(steps))
            }
        }
    }
}
impl Serialize for Gesture {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.serialize_str(self.name()) }
}
impl<'de> Deserialize<'de> for Gesture {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let t = String::deserialize(d)?;
        Gesture::ALL.into_iter().find(|g| g.name() == t)
            .ok_or_else(|| D::Error::custom(format!("Unknown gesture \"{t}\"")))
    }
}

pub type Gestures = BTreeMap<Gesture, Action>;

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
    pub wake_hold: f64, pub pinch_hold: f64, pub fist_hold: f64, pub count_hold: f64,
    pub thumb_hold: f64, pub scroll_hold: f64, pub awake_for: f64, pub min_recording: f64,
}
impl Default for Timing {
    fn default() -> Self {
        Timing { wake_hold: 0.5, pinch_hold: 0.12, fist_hold: 0.4, count_hold: 0.5,
                 thumb_hold: 0.7, scroll_hold: 0.25, awake_for: 7.0, min_recording: 0.7 }
    }
}

/// Distances are in palm lengths, so how far you stand from the camera doesn't matter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    pub swipe_distance: f32, pub swipe_window: f64, pub swipe_cooldown: f64,
    pub scroll_deadzone: f32, pub scroll_speed: f32,
}
impl Default for Motion {
    fn default() -> Self {
        Motion { swipe_distance: 1.1, swipe_window: 0.4, swipe_cooldown: 1.0, scroll_deadzone: 0.25, scroll_speed: 1400.0 }
    }
}

pub const GHOSTEX: &str = "com.madda.ghostex.host";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Practice mode shows what would be sent, run or submitted without doing it.
    pub practice: bool,
    /// Camera name, or empty for the Mac's default.
    pub camera: String,
    /// Ghostex session refs that always come first, so finger numbers stay put.
    pub pinned_sessions: Vec<String>,
    pub hex_path: String,
    pub timing: Timing,
    pub motion: Motion,
    /// Used in any app that doesn't set the gesture itself.
    pub everywhere: Gestures,
    pub apps: Vec<AppProfile>,
}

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
        Config {
            practice: true,
            camera: String::new(),
            pinned_sessions: vec![],
            hex_path: "/Applications/Hex.app/Contents/MacOS/hex".into(),
            timing: Timing::default(),
            motion: Motion::default(),
            everywhere: gestures(&[(Gesture::SwipeUp, "open com.madda.ghostex.host"),
                                   (Gesture::SwipeDown, "open com.brave.Browser"), (Gesture::ThumbsUp, "send")]),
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
    pub fn parse(text: &str) -> Result<Config, String> {
        let c: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        let all = c.apps.iter().map(|a| &a.gestures).chain([&c.everywhere]);
        for (g, a) in all.flatten() {
            if *a == Action::Scroll && !g.can_scroll() {
                return Err(format!("\"{}\" can't scroll; use one to four fingers", g.name()));
            }
        }
        Ok(c)
    }
    /// A missing file means a first run. A broken one is an error, so it never gets overwritten.
    pub fn load(path: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())? }
        let temp = path.with_extension("toml.new");
        std::fs::write(&temp, text).and_then(|_| std::fs::rename(&temp, path)).map_err(|e| e.to_string())
    }
}
