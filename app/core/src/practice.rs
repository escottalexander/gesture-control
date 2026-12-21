//! The tutorial's practice area: a pretend screen that only gestures can move.
//! The controller decides what to do as usual, and its effects land here instead of on the Mac,
//! so the mouse and trackpad can't touch any of it.
use crate::config::{Action, Config, Gesture};
use crate::controller::{capital, describe, Effect, Reply};
use crate::keys;

/// The practice area's size, in points.
pub const W: f32 = 440.0;
pub const H: f32 = 230.0;
/// How tall the page to scroll is.
pub const PAGE: f32 = 1500.0;
/// Where the targets and buttons go, one after another.
pub const SPOTS: [(f32, f32); 3] = [(90.0, 65.0), (350.0, 170.0), (360.0, 60.0)];
pub const TARGET_R: f32 = 30.0;
pub const BUTTON: (f32, f32) = (120.0, 44.0);
/// The file to right click: its middle, and its size.
pub const FILE: (f32, f32) = (110.0, 115.0);
pub const FILE_SIZE: (f32, f32) = (96.0, 96.0);
/// Targets to reach, and buttons to click.
pub const ROUNDS: usize = 3;
/// How long the cursor rests on a target before it counts.
const DWELL: f64 = 0.3;
/// If the pinch never lets go (it may have already), reaching ends anyway after this long.
const LET_GO_WAIT: f64 = 5.0;
const START_TEXT: &str = "Walking and talking to my computer";
/// What pretend dictation types.
const DICTATED: &str = " sounds good, see you at noon";

/// Desktops to move between, and browser tabs.
pub const DESKTOPS: usize = 3;
pub const TABS: [&str; 4] = ["News", "Mail", "Docs", "Music"];
/// How long sliding to another desktop takes.
pub const SLIDE: f64 = 0.45;

/// What a gesture step shows, going by what the gesture does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scene { Text, Desktops, Tabs, Other }

fn is(k: &str, combo: &str) -> bool { keys::same(k, combo) }
fn any(k: &str, combos: &[&str]) -> bool { combos.iter().any(|c| is(k, c)) }
/// Whether a shortcut is one of the system's editing actions, by name.
fn named(k: &str, name: &str) -> bool { keys::named(name).is_some_and(|c| is(k, c)) }
const NEXT_TAB: &[&str] = &["ctrl+tab", "cmd+shift+]", "cmd+alt+right", "ctrl+pagedown"];
const PREVIOUS_TAB: &[&str] = &["ctrl+shift+tab", "cmd+shift+[", "cmd+alt+left", "ctrl+pageup"];
fn previous_desktop(k: &str) -> bool { is(k, keys::desktop_moves(keys::OS)[0]) }
fn next_desktop(k: &str) -> bool { is(k, keys::desktop_moves(keys::OS)[1]) }
fn edits(k: &str) -> bool {
    any(k, &["backspace", "delete", "return"]) || ["Delete word", "Delete line", "Select all", "Undo"].iter().any(|n| named(k, n))
}

pub fn scene_for(action: Option<&Action>) -> Scene {
    match action {
        Some(Action::Keys(k)) if previous_desktop(k) || next_desktop(k) => Scene::Desktops,
        Some(Action::Keys(k)) if any(k, NEXT_TAB) || any(k, PREVIOUS_TAB) => Scene::Tabs,
        Some(Action::Keys(k)) if edits(k) => Scene::Text,
        Some(Action::Type(_) | Action::Record | Action::ToggleRecord | Action::Confirm) => Scene::Text,
        Some(Action::Steps(s)) => scene_for(s.first()),
        _ => Scene::Other,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Task {
    /// A lamp showing whether gestures are on.
    Light,
    /// Move the cursor onto targets.
    Reach,
    /// Click buttons.
    Press,
    /// Right click a file.
    Menu,
    /// Scroll to the bottom of a page.
    Scroll,
    /// A text box and a list of what was done, for any other gesture.
    Act,
}

/// Where a click landed, when, and whether it hit something.
#[derive(Clone, Copy, Debug)]
pub struct Ripple { pub x: f32, pub y: f32, pub at: f64, pub hit: bool, pub right: bool }

pub struct Practice {
    pub task: Task,
    pub cursor: (f32, f32),
    /// How far down the page, in points.
    pub scroll: f32,
    /// Has been to the bottom of the page, so now goes back up.
    pub at_bottom: bool,
    /// Targets reached or buttons clicked so far.
    pub rounds: usize,
    pub over_since: Option<f64>,
    reached_at: f64,
    /// Where the context menu opened.
    pub menu: Option<(f32, f32)>,
    pub ripples: Vec<Ripple>,
    pub text: String,
    pub selected: bool,
    pub sent: Vec<String>,
    /// The text before the last change, for undo.
    undo: Option<(String, bool)>,
    pub listening: bool,
    paste_at: Option<f64>,
    /// Dictation is set up, so practice uses it for real: what you say lands in the text box.
    pub real_dictation: bool,
    /// What was done, newest last, with when.
    pub did: Vec<(String, f64)>,
    /// The gesture being practised, for gesture steps.
    pub gesture: Option<Gesture>,
    /// Which desktop is showing (from 0), and the slide to it: where from, and when. A bump is trying to go past the end.
    pub desktop: usize,
    slide_from: f32,
    slide_at: f64,
    bump: f32,
    pub tab: usize,
    pub finished: bool,
    /// Set once the step is done: what just happened, in a sentence.
    pub complete: Option<String>,
    pub now: f64,
}

impl Practice {
    pub fn new(task: Task) -> Self {
        Practice {
            task, cursor: (W / 2.0, H / 2.0), scroll: 0.0, at_bottom: false, rounds: 0, over_since: None, reached_at: 0.0, menu: None, ripples: vec![],
            text: START_TEXT.into(), selected: false, sent: vec![], undo: None, listening: false, paste_at: None, real_dictation: false, did: vec![],
            gesture: None, desktop: 0, slide_from: 0.0, slide_at: -10.0, bump: 0.0, tab: 0,
            finished: false, complete: None, now: 0.0,
        }
    }

    /// For practising a gesture: starts where its action has somewhere to go.
    pub fn for_gesture(mut self, g: Option<Gesture>, config: &Config) -> Self {
        self.gesture = g;
        self.real_dictation = config.dictation.is_set_up();
        if let Some(Action::Keys(k)) = g.and_then(|g| config.action("", g)) && previous_desktop(k) {
            self.desktop = 1;
            self.slide_from = 1.0;
        }
        self
    }
    /// What this step shows, by what the gesture does now (it can be changed during the step).
    pub fn scene(&self, config: &Config) -> Scene { scene_for(self.gesture.and_then(|g| config.action("", g))) }
    /// Where the desktops have slid to: 1.0 is the second desktop.
    pub fn desktop_at(&self) -> f32 {
        let t = ((self.now - self.slide_at) / SLIDE).clamp(0.0, 1.0) as f32;
        let ease = 1.0 - (1.0 - t).powi(3);
        self.slide_from + (self.desktop as f32 - self.slide_from) * ease + self.bump * 0.08 * (std::f32::consts::PI * t).sin()
    }

    fn go_desktop(&mut self, by: i32) {
        let to = self.desktop as i32 + by;
        self.slide_from = self.desktop_at();
        self.slide_at = self.now;
        if to < 0 || to >= DESKTOPS as i32 { self.bump = by as f32; return }
        (self.desktop, self.bump) = (to as usize, 0.0);
    }

    /// The target or button to go for now.
    pub fn spot(&self) -> (f32, f32) { SPOTS[self.rounds.min(ROUNDS - 1)] }
    pub fn on_target(&self) -> bool {
        let ((x, y), (tx, ty)) = (self.cursor, self.spot());
        (x - tx).hypot(y - ty) <= TARGET_R
    }
    pub fn on_button(&self) -> bool { inside(self.cursor, self.spot(), BUTTON) }
    pub fn on_file(&self) -> bool { inside(self.cursor, FILE, FILE_SIZE) }
    pub fn bottom(&self) -> f32 { PAGE - H }

    /// What to do, in a few words.
    pub fn instruction(&self) -> String {
        let round = (self.rounds + 1).min(ROUNDS);
        match self.task {
            Task::Light => String::new(),
            Task::Reach => format!("Pinch and move the cursor onto each glowing circle ({round} of {ROUNDS})."),
            Task::Press => format!("Move onto the button and click it ({round} of {ROUNDS})."),
            Task::Menu => "Move onto the file and right click it.".into(),
            Task::Scroll if self.at_bottom => "Now scroll back up to the top.".into(),
            Task::Scroll => "Scroll down to the bottom of the page.".into(),
            Task::Act => "Do the gesture and watch what it does here.".into(),
        }
    }

    /// Dictation, when it's set up, really runs: the Mac starts and stops it, and what it pastes
    /// lands in the practice text box. Practice still keeps track of whether it's listening.
    pub fn real(&self, effect: &Effect) -> bool {
        self.real_dictation && matches!(effect, Effect::DictateStart | Effect::DictateStop | Effect::DictateCancel)
    }
    /// Text typed or pasted into the practice text box, by real dictation.
    pub fn typed(&mut self, text: String, now: f64) {
        if text == self.text { return }
        self.undo = Some((std::mem::replace(&mut self.text, text), self.selected));
        self.selected = false;
        self.did("Pasted what you said".into(), now);
    }

    /// Carries out an effect here instead of on the Mac, giving the reply the Mac would have.
    pub fn apply(&mut self, effect: Effect, now: f64) -> Option<Reply> {
        self.now = now;
        match effect {
            Effect::MoveCursor { x, y, .. } => {
                self.cursor = ((self.cursor.0 + x).clamp(0.0, W), (self.cursor.1 + y).clamp(0.0, H));
                self.rest(now);
            }
            Effect::Click(n) => {
                let hit = self.task == Task::Press && self.on_button();
                self.ripple(hit, false, now);
                if hit { self.next_round() }
                if self.task == Task::Act { self.did(if n > 1 { "Double click" } else { "Click" }.into(), now) }
            }
            Effect::RightClick => {
                let hit = self.task == Task::Menu && self.on_file();
                self.ripple(hit, true, now);
                if hit { (self.menu, self.finished) = (Some(self.cursor), true) }
                if self.task == Task::Act { self.did("Right click".into(), now) }
            }
            Effect::Scroll(v) => {
                // Positive scrolls up, back toward the top.
                self.scroll = (self.scroll - v).clamp(0.0, self.bottom());
                // Down to the bottom, then back up to the top.
                if self.task == Task::Scroll {
                    if self.scroll >= self.bottom() - 2.0 { self.at_bottom = true }
                    if self.at_bottom && self.scroll <= 2.0 { self.finished = true }
                }
            }
            Effect::Keys(k) => self.keys(&k, now),
            Effect::Type(t) => {
                self.undo = Some((self.text.clone(), self.selected));
                if std::mem::take(&mut self.selected) { self.text.clear() }
                self.text.push_str(&t);
                self.did(format!("Type \"{t}\""), now);
            }
            Effect::DictateStart => {
                self.listening = true;
                self.did("Dictating".into(), now);
                // Real dictation answers for itself once it has started.
                if !self.real_dictation { return Some(Reply::DictateStarted(Ok(()))) }
            }
            Effect::DictateStop => { self.listening = false; if !self.real_dictation { self.paste_at = Some(now + 0.6) } }
            Effect::DictateCancel => if std::mem::take(&mut self.listening) { self.did("Dictation cancelled".into(), now) },
            // These would take you out of the tutorial, so they're only named.
            Effect::OpenApp(b) => self.did(skipped(&Action::OpenApp(b)), now),
            Effect::OpenUrl(u) => self.did(skipped(&Action::OpenUrl(u)), now),
            Effect::Run(c) => self.did(skipped(&Action::Run(c)), now),
            Effect::Sound(_) | Effect::PointAtFrontWindow | Effect::MouseDown | Effect::MouseUp => {}
        }
        None
    }

    /// Things that take a while: resting on a target, and pretend dictation being pasted.
    pub fn tick(&mut self, now: f64) -> Option<Reply> {
        self.now = now;
        self.rest(now);
        self.ripples.retain(|r| now - r.at < 0.8);
        if self.paste_at.is_some_and(|t| now >= t) {
            self.paste_at = None;
            self.undo = Some((self.text.clone(), self.selected));
            if std::mem::take(&mut self.selected) { self.text.clear() }
            self.text.push_str(DICTATED);
            self.did("Pasted what you said".into(), now);
            return Some(Reply::Pasted(Ok(())));
        }
        None
    }

    /// All the targets reached, waiting for the pinch to let go of the cursor.
    pub fn letting_go(&self) -> bool { self.task == Task::Reach && self.rounds >= ROUNDS && !self.finished }
    /// The pinch let go of the cursor, which ends the reaching once every target is reached.
    pub fn let_go(&mut self) { if self.letting_go() { self.finished = true } }

    fn rest(&mut self, now: f64) {
        if self.letting_go() && now - self.reached_at > LET_GO_WAIT { self.finished = true }
        if self.task != Task::Reach || self.rounds >= ROUNDS { return }
        if !self.on_target() { self.over_since = None; return }
        let since = *self.over_since.get_or_insert(now);
        if now - since >= DWELL { self.next_round() }
    }

    fn next_round(&mut self) {
        self.rounds += 1;
        self.over_since = None;
        // Reaching ends when the pinch lets go; clicking ends with the last click.
        if self.rounds >= ROUNDS { if self.task == Task::Reach { self.reached_at = self.now } else { self.finished = true } }
    }

    fn ripple(&mut self, hit: bool, right: bool, now: f64) {
        self.ripples.push(Ripple { x: self.cursor.0, y: self.cursor.1, at: now, hit, right });
    }

    fn did(&mut self, what: String, now: f64) {
        self.did.push((what, now));
        if self.did.len() > 4 { self.did.remove(0); }
    }

    fn keys(&mut self, k: &str, now: f64) {
        let before = (self.text.clone(), self.selected);
        let name = keys::system_name(k).map(String::from).unwrap_or_else(|| capital(&describe(&Action::Keys(k.into()))));
        let combo = keys::parse(k).ok();
        let plain = |key: &str| combo.as_ref().is_some_and(|c| c.key == key && !c.cmd && !c.ctrl && !c.alt && !c.sup);
        if next_desktop(k) { self.go_desktop(1) }
        else if previous_desktop(k) { self.go_desktop(-1) }
        else if any(k, NEXT_TAB) { self.tab = (self.tab + 1) % TABS.len() }
        else if any(k, PREVIOUS_TAB) { self.tab = (self.tab + TABS.len() - 1) % TABS.len() }
        else if plain("backspace") || plain("delete") {
            if std::mem::take(&mut self.selected) { self.text.clear() } else { self.text.pop(); }
        } else if named(k, "Delete word") {
            if std::mem::take(&mut self.selected) { self.text.clear() }
            let kept = self.text.trim_end().rfind(' ').map_or(0, |i| i + 1);
            self.text.truncate(kept);
        } else if named(k, "Delete line") {
            (self.text, self.selected) = (String::new(), false);
        } else if named(k, "Select all") {
            self.selected = !self.text.is_empty();
        } else if named(k, "Undo") {
            if let Some((text, selected)) = self.undo.take() { (self.text, self.selected) = (text, selected) }
            self.did(name, now);
            return;
        } else if plain("return") {
            if !self.text.trim().is_empty() {
                self.sent.push(std::mem::take(&mut self.text));
                if self.sent.len() > 2 { self.sent.remove(0); }
            }
            self.selected = false;
        }
        if self.text != before.0 { self.undo = Some(before) }
        self.did(name, now);
    }
}

fn skipped(a: &Action) -> String { format!("Would {}", describe(a)) }

/// Actions that would take you out of the tutorial, so practice names them instead of doing them.
pub fn leaves(a: &Action) -> bool {
    match a {
        Action::OpenApp(_) | Action::OpenUrl(_) | Action::Run(_) => true,
        Action::Steps(s) => s.iter().any(leaves),
        _ => false,
    }
}

fn inside((x, y): (f32, f32), (cx, cy): (f32, f32), (w, h): (f32, f32)) -> bool {
    (x - cx).abs() <= w / 2.0 && (y - cy).abs() <= h / 2.0
}
