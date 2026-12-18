//! Decides what each gesture does. Returns effects for the app to carry out, and is told the
//! outcome through `on_reply`, so it never touches the Mac itself.
use crate::config::{Action, COMBO_WITHIN, Config, GHOSTEX, Gesture, ScrollWith};
use crate::custom::Custom;
use crate::keys;
use crate::recognizer::{Event, Miss, Recognizer};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound { Wake, Select, Ready, Sent, Cancel, Error }

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Sound(Sound),
    DictateStart,
    DictateStop,
    DictateCancel,
    ListSessions,
    FocusSession(String),
    Keys(String),
    Type(String),
    /// Scroll events go to whatever is under the pointer, so make sure that's the front window.
    PointAtFrontWindow,
    Scroll(f32),
    OpenApp(String),
    OpenUrl(String),
    Run(String),
    /// Move the cursor this many points, dragging if the button is down.
    MoveCursor { x: f32, y: f32, dragging: bool },
    Click(u8),
    RightClick,
    MouseDown,
    MouseUp,
}

#[derive(Clone, Debug)]
pub enum Reply {
    DictateStarted(Result<(), String>),
    Pasted(Result<(), String>),
    Sessions(Result<Vec<Session>, String>),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session { pub id: String, pub title: String }

#[derive(Clone, Debug, PartialEq)]
enum Pending {
    /// Pasted into this app; confirming presses Return there and nowhere else.
    Pasted(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State { Asleep, Awake, Recording, Busy }

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub state: State,
    pub title: String,
    /// (text, highlighted)
    pub lines: Vec<(String, bool)>,
    pub message: String,
}

const ASLEEP: &str = "Hold up an open palm to start";
/// Pixels per palm length when dragging to scroll, as a share of the scroll speed.
const DRAG_SCROLL: f32 = 0.45;
struct Holding { gesture: Gesture, action: Action }

/// The first gesture of a combo, waiting to see whether the second follows.
struct Waiting { first: Gesture, action: Option<Action>, until: f64 }

pub struct Controller {
    pub config: Config,
    pub rec: Recognizer,
    front: String,
    front_name: String,
    sessions: Vec<Session>,
    selected: Option<usize>,
    recording: bool,
    transcribing: bool,
    recording_in: String,
    pending: Option<Pending>,
    message: String,
    last_scroll: Option<f64>,
    holding: Vec<Holding>,
    waiting: Option<Waiting>,
    dragging: bool,
    recording_since: f64,
    /// Show every gesture until then.
    help_until: Option<f64>,
    last_hint: f64,
    out: Vec<Effect>,
}

impl Controller {
    pub fn new(config: Config) -> Self {
        let rec = Recognizer::new(config.timing.clone(), config.motion.clone());
        let mut me = Controller { config, rec, front: String::new(), front_name: String::new(), sessions: vec![], selected: None,
                     recording: false, transcribing: false, recording_in: String::new(), pending: None,
                     message: ASLEEP.into(), last_scroll: None,
                     holding: vec![], waiting: None, dragging: false, recording_since: 0.0, help_until: None, last_hint: f64::MIN, out: vec![] };
        me.update_gestures();
        me
    }

    pub fn set_config(&mut self, config: Config) {
        self.rec.timing = config.timing.clone();
        self.rec.motion = config.motion.clone();
        self.config = config;
        self.update_gestures();
    }

    /// Call whenever a different app comes to the front.
    pub fn set_front_app(&mut self, bundle_id: &str, name: &str) {
        (self.front, self.front_name) = (bundle_id.into(), name.into());
        self.update_gestures();
    }

    /// Tells the recognizer which gestures matter in the app in front.
    fn update_gestures(&mut self) { let front = self.front.clone(); self.watch_for(&front, false) }
    pub fn watch_for(&mut self, bundle_id: &str, every_custom: bool) {
        let c = &self.config;
        let with = |want: Action| c.all_gestures().into_iter().filter(|g| c.action(bundle_id, *g) == Some(&want)).collect();
        self.rec.toggles = with(Action::ToggleRecord);
        let combos = c.combos(bundle_id);
        let wanted = |g: Gesture| every_custom || c.is_control(g) || c.action(bundle_id, g).is_some()
            || c.modified_action(bundle_id, g).is_some() || combos.iter().any(|x| x.first == g || x.then == g);
        self.rec.customs = c.custom.iter().filter(|x: &&Custom| wanted(x.replaces.unwrap_or(Gesture::Custom(x.id)))).cloned().collect();
        self.rec.pause_when_away = c.pause_when_away;
        (self.rec.controls, self.rec.tweaks) = (c.controls.clone(), c.tweaks.clone());
        self.rec.click_finger = c.click_finger;
    }

    /// Let go of everything: the mouse button, held keys and any recording.
    pub fn release_all(&mut self) -> Vec<Effect> {
        self.holding.clear();
        if std::mem::take(&mut self.dragging) { self.out.push(Effect::MouseUp) }
        self.waiting = None;
        if self.recording { self.discard() }
        self.help_until = None;
        self.rec.reset();
        std::mem::take(&mut self.out)
    }

    /// Call with every frame.
    pub fn tick(&mut self, now: f64) -> Vec<Effect> {
        if self.help_until.is_some_and(|t| now > t) { self.help_until = None }
        if let Some(w) = self.waiting.take_if(|w| now > w.until) {
            match w.action { Some(a) => self.run(w.first, a, now), None => self.message = "No combo".into() }
        }
        self.rec.can_discard = self.pending.is_some();
        std::mem::take(&mut self.out)
    }

    pub fn is_recording(&self) -> bool { self.recording }

    pub fn on_event(&mut self, event: Event, now: f64) -> Vec<Effect> {
        if !matches!(event, Event::Scroll(_) | Event::ScrollBy(_)) { self.last_scroll = None }
        match event {
            Event::Wake => {
                self.say("Ready", Sound::Wake);
                self.out.push(Effect::ListSessions);
            }
            Event::Sleep => {
                self.pending = None;
                self.say(ASLEEP, Sound::Cancel);
            }
            Event::Fist => self.cancel(),
            Event::Scroll(v) => self.scroll(v, now),
            Event::ScrollBy(by) => self.scroll_by(by, now),
            Event::Do(g) if self.rec.modified => match self.config.modified_action(&self.front, g).cloned() {
                Some(a) => self.run(g, a, now),
                None => self.message = format!("{} with the modifier does nothing here", capital(&self.config.gesture_name(g))),
            },
            Event::Do(g) => {
                // The second half of a combo?
                if let Some(w) = self.waiting.take() {
                    let combo = self.config.combos(&self.front).into_iter().find(|c| c.first == w.first && c.then == g).map(|c| c.action.clone());
                    if let Some(a) = combo { self.run(g, a, now); return std::mem::take(&mut self.out) }
                    if let Some(a) = w.action { self.run(w.first, a, now) }
                }
                let action = self.config.action(&self.front, g).cloned();
                let starts = self.config.combos(&self.front).iter().any(|c| c.first == g);
                if starts && !action.as_ref().is_some_and(|a| a.needs_holding() || *a == Action::ToggleRecord) {
                    self.waiting = Some(Waiting { first: g, action, until: now + COMBO_WITHIN });
                    self.message = format!("{}, then...", capital(&self.config.gesture_name(g)));
                } else {
                    match action {
                        Some(a) => self.run(g, a, now),
                        None => self.message = format!("{} does nothing in {}", capital(&self.config.gesture_name(g)), self.front_name),
                    }
                }
            }
            Event::End(g) => self.end(g, now),
            Event::Grab => self.message = "Moving the cursor".into(),
            Event::Move(x, y) => {
                // Faster hands go further, so small movements can be precise.
                let boost = (x.hypot(y) / 0.06).clamp(0.5, 2.5);
                let speed = self.config.motion.cursor_speed * boost;
                self.out.push(Effect::MoveCursor { x: x * speed, y: y * speed, dragging: self.dragging });
            }
            Event::Look(share) => self.out.push(Effect::MoveCursor { x: share * self.config.motion.head_speed, y: 0.0, dragging: self.dragging }),
            Event::Release => self.message = "Touch your pinky to the pinch to click".into(),
            Event::Click(n) => {
                self.message = if n > 1 { "Double click" } else { "Click" }.into();
                self.out.push(Effect::Click(n));
            }
            Event::NearMiss(g, miss) => {
                // Only a word in the panel, only if asked for, and not too often.
                if self.config.coach && now - self.last_hint > 2.5 {
                    self.last_hint = now;
                    let name = capital(&self.config.gesture_name(g));
                    self.message = match miss {
                        Miss::Short => format!("Almost {name}: sweep a little farther"),
                        Miss::Tilted => format!("{name}: hold your hand upright and flat to the camera"),
                        Miss::Close => format!("Almost \"{name}\""),
                    };
                }
            }
            Event::RightClick => {
                self.message = "Right click".into();
                self.out.push(Effect::RightClick);
            }
            Event::DragStart => { self.dragging = true; self.message = "Dragging".into(); self.out.push(Effect::MouseDown) }
            Event::DragEnd => if std::mem::take(&mut self.dragging) { self.message = "Dropped".into(); self.out.push(Effect::MouseUp) },
            Event::Zoom(n) => {
                self.message = if n > 0 { "Zoom in" } else { "Zoom out" }.into();
                for _ in 0..n.unsigned_abs().min(5) { self.out.push(Effect::Keys(if n > 0 { "cmd+=" } else { "cmd+-" }.into())) }
            }
        }
        std::mem::take(&mut self.out)
    }

    /// Carries out what a gesture is set to do.
    fn run(&mut self, g: Gesture, action: Action, now: f64) {
        match action {
            a if a.needs_holding() => self.hold(g, a, now),
            Action::ToggleRecord if self.recording => self.stop_recording(),
            Action::ToggleRecord => { let name = self.config.gesture_name(g); self.start_recording(&format!("{} again to finish", capital(&name)), now) }
            Action::Help => { self.help_until = Some(f64::MAX); self.holding.push(Holding { gesture: g, action: Action::Help }) }
            Action::Click | Action::DoubleClick => {
                let n = if action == Action::Click { 1 } else { 2 };
                self.message = if n > 1 { "Double click" } else { "Click" }.into();
                self.out.push(Effect::Click(n));
            }
            Action::TurnOff => {
                self.rec.awake = self.rec.keep_awake;
                self.pending = None;
                self.say(ASLEEP, Sound::Cancel);
            }
            a => self.perform(a),
        }
    }

    /// Actions that last as long as the gesture does.
    fn hold(&mut self, gesture: Gesture, action: Action, now: f64) {
        match &action {
            Action::Record if self.recording => return,
            Action::Record => {
                let stop = if gesture == Gesture::Chin { "Take your finger away" } else { "Let go" };
                self.start_recording(&format!("{stop} to finish, fist to discard"), now);
                if !self.recording { return }
            }
            _ => return,
        }
        self.holding.push(Holding { gesture, action });
    }

    fn end(&mut self, gesture: Gesture, now: f64) {
        let (ended, rest) = std::mem::take(&mut self.holding).into_iter().partition(|h| h.gesture == gesture);
        self.holding = rest;
        for h in ended as Vec<Holding> {
            match h.action {
                Action::Record if self.recording && now - self.recording_since < self.config.timing.min_recording => {
                    self.discard();
                    self.say("Too short, so nothing was recorded", Sound::Cancel);
                }
                Action::Record if self.recording => self.stop_recording(),
                Action::Help => self.help_until = Some(now + 3.0),
                _ => {}
            }
        }
    }

    fn say(&mut self, text: impl Into<String>, sound: Sound) {
        self.message = text.into();
        self.out.push(Effect::Sound(sound));
    }

    // ---- actions ----
    fn perform(&mut self, action: Action) {
        match action {
            Action::Nothing | Action::ToggleRecord | Action::Help | Action::Record
                | Action::Click | Action::DoubleClick | Action::TurnOff => {}
            Action::Confirm => self.confirm(),
            Action::Session(n) => match n <= self.sessions.len() {
                true => self.select(n - 1),
                false => self.message = format!("There is no session {n}"),
            },
            Action::NextSession => self.step(1),
            Action::PreviousSession => self.step(-1),
            Action::Steps(steps) => steps.into_iter().for_each(|s| self.perform(s)),
            a => {
                self.say(capital(&describe(&a)), Sound::Select);
                self.out.push(match a {
                    Action::Keys(k) => Effect::Keys(k),
                    Action::Type(t) => Effect::Type(t),
                    Action::OpenApp(b) => Effect::OpenApp(b),
                    Action::OpenUrl(u) => Effect::OpenUrl(u),
                    Action::Run(c) => Effect::Run(c),
                    _ => return,
                });
            }
        }
    }

    fn step(&mut self, by: isize) {
        let n = self.sessions.len() as isize;
        if n == 0 { self.message = "No Ghostex sessions found".into(); return }
        let next = match self.selected {
            Some(i) => (i as isize + by).rem_euclid(n),
            None => if by > 0 { 0 } else { n - 1 },
        };
        self.select(next as usize);
    }

    fn select(&mut self, i: usize) {
        self.selected = Some(i);
        self.say("Ready to dictate", Sound::Select);
        self.out.push(Effect::FocusSession(self.sessions[i].id.clone()));
    }

    /// Palm lengths moved, as pixels.
    fn scroll_by(&mut self, by: f32, now: f64) {
        match self.last_scroll.replace(now) {
            None => self.out.push(Effect::PointAtFrontWindow),
            Some(_) => self.out.push(Effect::Scroll(by * self.config.motion.scroll_speed * DRAG_SCROLL)),
        }
        self.message = "Scrolling".into();
    }

    fn scroll(&mut self, value: f32, now: f64) {
        match self.last_scroll.replace(now) {
            None => self.out.push(Effect::PointAtFrontWindow),
            Some(last) => {
                let dt = (now - last).min(0.1) as f32;
                self.out.push(Effect::Scroll(value * self.config.motion.scroll_speed * dt));
            }
        }
        self.message = "Scrolling".into();
    }

    // ---- recording ----
    fn in_ghostex(&self) -> bool { self.front.eq_ignore_ascii_case(GHOSTEX) }

    fn start_recording(&mut self, how_to_stop: &str, now: f64) {
        if self.transcribing { self.message = "Still transcribing the last one".into(); return }
        (self.recording, self.recording_since, self.pending) = (true, now, None);
        self.rec.set_recording(true);
        // The dictation app pastes where you're typing, as it does when you dictate by hand.
        self.message = format!("For the focused text box. {how_to_stop}");
        self.out.push(Effect::DictateStart);
    }

    fn discard(&mut self) {
        self.recording = false;
        self.rec.set_recording(false);
        self.holding.retain(|h| h.action != Action::Record);
        self.out.push(Effect::DictateCancel);
    }

    fn stop_recording(&mut self) {
        (self.recording, self.transcribing) = (false, true);
        self.rec.set_recording(false);
        self.recording_in = self.front.clone();
        self.message = "Transcribing...".into();
        self.out.push(Effect::DictateStop);
    }

    fn cancel(&mut self) {
        if self.recording {
            self.discard();
            self.say("Recording thrown away", Sound::Cancel);
        } else if let Some(p) = self.pending.take() {
            let text = if matches!(p, Pending::Pasted(_)) { "Cancelled; the pasted text stays" } else { "Discarded" };
            self.say(text, Sound::Cancel);
        }
    }

    fn confirm(&mut self) {
        if self.transcribing { self.message = "Still transcribing".into(); return }
        match self.pending.clone() {
            Some(Pending::Pasted(app)) if app != self.front =>
                self.say("A different app is in front, so Return wasn't pressed", Sound::Error),
            _ => {
                self.pending = None;
                self.out.push(Effect::Keys("return".into()));
                self.say("Pressed Return", Sound::Sent);
            }
        }
    }

    // ---- outcomes ----
    pub fn on_reply(&mut self, reply: Reply) -> Vec<Effect> {
        match reply {
            Reply::DictateStarted(Ok(())) => {}
            Reply::DictateStarted(Err(e)) => {
                self.recording = false;
                self.rec.set_recording(false);
                self.say(format!("{} didn't start: {e}", self.config.dictation.app()), Sound::Error);
            }
            Reply::Pasted(result) => {
                self.transcribing = false;
                match result {
                    Err(e) => self.say(format!("{}: {e}", self.config.dictation.app()), Sound::Error),
                    Ok(()) => {
                        self.pending = Some(Pending::Pasted(self.recording_in.clone()));
                        self.message = "Pasting. Thumbs up presses Return".into();
                    }
                }
            }
            Reply::Sessions(Err(e)) => if self.in_ghostex() { self.message = format!("Couldn't list sessions: {e}") },
            Reply::Sessions(Ok(list)) => {
                let current = self.selected.map(|i| self.sessions[i].id.clone());
                let (mut pinned, mut rest) = (vec![], vec![]);
                for s in list { if self.config.pinned_sessions.contains(&s.id) { pinned.push(s) } else { rest.push(s) } }
                pinned.sort_by_key(|s| self.config.pinned_sessions.iter().position(|p| *p == s.id));
                pinned.append(&mut rest);
                self.sessions = pinned;
                self.selected = self.sessions.iter().position(|s| Some(&s.id) == current.as_ref());
            }
            Reply::Failed(e) => self.say(e, Sound::Error),
        }
        std::mem::take(&mut self.out)
    }

    // ---- display ----
    /// Every gesture is on show, as asked for with "show gestures".
    pub fn showing_help(&self) -> bool { self.help_until.is_some() }

    pub fn view(&self) -> View {
        if self.help_until.is_some() { return self.help() }
        if self.rec.paused {
            return View { state: State::Asleep, title: "Paused".into(), lines: vec![], message: "Look at the screen to carry on".into() };
        }
        let state = if self.recording { State::Recording } else if self.transcribing { State::Busy }
                    else if self.rec.awake { State::Awake } else { State::Asleep };
        let title = match state {
            State::Recording => "Recording", State::Busy => "Transcribing", State::Asleep => "Asleep",
            State::Awake if self.front_name.is_empty() => "Awake",
            State::Awake => &self.front_name,
        };
        let mut lines = vec![];
        if self.in_ghostex() && state != State::Asleep {
            let first = self.selected.map_or(0, |i| i.saturating_sub(3));
            for (i, s) in self.sessions.iter().enumerate().skip(first).take(4) {
                lines.push((format!("{}  {}", i + 1, s.title), self.selected == Some(i)));
            }
        }
        View { state, title: title.into(), lines, message: self.message.clone() }
    }
}


impl Controller {
    /// Every gesture and what it does in this app.
    fn help(&self) -> View {
        let c = &self.config;
        let modified = self.rec.modified;
        let mut lines: Vec<(String, bool)> = c.all_gestures().into_iter().filter(|g| !c.is_control(*g)).filter_map(|g| {
            let a = if modified { c.modified_action(&self.front, g) } else { c.action(&self.front, g) }?;
            Some((format!("{}: {}", capital(&c.gesture_name(g)), describe(a)), false))
        }).collect();
        if modified { return View { state: State::Awake, title: "With the modifier".into(), lines, message: String::new() } }
        lines.extend(c.combos(&self.front).into_iter().map(|x| (format!("{}, then {}: {}", capital(&c.gesture_name(x.first)), c.gesture_name(x.then), describe(&x.action)), false)));
        let flick = self.config.click_finger.how().map(str::to_string);
        lines.extend(flick.map(|t| (t, false)));
        if self.config.controls.right_click { lines.push(("Pinching, touch your middle finger to the pinch: right click".into(), false)) }
        if self.config.controls.scroll_with != ScrollWith::Off {
            lines.push((format!("Scroll: {}", self.config.controls.scroll_with.name().to_lowercase()), false))
        }
        lines.extend(["Pinch and move: cursor", "Both hands pinching: drag or zoom", "Open palm, then fist: turn off"]
            .map(|t| (t.to_string(), false)));
        View { state: State::Awake, title: self.front_name.clone(), lines, message: String::new() }
    }
}

/// Plain words for an action, used in the panel and the editor.
pub fn describe(a: &Action) -> String {
    match a {
        Action::Nothing => "nothing".into(),
        Action::Keys(k) => match keys::mac_name(k) {
            Some(name) => name.to_lowercase(),
            None => format!("press {}", keys::parse(k).map_or(k.clone(), |c| c.symbols())),
        },
        Action::Type(t) => format!("type \"{t}\""),
        Action::Record => "dictate while held".into(),
        Action::ToggleRecord => "start or finish dictating".into(),
        Action::Help => "show all gestures".into(),
        Action::Click => "click".into(),
        Action::DoubleClick => "double click".into(),
        Action::TurnOff => "turn gestures off".into(),
        Action::Confirm => "send, or press Return".into(),
        Action::OpenApp(b) => format!("open {}", crate::config::preset(b).map_or(b.clone(), |p| p.name)),
        Action::OpenUrl(u) => format!("open {u}"),
        Action::Run(c) => format!("run {c}"),
        Action::Session(n) => format!("pick session {n}"),
        Action::NextSession => "next session".into(),
        Action::PreviousSession => "previous session".into(),
        Action::Steps(s) => s.iter().map(describe).collect::<Vec<_>>().join(", then "),
    }
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}
