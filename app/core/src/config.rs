//! The settings file: what each gesture does in each app, plus timing.
use crate::custom::{Custom, Kind};
use crate::keys;
use serde::{Deserialize, Serialize, Deserializer, Serializer, de::Error};
use std::{collections::BTreeMap, fmt, path::Path, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gesture {
    SwipeLeft, SwipeRight, SwipeUp, SwipeDown, One, Two, ThumbsUp, ThumbsDown, Chin, BothPalms,
    /// One you made, by its number.
    Custom(u32),
}

impl Gesture {
    pub const ALL: [Gesture; 10] = [
        Gesture::Chin,
        Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown,
        Gesture::One, Gesture::Two, Gesture::ThumbsUp,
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
}

/// Written in the file as short text such as "keys cmd+k", "type hello" or "open com.apple.Safari".
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Nothing,
    Keys(String),
    Type(String),
    /// Press Return, to send what Hex pasted.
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
    Click,
    DoubleClick,
    /// Stop watching for gestures until the turn-on gesture.
    TurnOff,
    Steps(Vec<Action>),
}

impl Action {
    /// Only makes sense for something you can keep doing, so not for swipes or movements.
    pub fn needs_holding(&self) -> bool { matches!(self, Action::Record) }
    fn is_single(&self) -> bool { self.needs_holding() || matches!(self, Action::ToggleRecord | Action::Help) }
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
            Action::Click => write!(f, "click"),
            Action::DoubleClick => write!(f, "double click"),
            Action::TurnOff => write!(f, "turn off"),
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
            ("click", "") => Action::Click,
            ("double", "click") => Action::DoubleClick,
            ("turn", "off") => Action::TurnOff,
            // Holding a shortcut down or repeating it are gone: older files press it once.
            ("hold" | "repeat", _) => Action::Keys(keys::parse(&need("a shortcut")?)?.text()),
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

/// What dictates when you put a finger on your chin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DictateWith { #[default] Hex, Keys, Commands }
impl DictateWith {
    pub const ALL: [DictateWith; 3] = [DictateWith::Hex, DictateWith::Keys, DictateWith::Commands];
    pub fn name(self) -> &'static str {
        match self { DictateWith::Hex => "Hex", DictateWith::Keys => "Keyboard shortcut", DictateWith::Commands => "Commands" }
    }
    pub fn how(self) -> &'static str {
        match self {
            DictateWith::Hex => "Starts and stops Hex directly. Hex pastes where you're typing.",
            DictateWith::Keys => "Presses your dictation app's own shortcut: Superwhisper, Wispr Flow, MacWhisper and the like. Set the app to paste where you're typing.",
            DictateWith::Commands => "Runs a command to start, one to stop, and one to throw it away, for apps you control from the Terminal.",
        }
    }
}

/// How dictation is driven. Hex's location is `hex_path`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dictation {
    pub with: DictateWith,
    /// The dictation app's shortcut, such as "alt+space" or "right option".
    pub keys: String,
    /// Held down while dictating, for apps that listen while the key is down. Otherwise it's
    /// pressed once to start and again to stop.
    pub hold: bool,
    /// Throws dictation away. Empty presses nothing.
    pub cancel_keys: String,
    pub start: String,
    pub stop: String,
    pub cancel: String,
}
impl Default for Dictation {
    fn default() -> Self {
        Dictation { with: DictateWith::Hex, keys: String::new(), hold: false, cancel_keys: "escape".into(), start: String::new(), stop: String::new(), cancel: String::new() }
    }
}
impl Dictation {
    /// What to call it in messages.
    pub fn app(&self) -> &'static str { if self.with == DictateWith::Hex { "Hex" } else { "Dictation" } }
}

/// How you scroll. Styles that use a finger count take that gesture over, like the cursor's pinch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScrollWith { Off, #[serde(alias = "flick")] Point, TwoFingers, OneFinger, Fingertips }
impl ScrollWith {
    pub const ALL: [ScrollWith; 5] = [ScrollWith::Point, ScrollWith::TwoFingers, ScrollWith::OneFinger, ScrollWith::Fingertips, ScrollWith::Off];
    pub fn name(self) -> &'static str {
        match self { ScrollWith::Off => "Off", ScrollWith::Point => "Point at the screen", ScrollWith::TwoFingers => "Drag two fingers",
                     ScrollWith::OneFinger => "Hold a finger", ScrollWith::Fingertips => "Fingertips together" }
    }
    pub fn how(self) -> &'static str {
        match self {
            ScrollWith::Off => "Scrolling is off.",
            ScrollWith::Point => "Point your index finger at the screen, angled a little to the side so it stands clear of your hand; that holds still. Tilt it up to scroll up, or down to scroll down; the farther you tilt, the faster. Aimed straight at the camera it can't be read, so nothing scrolls.",
            ScrollWith::TwoFingers => "Like a trackpad: two fingers up, the page follows your hand up and down. Curl your fingers to move back without scrolling.",
            ScrollWith::OneFinger => "Like a joystick: one finger up, then raise or lower your hand. The farther from where you started, the faster.",
            ScrollWith::Fingertips => "All your fingertips together on your thumb, then raise or lower your hand. The farther from where you started, the faster.",
        }
    }
    /// The finger count it takes over.
    pub fn gesture(self) -> Option<Gesture> {
        match self { ScrollWith::Point | ScrollWith::OneFinger => Some(Gesture::One), ScrollWith::TwoFingers => Some(Gesture::Two), _ => None }
    }
}

/// How you click while holding the cursor: touch your little finger to the pinch, or flick a finger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClickFinger { Off, Touch, Middle, Ring, Little }
impl ClickFinger {
    pub const ALL: [ClickFinger; 5] = [ClickFinger::Touch, ClickFinger::Middle, ClickFinger::Ring, ClickFinger::Little, ClickFinger::Off];
    pub fn name(self) -> &'static str {
        match self { ClickFinger::Off => "Off", ClickFinger::Touch => "Touch pinky", ClickFinger::Middle => "Flick middle",
                     ClickFinger::Ring => "Flick ring", ClickFinger::Little => "Flick pinky" }
    }
    /// What to do, for the cheat sheet.
    pub fn how(self) -> Option<&'static str> {
        match self { ClickFinger::Off => None, ClickFinger::Touch => Some("Pinching, touch your pinky to the pinch: click"),
                     ClickFinger::Middle => Some("Pinching, flick middle finger: click"), ClickFinger::Ring => Some("Pinching, flick ring finger: click"),
                     ClickFinger::Little => Some("Pinching, flick pinky: click") }
    }
}

/// Two gestures one after the other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Combo { pub first: Gesture, pub then: Gesture, pub action: Action }

/// How long the second gesture of a combo may take to follow the first.
pub const COMBO_WITHIN: f64 = 1.5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppProfile {
    pub name: String,
    pub bundle_id: String,
    #[serde(default)]
    pub gestures: Gestures,
    /// While the other hand holds the modifier pose.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modified: Gestures,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub combos: Vec<Combo>,
}

/// Changes to one gesture.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tweak {
    /// Never recognized.
    #[serde(skip_serializing_if = "is_false")]
    pub off: bool,
    /// Seconds to hold it, instead of the shared setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<f64>,
    /// Swipes: how far, in palm lengths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<f32>,
    /// Your own gestures: below 1 is stricter, above 1 more forgiving.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leeway: Option<f32>,
    /// Built-in gestures you recorded your own version of: only yours counts.
    #[serde(skip_serializing_if = "is_false")]
    pub only_mine: bool,
}
fn is_false(b: &bool) -> bool { !*b }

/// The hand pose that changes what the other hand's gestures do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Modifier { Off, Fist, Palm, OneFinger }
impl Modifier {
    pub const ALL: [Modifier; 4] = [Modifier::Fist, Modifier::Palm, Modifier::OneFinger, Modifier::Off];
    pub fn name(self) -> &'static str {
        match self { Modifier::Off => "Off", Modifier::Fist => "Fist", Modifier::Palm => "Open palm", Modifier::OneFinger => "One finger" }
    }
}

/// The gestures that run everything else.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Controls {
    /// `None` is an open palm held still.
    pub turn_on: Option<Gesture>,
    /// An open palm curled into a fist turns gestures off.
    pub curl_off: bool,
    /// The hand shape that moves the cursor. `None` is a pinch.
    pub cursor: Option<Gesture>,
    /// The cursor shape with both hands drags or zooms.
    pub two_hands: bool,
    /// Touching the middle finger to the pinch right clicks.
    pub right_click: bool,
    pub scroll_with: ScrollWith,
    pub modifier: Modifier,
    /// Uses your face to cancel out the bounce of walking.
    pub steady_walk: bool,
    /// 0 follows every movement, 1 is the steadiest.
    pub steadiness: f32,
    /// While holding the cursor, turning your head moves it left and right, to where you look.
    pub head_cursor: bool,
}
impl Default for Controls {
    fn default() -> Self {
        Controls { turn_on: None, curl_off: true, cursor: None, two_hands: true, right_click: true, scroll_with: ScrollWith::Point, modifier: Modifier::Fist,
                   steady_walk: true, steadiness: 0.5, head_cursor: false }
    }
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
    /// Screen points the cursor moves as your head turns from facing the camera to looking well
    /// to one side (about 40 degrees).
    pub head_speed: f32,
}
impl Motion {
    /// Palm lengths a swipe must travel. Up and down are shorter: a level hand is already
    /// unmistakable, and your hand often starts low in the picture.
    pub fn swipe_need(&self, g: Gesture) -> f32 {
        if matches!(g, Gesture::SwipeUp | Gesture::SwipeDown) { 0.7 * self.swipe_distance } else { self.swipe_distance }
    }
}
impl Default for Motion {
    fn default() -> Self {
        Motion { swipe_distance: 1.1, swipe_window: 0.4, swipe_cooldown: 1.0, scroll_deadzone: 0.25, scroll_speed: 1400.0, cursor_speed: 420.0, head_speed: 1600.0 }
    }
}

pub const GHOSTEX: &str = "com.madda.ghostex.host";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Goes up when new gestures get a built-in action, so an older file gains them once.
    #[serde(default = "no_version")]
    pub version: u32,
    /// Camera name, or empty for the Mac's default.
    pub camera: String,
    /// Ghostex session refs that always come first, so finger numbers stay put.
    pub pinned_sessions: Vec<String>,
    pub hex_path: String,
    pub dictation: Dictation,
    /// Ignore gestures while your head is turned away.
    pub pause_when_away: bool,
    /// The floating panel in the corner of the screen. Hidden, it still shows every gesture when asked.
    pub show_panel: bool,
    /// Tips in the panel when a gesture nearly works.
    pub coach: bool,
    pub click_finger: ClickFinger,
    pub controls: Controls,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tweaks: BTreeMap<Gesture, Tweak>,
    pub timing: Timing,
    pub motion: Motion,
    /// Used in any app that doesn't set the gesture itself.
    pub everywhere: Gestures,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub everywhere_modified: Gestures,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub combos: Vec<Combo>,
    pub apps: Vec<AppProfile>,
    /// Gestures you made. Kept in their own file, because the recordings are long.
    #[serde(skip)]
    pub custom: Vec<Custom>,
}

const VERSION: u32 = 2;
fn no_version() -> u32 { 0 }
/// With a fist in the other hand, swipes move between desktops and windows, everywhere.
fn mac_moves() -> Gestures {
    gestures(&[(Gesture::SwipeLeft, "keys ctrl+left"), (Gesture::SwipeRight, "keys ctrl+right"),
               (Gesture::SwipeUp, "keys ctrl+up"), (Gesture::SwipeDown, "keys ctrl+down")])
}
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
                   (One, "keys cmd+l")];
    let (name, list): (&str, &[(Gesture, &str)]) = match bundle_id {
        GHOSTEX => ("Ghostex", &[(SwipeLeft, "previous session"), (SwipeRight, "next session"), (One, "session 1"),
                                 (Two, "session 2")]),
        "com.brave.Browser" | "com.brave.browser" => ("Brave", &browser),
        "com.google.Chrome" => ("Chrome", &browser),
        "com.apple.Safari" => ("Safari", &browser),
        "com.tinyspeck.slackmacgap" => ("Slack", &[(SwipeLeft, "keys alt+shift+up"), (SwipeRight, "keys alt+shift+down"),
                                                   (One, "keys cmd+k")]),
        _ => return None,
    };
    Some(AppProfile { name: name.into(), bundle_id: bundle_id.into(), gestures: gestures(list), modified: Gestures::new(), combos: vec![] })
}

impl Default for Config {
    fn default() -> Self {
        let mut everywhere = gestures(&[(Gesture::SwipeUp, "open com.madda.ghostex.host"),
                                        (Gesture::SwipeDown, "open com.brave.Browser"), (Gesture::ThumbsUp, "send")]);
        everywhere.extend(newer_gestures());
        Config {
            version: VERSION,
            camera: String::new(),
            pinned_sessions: vec![],
            hex_path: "/Applications/Hex.app/Contents/MacOS/hex".into(),
            dictation: Dictation::default(),
            timing: Timing::default(),
            motion: Motion::default(),
            pause_when_away: true,
            show_panel: true,
            coach: false,
            click_finger: ClickFinger::Touch,
            controls: Controls::default(),
            tweaks: BTreeMap::new(),
            everywhere_modified: mac_moves(),
            combos: vec![],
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
        if self.is_control(gesture) { return None }
        self.app(bundle_id).and_then(|a| a.gestures.get(&gesture))
            .or_else(|| self.everywhere.get(&gesture))
            .filter(|a| **a != Action::Nothing)
    }
    /// With the modifier held. Falls back to nothing, not to the plain gesture, so nothing fires by surprise.
    pub fn modified_action(&self, bundle_id: &str, gesture: Gesture) -> Option<&Action> {
        if self.is_control(gesture) { return None }
        self.app(bundle_id).and_then(|a| a.modified.get(&gesture))
            .or_else(|| self.everywhere_modified.get(&gesture))
            .filter(|a| **a != Action::Nothing)
    }
    /// Combos for this app, then those for all apps.
    pub fn combos(&self, bundle_id: &str) -> Vec<&Combo> {
        self.app(bundle_id).map(|a| a.combos.iter().collect::<Vec<_>>()).unwrap_or_default().into_iter()
            .chain(self.combos.iter()).filter(|c| c.action != Action::Nothing).collect()
    }
    /// Turning on or moving the cursor, so it does nothing else.
    pub fn is_control(&self, g: Gesture) -> bool { [self.controls.turn_on, self.controls.cursor, self.controls.scroll_with.gesture()].contains(&Some(g)) }
    pub fn tweak(&self, g: Gesture) -> Tweak { self.tweaks.get(&g).cloned().unwrap_or_default() }
    pub fn custom(&self, id: u32) -> Option<&Custom> { self.custom.iter().find(|c| c.id == id) }
    /// Built-in gestures, then your own.
    pub fn all_gestures(&self) -> Vec<Gesture> {
        Gesture::ALL.into_iter().chain(self.custom.iter().filter(|c| c.replaces.is_none()).map(|c| Gesture::Custom(c.id))).collect()
    }
    /// What to call a gesture on screen.
    pub fn gesture_name(&self, g: Gesture) -> String {
        match g { Gesture::Custom(id) => self.custom(id).map_or_else(|| g.name(), |c| c.name.clone()), _ => g.name() }
    }
    pub fn can_hold(&self, g: Gesture) -> bool {
        match g { Gesture::Custom(id) => self.custom(id).is_some_and(|c| c.kind == Kind::Hold), _ => !g.is_swipe() }
    }
    /// Your recorded version of a built-in gesture.
    pub fn version_of(&self, g: Gesture) -> Option<&Custom> { self.custom.iter().find(|c| c.replaces == Some(g)) }
    pub fn remove_custom(&mut self, id: u32) {
        let g = Gesture::Custom(id);
        if let Some(c) = self.custom(id) && let Some(b) = c.replaces && let Some(t) = self.tweaks.get_mut(&b) { t.only_mine = false }
        self.custom.retain(|c| c.id != id);
        self.everywhere.remove(&g);
        self.everywhere_modified.remove(&g);
        self.combos.retain(|c| c.first != g && c.then != g);
        self.tweaks.remove(&g);
        for a in &mut self.apps { a.gestures.remove(&g); a.modified.remove(&g); a.combos.retain(|c| c.first != g && c.then != g); }
        for c in [&mut self.controls.turn_on, &mut self.controls.cursor] { if *c == Some(g) { *c = None } }
    }
    pub fn parse(text: &str) -> Result<Config, String> {
        let mut c: Config = read_retiring(text)?;
        if c.version < 1 { for (g, a) in newer_gestures() { c.everywhere.entry(g).or_insert(a); } }
        // Flicking the ring finger was the default but hardly ever caught; touching the pinky is.
        if c.version < 2 && c.click_finger == ClickFinger::Ring { c.click_finger = ClickFinger::Touch }
        if c.version < 2 { for (g, a) in mac_moves() { c.everywhere_modified.entry(g).or_insert(a); } }
        c.version = c.version.max(VERSION);
        let all = c.apps.iter().flat_map(|a| [&a.gestures, &a.modified]).chain([&c.everywhere, &c.everywhere_modified]);
        for (g, a) in all.flatten() {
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
                Ok(text) => c.custom = read_retiring::<CustomFile>(&text).map_err(|e| format!("Your own gestures: {e}"))?.gesture,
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

/// Gestures and actions that were taken out. Older files drop whatever mentions them instead of
/// failing to load. Scrolling is now fingertips together, everywhere.
const RETIRED: [&str; 3] = ["three fingers", "four fingers", "scroll"];
fn read_retiring<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    fn mentions(v: &toml::Value) -> bool {
        match v { toml::Value::String(s) => RETIRED.contains(&s.as_str()), toml::Value::Table(t) => t.values().any(mentions), _ => false }
    }
    fn retire(v: &mut toml::Value) {
        match v {
            toml::Value::Table(t) => {
                t.retain(|k, v| !RETIRED.contains(&k) && !matches!(v, toml::Value::String(s) if RETIRED.contains(&s.as_str())));
                t.iter_mut().for_each(|(_, v)| retire(v));
            }
            toml::Value::Array(a) => { a.retain(|v| !(v.is_table() && mentions(v))); a.iter_mut().for_each(retire) }
            _ => {}
        }
    }
    let mut v: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
    retire(&mut v);
    v.try_into().map_err(|e: toml::de::Error| e.to_string())
}

fn custom_path(config: &Path) -> std::path::PathBuf { config.with_file_name("my-gestures.toml") }
/// Never leaves a half-written file behind.
fn replace(path: &Path, text: &str) -> Result<(), String> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) { return Ok(()) }
    let temp = path.with_extension("toml.new");
    std::fs::write(&temp, text).and_then(|_| std::fs::rename(&temp, path)).map_err(|e| e.to_string())
}
