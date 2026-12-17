//! Decides what each gesture does. Returns effects for the app to carry out, and is told the
//! outcome through `on_reply`, so it never touches the Mac itself.
use crate::config::{Action, Config, GHOSTEX, Gesture};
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
    out: Vec<Effect>,
}

impl Controller {
    pub fn new(config: Config) -> Self {
        let rec = Recognizer::new(config.timing.clone(), config.motion.clone());
        Controller { config, rec, front: String::new(), front_name: String::new(), sessions: vec![], selected: None,
                     recording: false, transcribing: false, target: None, recording_in: String::new(), pending: None,
                     sending: None, message: ASLEEP.into(), last_scroll: None, out: vec![] }
    }

    pub fn set_config(&mut self, config: Config) {
        self.rec.timing = config.timing.clone();
        self.rec.motion = config.motion.clone();
        self.config = config;
        self.update_scrolling();
    }

    /// Call whenever a different app comes to the front.
    pub fn set_front_app(&mut self, bundle_id: &str, name: &str) {
        (self.front, self.front_name) = (bundle_id.into(), name.into());
        self.update_scrolling();
    }

    fn update_scrolling(&mut self) {
        self.rec.scrolling = Gesture::ALL.into_iter()
            .filter(|g| self.config.action(&self.front, *g) == Some(&Action::Scroll)).collect();
    }

    pub fn is_recording(&self) -> bool { self.recording }

    pub fn on_event(&mut self, event: Event, now: f64) -> Vec<Effect> {
        if !matches!(event, Event::Scroll(_)) { self.last_scroll = None }
        match event {
            Event::Wake => {
                self.say("Ready", Sound::Wake);
                self.out.push(Effect::ListSessions);
            }
            Event::Sleep => self.message = ASLEEP.into(),
            Event::Pinch if self.recording => self.stop_recording(now),
            Event::Pinch => self.start_recording(now),
            Event::Fist => self.cancel(now),
            Event::Scroll(v) => self.scroll(v, now),
            Event::Do(g) => match self.config.action(&self.front, g).cloned() {
                Some(action) => self.perform(action),
                None => self.message = format!("{} does nothing in {}", capital(g.name()), self.front_name),
            },
        }
        std::mem::take(&mut self.out)
    }

    fn say(&mut self, text: impl Into<String>, sound: Sound) {
        self.message = text.into();
        self.out.push(Effect::Sound(sound));
    }

    // ---- actions ----
    fn perform(&mut self, action: Action) {
        match action {
            Action::Nothing | Action::Scroll => {}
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
        self.say("Pinch to dictate", Sound::Select);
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

    fn start_recording(&mut self, now: f64) {
        if self.transcribing { self.message = "Still transcribing the last one".into(); return }
        self.target = self.selected.filter(|_| self.in_ghostex()).map(|i| self.sessions[i].clone());
        (self.recording, self.pending) = (true, None);
        self.rec.set_recording(true, now);
        let place = self.target.as_ref().map_or("the focused text box".into(), |s| s.title.clone());
        self.message = format!("For {place}. Pinch to finish, fist to cancel");
        self.out.push(Effect::HexStart);
    }

    fn stop_recording(&mut self, now: f64) {
        (self.recording, self.transcribing) = (false, true);
        self.rec.set_recording(false, now);
        self.recording_in = self.front.clone();
        self.message = "Transcribing...".into();
        self.out.push(if self.target.is_some() { Effect::HexStopAndReturn } else { Effect::HexStopAndPaste });
    }

    fn cancel(&mut self, now: f64) {
        if self.recording {
            self.recording = false;
            self.rec.set_recording(false, now);
            self.out.push(Effect::HexCancel);
            self.say("Recording cancelled", Sound::Cancel);
        } else if let Some(p) = self.pending.take() {
            let text = if matches!(p, Pending::Pasted(_)) { "Cancelled; the pasted text stays" } else { "Discarded" };
            self.say(text, Sound::Cancel);
        } else {
            self.rec.awake = self.rec.keep_awake;
            self.say(ASLEEP, Sound::Cancel);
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
    pub fn on_reply(&mut self, reply: Reply, now: f64) -> Vec<Effect> {
        match reply {
            Reply::HexStarted(Ok(())) => {}
            Reply::HexStarted(Err(e)) => {
                self.recording = false;
                self.rec.set_recording(false, now);
                self.say(format!("Hex didn't start: {e}"), Sound::Error);
            }
            Reply::Transcript(result) => {
                self.transcribing = false;
                self.rec.stay_awake(now);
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
                self.rec.stay_awake(now);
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

/// Things practice mode won't do: submit, run commands, or type.
fn is_held_back(a: &Action) -> bool {
    match a {
        Action::Run(_) | Action::Type(_) => true,
        Action::Keys(k) => keys::parse(k).is_ok_and(|c| c.key == "return"),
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
