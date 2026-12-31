//! The settings file: what each gesture does in each app, plus timing.
use crate::custom::{Custom, Kind};
use crate::fit::Fit;
use crate::keys;
use serde::{Deserialize, Serialize, Deserializer, Serializer, de::Error};
use std::{collections::BTreeMap, fmt, path::Path, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gesture {
    SwipeLeft, SwipeRight, SwipeUp, SwipeDown, One, Two, ThumbsUp, ThumbsDown, Chin, BothPalms,
    /// A fist with the thumb pointing left, like the arrow on the delete key.
    ThumbLeft,
    /// Index and little finger up, the middle two curled.
    RockOn,
    /// One you made, by its number.
    Custom(u32),
}

impl Gesture {
    pub const ALL: [Gesture; 12] = [
        Gesture::Chin,
        Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown,
        Gesture::One, Gesture::Two, Gesture::ThumbsUp,
        Gesture::ThumbsDown, Gesture::BothPalms, Gesture::ThumbLeft, Gesture::RockOn,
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
            Gesture::ThumbLeft => "thumb left", Gesture::RockOn => "rock on",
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
    /// Press Return, to send what dictation pasted.
    Confirm,
    OpenApp(String),
    OpenUrl(String),
    Run(String),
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
            ("record", "") => Action::Record,
            ("toggle", "recording") => Action::ToggleRecord,
            ("show", "gestures") => Action::Help,
            ("click", "") => Action::Click,
            ("double", "click") => Action::DoubleClick,
            ("turn", "off") => Action::TurnOff,
            // Holding a shortcut down or repeating it are gone: older files press it once.
            ("hold" | "repeat", _) => Action::Keys(keys::tidy(&need("a shortcut")?)?),
            ("keys", _) => Action::Keys(keys::tidy(&need("a shortcut")?)?),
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
pub enum DictateWith { #[default] Keys, Commands }
impl DictateWith {
    pub const ALL: [DictateWith; 2] = [DictateWith::Keys, DictateWith::Commands];
    pub fn name(self) -> &'static str {
        match self { DictateWith::Keys => "Keyboard shortcut", DictateWith::Commands => "Commands" }
    }
    pub fn how(self) -> &'static str {
        match self {
            DictateWith::Keys => "Presses your dictation app's own shortcut. Set the app to paste where you're typing.",
            DictateWith::Commands => "Runs a command to start, one to stop, and one to throw it away, for apps you control from a terminal.",
        }
    }
}

/// How dictation is driven: any dictation app, through its shortcut or its command line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dictation {
    /// The dictation app's name, for messages. Empty says "Dictation".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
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
        Dictation { name: String::new(), with: DictateWith::Keys, keys: String::new(), hold: false, cancel_keys: "escape".into(), start: String::new(), stop: String::new(), cancel: String::new() }
    }
}
impl Dictation {
    /// What to call it in messages.
    pub fn app(&self) -> &str { if self.name.trim().is_empty() { "Dictation" } else { self.name.trim() } }
    /// Whether there is anything to start dictation with.
    pub fn is_set_up(&self) -> bool {
        match self.with { DictateWith::Keys => !self.keys.trim().is_empty(), DictateWith::Commands => !self.start.trim().is_empty() }
    }
}

/// How you scroll. Pointing takes over the one-finger gesture, like the cursor's pinch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScrollWith {
    Off,
    // Older files may name styles that were taken out: they point now.
    #[serde(alias = "flick", alias = "two-fingers", alias = "one-finger", alias = "fingertips")]
    Point,
}
impl ScrollWith {
    pub const ALL: [ScrollWith; 2] = [ScrollWith::Point, ScrollWith::Off];
    pub fn name(self) -> &'static str {
        match self { ScrollWith::Off => "Off", ScrollWith::Point => "Point at the screen" }
    }
    pub fn how(self) -> &'static str {
        match self {
            ScrollWith::Off => "Scrolling is off.",
            ScrollWith::Point => "Point your index finger at the screen, angled a little to the side so it stands clear of your hand; that holds still. Tilt it up to scroll up, or down to scroll down; the farther you tilt, the faster. Aimed straight at the camera it can't be read, so nothing scrolls.",
        }
    }
    /// The finger count it takes over.
    pub fn gesture(self) -> Option<Gesture> {
        match self { ScrollWith::Point => Some(Gesture::One), ScrollWith::Off => None }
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
    /// While holding the cursor, turning your hand left or right, around an upright pole, moves it too, by as much as you turn.
    pub turn_cursor: bool,
}
impl Default for Controls {
    fn default() -> Self {
        Controls { turn_on: None, curl_off: true, cursor: None, two_hands: true, right_click: true, scroll_with: ScrollWith::Point, modifier: Modifier::Fist,
                   steady_walk: true, steadiness: 0.5, turn_cursor: true }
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
        Timing { wake_hold: 1.0, pinch_hold: 0.1, chin_hold: 0.2, chin_release: 0.45, fist_hold: 0.4, count_hold: 0.5,
                 thumb_hold: 0.7, scroll_hold: 0.25, min_recording: 0.4 }
    }
}

/// Distances are in palm lengths, so how far you stand from the camera doesn't matter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    pub swipe_distance: f32, pub swipe_window: f64, pub swipe_cooldown: f64,
    /// How fast a swipe must get, in palm lengths a second. Slower is a hand moving about.
    pub swipe_speed: f32,
    /// This fast, it's a swipe even right at your face, where slower ones are taken for scratching or brushing hair.
    pub swipe_quick: f32,
    /// A hand this large, as a share of your face's height, is held out in front of it rather than touching it.
    pub swipe_in_front: f32,
    /// How far from upright the hand may lean while swiping left or right, in degrees.
    pub swipe_lean: f32,
    pub scroll_speed: f32,
    /// Screen points the cursor moves per palm length.
    pub cursor_speed: f32,
    /// Screen points the cursor moves when you turn your hand as far as is comfortable.
    pub turn_distance: f32,
}
impl Motion {
    /// Where the swipe distance slider is, compared with where it starts out. Fitted distances follow it.
    pub fn distance_scale(&self) -> f32 { self.swipe_distance / Motion::default().swipe_distance }
    /// Palm lengths a swipe must travel. Up and down are shorter: a level hand is already
    /// unmistakable, and your hand often starts low in the picture.
    pub fn swipe_need(&self, g: Gesture) -> f32 {
        if matches!(g, Gesture::SwipeUp | Gesture::SwipeDown) { 0.7 * self.swipe_distance } else { self.swipe_distance }
    }
}
impl Default for Motion {
    fn default() -> Self {
        Motion { swipe_distance: 1.1, swipe_window: 0.4, swipe_cooldown: 1.0, swipe_speed: 5.5, swipe_quick: 10.0, swipe_in_front: 0.6, swipe_lean: 30.0, scroll_speed: 1400.0, cursor_speed: 420.0, turn_distance: 1600.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Goes up when new gestures get a built-in action, so an older file gains them once.
    #[serde(default = "no_version")]
    pub version: u32,
    /// Camera name, or empty for the Mac's default.
    pub camera: String,
    pub dictation: Dictation,
    /// The offer to set up dictation was turned down.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skip_dictation_setup: bool,
    /// Used to move the cursor by turning the head, and hasn't been told yet what replaced that.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub head_cursor_gone: bool,
    /// Ignore gestures while your head is turned away.
    pub pause_when_away: bool,
    /// The floating panel in the corner of the screen. Hidden, it still shows every gesture when asked.
    pub show_panel: bool,
    /// Tips in the panel when a gesture nearly works.
    pub coach: bool,
    /// Draw the lines of your face along with your hands. Face gestures still work when it's off.
    pub show_face: bool,
    /// Agents such as Claude can change settings and record gestures through the MCP server.
    pub agents: bool,
    /// Ask GitHub about once a day whether there's a newer version. Installing it always takes a click.
    pub check_updates: bool,
    pub click_finger: ClickFinger,
    pub controls: Controls,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tweaks: BTreeMap<Gesture, Tweak>,
    pub timing: Timing,
    pub motion: Motion,
    /// Limits fitted to you by the guided recording. Only these numbers are kept, never the recordings.
    #[serde(skip_serializing_if = "Fit::is_empty")]
    pub fit: Fit,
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

const VERSION: u32 = 4;
fn no_version() -> u32 { 0 }
/// Swipes move between desktops and show the windows, with the system's own shortcuts.
fn mac_moves() -> Gestures {
    let [left, right, up, down] = keys::desktop_moves(keys::OS);
    [(Gesture::SwipeLeft, left), (Gesture::SwipeRight, right), (Gesture::SwipeUp, up), (Gesture::SwipeDown, down)]
        .into_iter().map(|(g, k)| (g, Action::Keys(k.into()))).collect()
}
fn system_key(name: &str) -> Action { Action::Keys(keys::named(name).expect("built-in shortcut").into()) }
fn newer_gestures() -> Gestures {
    let mut g = gestures(&[(Gesture::Chin, "record"), (Gesture::BothPalms, "show gestures")]);
    g.insert(Gesture::ThumbsDown, system_key("Undo"));
    g
}
/// Editing text: the thumb points the way the delete key's arrow does.
fn editing_gestures() -> Gestures {
    let mut g = gestures(&[(Gesture::ThumbLeft, "keys backspace")]);
    g.insert(Gesture::RockOn, system_key("Select all"));
    g
}
#[derive(Default, Serialize, Deserialize)]
struct CustomFile { #[serde(default)] gesture: Vec<Custom> }

fn gestures(list: &[(Gesture, &str)]) -> Gestures {
    list.iter().map(|(g, a)| (*g, a.parse().expect("built-in action"))).collect()
}

/// Apps' names by bundle id, as the platform finds them, so actions read "open Safari".
static APP_NAMES: std::sync::RwLock<BTreeMap<String, String>> = std::sync::RwLock::new(BTreeMap::new());
pub fn remember_app_names(names: impl IntoIterator<Item = (String, String)>) {
    if let Ok(mut m) = APP_NAMES.write() { m.extend(names.into_iter().map(|(b, n)| (b.to_lowercase(), n))) }
}
/// An app's name, or the last part of its bundle id if it isn't known.
pub fn app_name(bundle_id: &str) -> String {
    APP_NAMES.read().ok().and_then(|m| m.get(&bundle_id.to_lowercase()).cloned())
        .unwrap_or_else(|| crate::controller::capital(bundle_id.rsplit('.').next().unwrap_or(bundle_id)))
}

/// A ready-made set of gestures for a kind of app, to put on any app and then change as you like.
pub struct Starter { pub id: &'static str, pub name: &'static str, pub about: &'static str, list: &'static [(Gesture, &'static str)] }
impl Starter {
    pub fn gestures(&self) -> Gestures { gestures(self.list) }
}
pub const STARTERS: &[Starter] = {
    use Gesture::*;
    &[
        Starter { id: "browser", name: "Web browser", about: "Swipe between tabs, back and forward, the address bar and new tabs.",
                  list: &[(SwipeLeft, "keys ctrl+shift+tab"), (SwipeRight, "keys ctrl+tab"), (One, "keys cmd+l"), (Two, "keys cmd+t")] },
        Starter { id: "slides", name: "Slides", about: "Swipe to the next or previous slide, as with a clicker.",
                  list: &[(SwipeLeft, "keys right"), (SwipeRight, "keys left")] },
        Starter { id: "documents", name: "Documents", about: "Find, save, and back or forward.",
                  list: if cfg!(target_os = "macos") { &[(SwipeLeft, "keys cmd+["), (SwipeRight, "keys cmd+]"), (One, "keys cmd+f"), (Two, "keys cmd+s")] }
                        else { &[(SwipeLeft, "keys alt+left"), (SwipeRight, "keys alt+right"), (One, "keys ctrl+f"), (Two, "keys ctrl+s")] } },
        Starter { id: "chat", name: "Chat", about: "Jump to a conversation, and move up or down the list.",
                  list: &[(SwipeLeft, "keys alt+up"), (SwipeRight, "keys alt+down"), (One, "keys cmd+k")] },
    ]
};
pub fn starter(id: &str) -> Option<&'static Starter> { STARTERS.iter().find(|s| s.id == id || s.name.eq_ignore_ascii_case(id)) }

/// A new app's setup: its name, and a starter's gestures if one was picked.
pub fn new_app(bundle_id: &str, name: &str, starter: Option<&Starter>) -> AppProfile {
    AppProfile { name: name.into(), bundle_id: bundle_id.into(), gestures: starter.map(|s| s.gestures()).unwrap_or_default(),
                 modified: Gestures::new(), combos: vec![] }
}

impl Default for Config {
    fn default() -> Self {
        let mut everywhere = gestures(&[(Gesture::ThumbsUp, "send")]);
        everywhere.extend(mac_moves());
        everywhere.extend(newer_gestures());
        everywhere.extend(editing_gestures());
        Config {
            version: VERSION,
            camera: String::new(),
            dictation: Dictation::default(),
            skip_dictation_setup: false, head_cursor_gone: false,
            timing: Timing::default(),
            motion: Motion::default(),
            fit: Fit::default(),
            pause_when_away: true,
            show_panel: true,
            coach: false,
            show_face: false,
            agents: true,
            check_updates: true,
            click_finger: ClickFinger::Touch,
            controls: Controls::default(),
            tweaks: BTreeMap::new(),
            everywhere_modified: mac_moves(),
            combos: vec![],
            everywhere,
            custom: vec![],
            apps: vec![],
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
        let mut c: Config = read_retiring(&built_ins_retired(text)?)?;
        c.head_cursor_gone |= followed_head(text);
        if c.version < 1 { for (g, a) in newer_gestures() { c.everywhere.entry(g).or_insert(a); } }
        // Flicking the ring finger was the default but hardly ever caught; touching the pinky is.
        if c.version < 2 && c.click_finger == ClickFinger::Ring { c.click_finger = ClickFinger::Touch }
        if c.version < 2 { for (g, a) in mac_moves() { c.everywhere_modified.entry(g).or_insert(a); } }
        // Half a second turned on for hands that were only passing.
        if c.version < 3 { c.timing.wake_hold = c.timing.wake_hold.max(1.0) }
        if c.version < 3 { for (g, a) in editing_gestures() { c.everywhere.entry(g).or_insert(a); } }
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
/// failing to load. Scrolling is now fingertips together, everywhere. Ghostex sessions were built in once.
const RETIRED: [&str; 5] = ["three fingers", "four fingers", "scroll", "next session", "previous session"];
fn retired(s: &str) -> bool { RETIRED.contains(&s) || s.strip_prefix("session ").is_some_and(|n| n.trim().parse::<u32>().is_ok()) }

/// Hex used to be built in. An older file that dictated with it runs Hex's command line instead, which
/// is the same thing as ordinary settings.
fn built_ins_retired(text: &str) -> Result<String, String> {
    let mut v: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
    let Some(t) = v.as_table_mut() else { return Ok(text.into()) };
    let hex_path = t.remove("hex_path").and_then(|h| h.as_str().map(String::from));
    t.remove("pinned_sessions");
    let old = t.get("version").and_then(|v| v.as_integer()).unwrap_or(0) < 4;
    let with = t.get("dictation").and_then(|d| d.get("with")).and_then(|w| w.as_str()).map(String::from);
    // Hex was the default, so a file that names Hex's location but no way of dictating used it.
    let used_hex = old && (with.as_deref() == Some("hex") || with.is_none() && hex_path.is_some());
    let hex = hex_path.unwrap_or_else(|| "/Applications/Hex.app/Contents/MacOS/hex".into());
    let dictation = t.entry("dictation").or_insert_with(|| toml::Value::Table(Default::default()));
    if let Some(d) = dictation.as_table_mut() && used_hex {
        let q = if hex.contains(' ') { format!("'{hex}'") } else { hex.clone() };
        for (k, word) in [("start", "start"), ("stop", "stop"), ("cancel", "cancel")] { d.insert(k.into(), toml::Value::String(format!("{q} dictation {word}"))); }
        d.insert("with".into(), "commands".into());
        d.insert("name".into(), "Hex".into());
    }
    toml::to_string(&v).map_err(|e| e.to_string())
}
/// The cursor followed the head once, if asked to.
fn followed_head(text: &str) -> bool {
    let v: Option<toml::Value> = toml::from_str(text).ok();
    v.as_ref().and_then(|v| v.get("controls")?.get("head_cursor")?.as_bool()) == Some(true)
}
fn read_retiring<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    fn mentions(v: &toml::Value) -> bool {
        // Only what the entry itself says, so an app's whole setup isn't lost over one retired gesture.
        match v { toml::Value::Table(t) => t.values().any(|v| matches!(v, toml::Value::String(s) if retired(s))), _ => false }
    }
    fn retire(v: &mut toml::Value) {
        match v {
            toml::Value::Table(t) => {
                t.retain(|k, v| !RETIRED.iter().any(|r| *r == k) && !matches!(v, toml::Value::String(s) if retired(s)));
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
