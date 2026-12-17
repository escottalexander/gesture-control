//! Decides what each gesture does. Returns effects for the app to carry out, and is told the
//! outcome through `on_reply`, so it never touches the Mac itself.
use crate::config::{Action, Config, GHOSTEX, Gesture};
use crate::custom::Custom;
use crate::keys;
use crate::recognizer::{Event, Recognizer};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound { Wake, Select, Ready, Sent, Cancel, Error }

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Sound(Sound),
    HexStart,
    HexStopAndPaste,
    HexStopAndReturn,
    HexCancel,
    ListSessions,
    FocusSession(String),
    Send { session: String, text: String },
    Keys(String),
    Type(String),
    /// Scroll events go to whatever is under the pointer, so make sure that's the front window.
    PointAtFrontWindow,
    Scroll(f32),
    OpenApp(String),
    OpenUrl(String),
    Run(String),
    KeysDown(String),
    KeysUp(String),
    /// Move the cursor this many points, dragging if the button is down.
    MoveCursor { x: f32, y: f32, dragging: bool },
    Click(u8),
    MouseDown,
    MouseUp,
    /// Jump to the nearest button or text box.
    Snap,
    /// Get the app in front ready to say where its buttons are.
    PrepareSnap,
}

#[derive(Clone, Debug)]
pub enum Reply {
    HexStarted(Result<(), String>),
    Pasted(Result<(), String>),
    /// Empty text means no speech was heard.
    Transcript(Result<String, String>),
    Sessions(Result<Vec<Session>, String>),
    Sent(Result<(), String>),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session { pub id: String, pub title: String }

#[derive(Clone, Debug, PartialEq)]
enum Pending {
    Transcript { session: Session, text: String },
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
    pub transcript: Option<String>,
    pub message: String,
}

const ASLEEP: &str = "Hold up an open palm to start";
/// Holding a shortcut to repeat it: the wait before it starts, then between presses.
const REPEAT: (f64, f64) = (0.5, 0.12);

struct Holding { gesture: Gesture, action: Action, next: f64 }

pub struct Controller {
    pub config: Config,
    pub rec: Recognizer,
    front: String,
    front_name: String,
    sessions: Vec<Session>,
    selected: Option<usize>,
    recording: bool,
    transcribing: bool,
    target: Option<Session>,
    recording_in: String,
    pending: Option<Pending>,
    sending: Option<Pending>,
    message: String,
    last_scroll: Option<f64>,
    holding: Vec<Holding>,
    dragging: bool,
    /// A drag just ended, so the cursor should stay where it dropped.
    dropped: bool,
    recording_since: f64,
    /// Show every gesture until then.
    help_until: Option<f64>,
    out: Vec<Effect>,
}

impl Controller {
    pub fn new(config: Config) -> Self {
        let rec = Recognizer::new(config.timing.clone(), config.motion.clone());
        let mut me = Controller { config, rec, front: String::new(), front_name: String::new(), sessions: vec![], selected: None,
                     recording: false, transcribing: false, target: None, recording_in: String::new(), pending: None,
                     sending: None, message: ASLEEP.into(), last_scroll: None,
                     holding: vec![], dragging: false, dropped: false, recording_since: 0.0, help_until: None, out: vec![] };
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
        self.rec.scrolling = with(Action::Scroll);
        self.rec.toggles = with(Action::ToggleRecord);
        self.rec.customs = c.custom.iter().filter(|x: &&Custom| every_custom || c.action(bundle_id, Gesture::Custom(x.id)).is_some()).cloned().collect();
        self.rec.pause_when_away = c.pause_when_away;
        self.rec.click_finger = c.click_finger;
    }

    /// Let go of everything: the mouse button, held keys and any recording.
    pub fn release_all(&mut self) -> Vec<Effect> {
        for h in std::mem::take(&mut self.holding) { if let Action::HoldKeys(k) = h.action { self.out.push(Effect::KeysUp(k)) } }
        if std::mem::take(&mut self.dragging) { self.out.push(Effect::MouseUp) }
        if self.recording { self.discard() }
        self.help_until = None;
        self.rec.reset();
        std::mem::take(&mut self.out)
    }

    /// Call with every frame.
    pub fn tick(&mut self, now: f64) -> Vec<Effect> {
        for h in &mut self.holding {
            if let Action::RepeatKeys(k) = &h.action && now >= h.next { h.next = now + REPEAT.1; self.out.push(Effect::Keys(k.clone())) }
        }
        if self.help_until.is_some_and(|t| now > t) { self.help_until = None }
        self.rec.can_discard = self.pending.is_some();
        std::mem::take(&mut self.out)
    }

    pub fn is_recording(&self) -> bool { self.recording }

    pub fn on_event(&mut self, event: Event, now: f64) -> Vec<Effect> {
        if !matches!(event, Event::Scroll(_)) { self.last_scroll = None }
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
            Event::Do(g) => match self.config.action(&self.front, g).cloned() {
                Some(a) if a.needs_holding() => self.hold(g, a, now),
                Some(Action::ToggleRecord) if self.recording => self.stop_recording(),
                Some(Action::ToggleRecord) => { let name = self.config.gesture_name(g); self.start_recording(&format!("{} again to finish", capital(&name)), now) }
                Some(Action::Help) => { self.help_until = Some(f64::MAX); self.holding.push(Holding { gesture: g, action: Action::Help, next: now }) }
                Some(action) => self.perform(action),
                None => self.message = format!("{} does nothing in {}", capital(&self.config.gesture_name(g)), self.front_name),
            },
            Event::End(g) => self.end(g, now),
            Event::Grab => {
                self.message = "Moving the cursor".into();
                if self.config.snap { self.out.push(Effect::PrepareSnap) }
            }
            Event::Move(x, y) => {
                self.dropped = false;
                // Faster hands go further, so small movements can be precise.
                let boost = (x.hypot(y) / 0.06).clamp(0.5, 2.5);
                let speed = self.config.motion.cursor_speed * boost;
                self.out.push(Effect::MoveCursor { x: x * speed, y: y * speed, dragging: self.dragging });
            }
            Event::Release => {
                self.message = "Pinch quickly to click".into();
                if self.config.snap && !std::mem::take(&mut self.dropped) { self.out.push(Effect::Snap) }
            }
            Event::Click(n) => {
                self.message = if n > 1 { "Double click" } else { "Click" }.into();
                self.dropped = true; // you've clicked where you wanted, so don't snap away from it
                self.out.push(Effect::Click(n));
            }
            Event::DragStart => { self.dragging = true; self.message = "Dragging".into(); self.out.push(Effect::MouseDown) }
            Event::DragEnd => if std::mem::take(&mut self.dragging) { self.dropped = true; self.message = "Dropped".into(); self.out.push(Effect::MouseUp) },
            Event::Zoom(n) => {
                self.message = if n > 0 { "Zoom in" } else { "Zoom out" }.into();
                for _ in 0..n.unsigned_abs().min(5) { self.out.push(Effect::Keys(if n > 0 { "cmd+=" } else { "cmd+-" }.into())) }
            }
        }
        std::mem::take(&mut self.out)
    }

    /// Actions that last as long as the gesture does.
    fn hold(&mut self, gesture: Gesture, action: Action, now: f64) {
        if self.config.practice && is_held_back(&action) {
            self.say(format!("Practice mode: would {}", describe(&action)), Sound::Ready);
            return;
        }
        match &action {
            Action::Record if self.recording => return,
            Action::Record => {
                let stop = if gesture == Gesture::Chin { "Take your finger away" } else { "Let go" };
                self.start_recording(&format!("{stop} to finish, fist to discard"), now);
                if !self.recording { return }
            }
            Action::HoldKeys(k) => { self.out.push(Effect::KeysDown(k.clone())); self.message = format!("Holding {}", symbols(k)) }
            Action::RepeatKeys(k) => { self.out.push(Effect::Keys(k.clone())); self.message = format!("Repeating {}", symbols(k)) }
            _ => return,
        }
        self.holding.push(Holding { gesture, action, next: now + REPEAT.0 });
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
                Action::HoldKeys(k) => { self.out.push(Effect::KeysUp(k)); self.message = "Let go".into() }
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
            Action::Nothing | Action::Scroll | Action::ToggleRecord | Action::Help | Action::Record
                | Action::HoldKeys(_) | Action::RepeatKeys(_) => {}
            Action::Confirm => self.confirm(),
            Action::Session(n) => match n <= self.sessions.len() {
                true => self.select(n - 1),
                false => self.message = format!("There is no session {n}"),
            },
            Action::NextSession => self.step(1),
            Action::PreviousSession => self.step(-1),
            Action::Steps(steps) => {
                // Check the whole sequence first, so practice mode never does half of one.
                if self.config.practice && steps.iter().any(is_held_back) {
                    let all = steps.iter().map(describe).collect::<Vec<_>>().join(", then ");
                    self.say(format!("Practice mode: would do {all}"), Sound::Ready);
                } else {
                    steps.into_iter().for_each(|s| self.perform(s));
                }
            }
            a if self.config.practice && is_held_back(&a) =>
                self.say(format!("Practice mode: would do {}", describe(&a)), Sound::Ready),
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
        self.target = self.selected.filter(|_| self.in_ghostex()).map(|i| self.sessions[i].clone());
        (self.recording, self.recording_since, self.pending) = (true, now, None);
        self.rec.set_recording(true);
        let place = self.target.as_ref().map_or("the focused text box".into(), |s| s.title.clone());
        self.message = format!("For {place}. {how_to_stop}");
        self.out.push(Effect::HexStart);
    }

    fn discard(&mut self) {
        self.recording = false;
        self.rec.set_recording(false);
        self.holding.retain(|h| h.action != Action::Record);
        self.out.push(Effect::HexCancel);
    }

    fn stop_recording(&mut self) {
        (self.recording, self.transcribing) = (false, true);
        self.rec.set_recording(false);
        self.recording_in = self.front.clone();
        self.message = "Transcribing...".into();
        self.out.push(if self.target.is_some() { Effect::HexStopAndReturn } else { Effect::HexStopAndPaste });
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
        let practice = self.config.practice;
        match self.pending.clone() {
            Some(Pending::Transcript { session, .. }) if practice =>
                self.say(format!("Practice mode: would send to {}", session.title), Sound::Ready),
            Some(Pending::Transcript { session, text }) => {
                self.message = format!("Sending to {}...", session.title);
                self.sending = self.pending.take();
                self.out.push(Effect::Send { session: session.id, text });
            }
            Some(Pending::Pasted(app)) if app != self.front =>
                self.say("A different app is in front, so Return wasn't pressed", Sound::Error),
            None if self.in_ghostex() => self.message = "Nothing to send".into(),
            _ if practice => self.say("Practice mode: would press Return", Sound::Ready),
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
            Reply::HexStarted(Ok(())) => {}
            Reply::HexStarted(Err(e)) => {
                self.recording = false;
                self.rec.set_recording(false);
                self.say(format!("Hex didn't start: {e}"), Sound::Error);
            }
            Reply::Transcript(result) => {
                self.transcribing = false;
                match (result, self.target.take()) {
                    (Err(e), _) => self.say(format!("Hex: {e}"), Sound::Error),
                    (Ok(t), _) if t.is_empty() => self.say("No speech heard", Sound::Error),
                    (Ok(text), Some(session)) => {
                        self.pending = Some(Pending::Transcript { session, text });
                        self.say("Thumbs up to send, fist to discard", Sound::Ready);
                    }
                    _ => {}
                }
            }
            Reply::Pasted(result) => {
                self.transcribing = false;
                match result {
                    Err(e) => self.say(format!("Hex: {e}"), Sound::Error),
                    Ok(()) => {
                        self.pending = Some(Pending::Pasted(self.recording_in.clone()));
                        self.message = "Hex is pasting. Thumbs up presses Return".into();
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
            Reply::Sent(result) => {
                let sent = self.sending.take();
                match result {
                    Ok(()) => self.say("Sent", Sound::Sent),
                    Err(e) => {
                        if self.pending.is_none() { self.pending = sent } // keep the words so you can retry
                        self.say(format!("Not sent: {e}"), Sound::Error);
                    }
                }
            }
            Reply::Failed(e) => self.say(e, Sound::Error),
        }
        std::mem::take(&mut self.out)
    }

    // ---- display ----
    pub fn view(&self) -> View {
        if self.help_until.is_some() { return self.help() }
        if self.rec.paused {
            return View { state: State::Asleep, title: "Paused".into(), lines: vec![], transcript: None, message: "Look at the screen to carry on".into() };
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
        let transcript = match &self.pending { Some(Pending::Transcript { text, .. }) => Some(text.clone()), _ => None };
        View { state, title: title.into(), lines, transcript, message: self.message.clone() }
    }
}

fn symbols(k: &str) -> String { keys::parse(k).map_or(k.into(), |c| c.symbols()) }

impl Controller {
    /// Every gesture and what it does in this app.
    fn help(&self) -> View {
        let mut lines: Vec<(String, bool)> = self.config.all_gestures().into_iter()
            .filter_map(|g| Some((format!("{}: {}", capital(&self.config.gesture_name(g)), describe(self.config.action(&self.front, g)?)), false)))
            .collect();
        let flick = match self.config.click_finger {
            crate::config::ClickFinger::Off => None,
            f => Some(format!("Pinching, flick {} finger: click", f.name().to_lowercase())),
        };
        lines.extend(flick.map(|t| (t, false)));
        lines.extend(["Pinch and move: cursor", "Quick pinch: click", "Both hands pinching: drag or zoom", "Open palm, then fist: turn off"]
            .map(|t| (t.to_string(), false)));
        View { state: State::Awake, title: self.front_name.clone(), lines, transcript: None, message: String::new() }
    }
}

/// Things practice mode won't do: submit, run commands, or type.
fn is_held_back(a: &Action) -> bool {
    match a {
        Action::Run(_) | Action::Type(_) => true,
        Action::Keys(k) | Action::HoldKeys(k) | Action::RepeatKeys(k) => keys::parse(k).is_ok_and(|c| c.key == "return"),
        Action::Steps(s) => s.iter().any(is_held_back),
        _ => false,
    }
}

/// Plain words for an action, used in the panel and the editor.
pub fn describe(a: &Action) -> String {
    match a {
        Action::Nothing => "nothing".into(),
        Action::Keys(k) => format!("press {}", keys::parse(k).map_or(k.clone(), |c| c.symbols())),
        Action::Type(t) => format!("type \"{t}\""),
        Action::Scroll => "scroll".into(),
        Action::Record => "dictate while held".into(),
        Action::ToggleRecord => "start or finish dictating".into(),
        Action::Help => "show all gestures".into(),
        Action::HoldKeys(k) => format!("keep {} pressed", symbols(k)),
        Action::RepeatKeys(k) => format!("repeat {}", symbols(k)),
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
