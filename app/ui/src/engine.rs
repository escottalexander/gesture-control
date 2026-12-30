//! Runs the app: takes what the camera sees, asks the controller what to do, and does it.
use async_channel::Sender;
use gesture_core::config::{Config, Gesture};
use gesture_core::custom::{Custom, Kind, Parts, Recorder};
use gesture_core::controller::{Controller, Effect, Reply, Sound, State, View};
use gesture_core::fit::{Fit, Fitting, Outcome};
use gesture_core::poses::Scene;
use gesture_core::practice::Practice;
use gesture_core::recognizer::Event;
use gesture_platform::actions;
use gesture_platform::camera::{self, Source, Tracker, Update};
use gpui::{Context, EventEmitter};
use std::path::PathBuf;
use std::time::Instant;

/// Something the editor shows has changed. Plain hand movement only notifies.
pub struct Changed;
impl EventEmitter<Changed> for Engine {}

enum Message { Hand(Result<Update, String>), Access(bool), Reply(Reply) }

/// Work for the engine from another thread, such as an agent's request.
pub type Job = Box<dyn FnOnce(&mut Engine, &mut Context<Engine>) + Send>;
/// Recent gestures, for agents watching what happens: a running number, when, what, and the app in front.
pub struct Logged { pub n: u64, pub t: f64, pub event: Event, pub app: String }

pub enum Mode {
    Normal,
    /// Recognize gestures for this app's setup, but do nothing.
    TryOut(String),
    /// Recording a gesture of your own.
    Create(Recorder),
    /// Fitting the limits to this person: they do each gesture and some everyday movements.
    Fit(Box<Fitting>),
}

#[derive(Clone, PartialEq)]
pub enum CameraState { Off, Starting, On, Problem(String) }

pub struct Engine {
    pub ctl: Controller,
    pub scene: Scene,
    pub mode: Mode,
    pub camera: CameraState,
    pub config_error: Option<String>,
    pub save_error: Option<String>,
    /// The latest gesture, for highlighting its row.
    pub last: Option<(Event, Instant)>,
    /// A gesture just recorded, with notes about it, waiting to be kept or dropped.
    pub draft: Option<Draft>,
    /// Limits just fitted, waiting to be kept or dropped, with the recordings they came from.
    pub fitted: Option<(Box<Fitting>, Outcome)>,
    /// The last few seconds, for testing a new gesture.
    pub recent: std::collections::VecDeque<gesture_core::custom::Snap>,
    last_failure: Option<Instant>,
    start: Instant,
    tracker: Option<Tracker>,
    /// Goes up each time the camera restarts, so late frames from the old one are ignored.
    generation: u32,
    to_ui: Sender<(u32, Message)>,
    to_worker: std::sync::mpsc::Sender<(Effect, gesture_core::config::Dictation)>,
    front: String,
    replay: Option<PathBuf>,
    /// Samples being saved for study.
    capture: Option<Capture>,
    /// Where the last samples went.
    pub last_capture: Option<PathBuf>,
    pub log: std::collections::VecDeque<Logged>,
    logged: u64,
    /// Seconds since the app started, as of the latest frame.
    pub now: f64,
    /// The tutorial's practice area. While there is one, what gestures do happens there and not on the Mac.
    pub practice: Option<Practice>,
    /// The first time the app opens: it explains the camera and key access before asking.
    pub welcome: bool,
}

/// A gesture just recorded, being looked over before it's kept.
pub struct Draft {
    pub recorder: Recorder,
    pub custom: Custom,
    pub notes: Vec<String>,
    /// What it will do, under All apps.
    pub action: Option<gesture_core::config::Action>,
    /// How close you are to it right now: 0 far, 1 spot on; it counts past one half.
    pub meter: f32,
    pub matches: u32,
    matching: bool,
    last_match: f64,
}

/// What the camera sees, being written to a file.
pub struct Capture { file: std::io::BufWriter<std::fs::File>, path: PathBuf, began: f64, seconds: f64, pub left: f64 }
/// How long samples are recorded for.
pub const CAPTURE_SECONDS: f64 = 30.0;

pub fn support_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("GESTURE_CONTROL_HOME") { return d.into() }
    actions::data_dir()
}
pub fn config_path() -> PathBuf { support_dir().join("config.toml") }

/// Inside the app bundle, or next to the program when run during development.
fn resources() -> PathBuf {
    if let Some(d) = std::env::var_os("GESTURE_CONTROL_RESOURCES") { return d.into() }
    actions::resources_dir()
}

impl Engine {
    pub fn new(replay: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let (to_ui, from_threads) = async_channel::unbounded();
        let (to_worker, jobs) = std::sync::mpsc::channel::<(Effect, gesture_core::config::Dictation)>();
        let replies = to_ui.clone();
        std::thread::spawn(move || for (effect, dictation) in jobs {
            if let Some(r) = actions::perform_slow(effect, &dictation) { let _ = replies.send_blocking((0, Message::Reply(r))); }
        });
        // Apps' names, so actions read "open Safari" rather than a bundle id.
        std::thread::spawn(|| gesture_core::config::remember_app_names(
            gesture_platform::apps::installed_apps().into_iter().map(|a| (a.bundle_id, a.name))));
        cx.spawn(async move |this, cx| {
            while let Ok((generation, message)) = from_threads.recv().await {
                if this.update(cx, |me, cx| me.receive(generation, message, cx)).is_err() { break }
            }
        }).detach();
        let (to_engine, jobs) = async_channel::unbounded::<Job>();
        cx.spawn(async move |this, cx| {
            while let Ok(job) = jobs.recv().await {
                if this.update(cx, |me, cx| job(me, cx)).is_err() { break }
            }
        }).detach();
        crate::mcp::serve(to_engine);

        let welcome = !config_path().exists() && replay.is_none();
        let (config, config_error) = match Config::load(&config_path()) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(e)),
        };
        let mut me = Engine {
            ctl: Controller::new(config), scene: Scene::default(), mode: Mode::Normal, camera: CameraState::Off, config_error,
            save_error: None, last: None, draft: None, fitted: None, recent: Default::default(), last_failure: None, start: Instant::now(), tracker: None,
            generation: 0, to_ui, to_worker, front: String::new(), replay, capture: None, last_capture: None,
            log: Default::default(), logged: 0, now: 0.0, practice: None, welcome,
        };
        if !welcome { me.start_camera(cx) }
        me
    }


    // ---- camera ----
    pub fn start_camera(&mut self, cx: &mut Context<Self>) {
        self.stop_camera(cx);
        self.camera = CameraState::Starting;
        if self.replay.is_some() { self.track(); return }
        let (send, generation) = (self.to_ui.clone(), self.generation);
        camera::request_access(move |ok| { let _ = send.try_send((generation, Message::Access(ok))); });
    }
    fn track(&mut self) {
        let source = match &self.replay {
            Some(p) => Source::Replay(p.clone()),
            None => Source::Camera(self.ctl.config.camera.clone()),
        };
        let (send, generation) = (self.to_ui.clone(), self.generation);
        let tracker = Tracker::start(source, resources(), move |u| { let _ = send.try_send((generation, Message::Hand(u))); });
        tracker.set_limits(self.ctl.config.fit.shapes.unwrap_or_default());
        self.tracker = Some(tracker);
    }
    pub fn stop_camera(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        (self.tracker, self.scene, self.camera) = (None, Scene::default(), CameraState::Off);
        let effects = self.ctl.release_all(); // nothing could stop a recording or a drag without a camera
        self.perform(effects);
        if matches!(self.mode, Mode::Create(_) | Mode::Fit(_)) { self.mode = Mode::Normal }
        self.ctl.rec.awake = false;
        cx.emit(Changed);
        cx.notify();
    }

    // ---- the loop ----
    fn receive(&mut self, generation: u32, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Reply(r) => {
                if matches!(r, Reply::DictateStarted(Err(_))) && let Some(p) = self.practice.as_mut() { p.listening = false }
                let effects = self.ctl.on_reply(r);
                self.perform(effects);
            }
            _ if generation != self.generation => return,
            Message::Access(true) => self.track(),
            Message::Access(false) => self.camera = CameraState::Problem("No camera access".into()),
            Message::Hand(Err(e)) => {
                self.stop_camera(cx);
                self.camera = CameraState::Problem(e);
            }
            Message::Hand(Ok(update)) => {
                if self.camera != CameraState::On { self.camera = CameraState::On; cx.emit(Changed) }
                // Fallen behind (the window busy, say): skip what's stale rather than act on it late,
                // so a moment's delay can't build up into seconds of the cursor lagging behind your hand.
                if self.replay.is_none() && update.at.elapsed() > std::time::Duration::from_millis(250) { return }
                self.watch_front_app();
                self.scene = update.scene;
                let now = update.at.saturating_duration_since(self.start).as_secs_f64();
                self.now = now;
                self.recent.push_back(gesture_core::custom::Snap { t: now, scene: self.scene.clone() });
                while self.recent.front().is_some_and(|s| now - s.t > 4.0) { self.recent.pop_front(); }
                self.test_draft(now, cx);
                self.keep_sample(now, cx);
                self.on_frame(now, cx);
                cx.notify();
                return;
            }
        }
        cx.emit(Changed);
        cx.notify();
    }

    fn watch_front_app(&mut self) {
        let Some(app) = actions::front_app() else { return };
        if app.bundle_id != self.front {
            self.ctl.set_front_app(&app.bundle_id, &app.name);
            self.front = app.bundle_id;
            self.choose_gestures();
        }
    }

    fn on_frame(&mut self, now: f64, cx: &mut Context<Self>) {
        if let Mode::Create(r) = &mut self.mode {
            if let Some(s) = r.update(&self.scene, now) { actions::play(s); cx.emit(Changed) }
            if r.done() {
                let custom = &self.ctl.config.custom;
                let id = custom.iter().map(|c| c.id).max().unwrap_or(0) + 1;
                let finished = r.finish(id, custom);
                let action = self.draft.as_ref().and_then(|d| d.action.clone());
                if let (Some((c, notes)), Mode::Create(recorder)) = (finished, std::mem::replace(&mut self.mode, Mode::Normal)) {
                    self.draft = Some(Draft { recorder, custom: c, notes, action, meter: 0.0, matches: 0, matching: false, last_match: 0.0 });
                }
                self.set_mode(Mode::Normal, cx);
            }
            return;
        }
        if let Mode::Fit(f) = &mut self.mode {
            let before = (f.step(), f.capturing());
            if let Some(s) = f.update(&self.scene, now) && self.replay.is_none() { actions::play(s) }
            if before != (f.step(), f.capturing()) { cx.emit(Changed) }
            self.finish_fitting(cx);
            return;
        }
        // Before anything this frame, so the moment practice is finished is noticed straight away.
        let was = self.practice.as_ref().is_some_and(|p| p.finished);
        for event in self.ctl.rec.update(&self.scene, now) {
            let small = matches!(event, Event::Move(..) | Event::Look(_) | Event::Scroll(_));
            if !matches!(event, Event::Move(..) | Event::Look(_) | Event::End(_)) { self.last = Some((event, Instant::now())) }
            if self.replay.is_some() && !small { eprintln!("replay {now:.1}s: {event:?} in {}", self.front) }
            if !small && !matches!(event, Event::Move(..) | Event::Look(_)) {
                self.logged += 1;
                self.log.push_back(Logged { n: self.logged, t: now, event, app: self.front.clone() });
                if self.log.len() > 300 { self.log.pop_front(); }
            }
            if event == Event::Release && let Some(p) = self.practice.as_mut() { p.let_go() }
            if self.acting() {
                let effects = self.ctl.on_event(event, now);
                self.perform(effects);
            }
            if !small { cx.emit(Changed) }
        }
        if self.acting() {
            let effects = self.ctl.tick(now);
            self.perform(effects);
        }
        if let Some(r) = self.practice.as_mut().and_then(|p| p.tick(now)) {
            let effects = self.ctl.on_reply(r);
            self.perform(effects);
        }
        if !was && self.practice.as_ref().is_some_and(|p| p.finished) { cx.emit(Changed) }
    }

    /// Whether gestures do things: normally, or in the tutorial's practice area.
    fn acting(&self) -> bool { matches!(self.mode, Mode::Normal) || self.practice.is_some() && matches!(self.mode, Mode::TryOut(_)) }

    /// Does what the controller asked, in the practice area if there is one. Sounds still play.
    fn perform(&mut self, effects: Vec<Effect>) {
        if self.practice.is_none() { return self.carry_out(effects) }
        for effect in effects {
            if matches!(effect, Effect::Sound(_)) { self.carry_out(vec![effect]); continue }
            let now = self.now;
            // Set-up dictation runs for real, typing into the practice text box.
            if self.practice.as_ref().is_some_and(|p| p.real(&effect)) {
                if let Some(p) = self.practice.as_mut() { p.apply(effect.clone(), now); }
                self.carry_out(vec![effect]);
                continue;
            }
            if let Some(r) = self.practice.as_mut().and_then(|p| p.apply(effect, now)) {
                let more = self.ctl.on_reply(r);
                self.perform(more);
            }
        }
    }

    /// For the tutorial: a fresh practice area, or none.
    pub fn set_practice(&mut self, practice: Option<Practice>, cx: &mut Context<Self>) {
        let effects = self.ctl.release_all();
        self.perform(effects);
        self.practice = practice;
        cx.notify();
    }

    pub fn carry_out(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match actions::perform_now(effect) {
                Ok(None) => {}
                Ok(Some(slow)) => { let _ = self.to_worker.send((slow, self.ctl.config.dictation.clone())); }
                Err(e) => {
                    // Moving the cursor or scrolling would otherwise fail many times a second.
                    if self.last_failure.is_some_and(|t| t.elapsed().as_secs() < 4) { break }
                    self.last_failure = Some(Instant::now());
                    let more = self.ctl.on_reply(Reply::Failed(e)); // only ever plays a sound
                    for e in more { let _ = actions::perform_now(e); }
                    break; // don't carry on with half of a sequence
                }
            }
        }
    }

    // ---- modes ----
    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let effects = self.ctl.release_all();
        self.perform(effects);
        let keep = matches!(mode, Mode::TryOut(_));
        if !keep { self.practice = None }
        (self.ctl.rec.awake, self.ctl.rec.keep_awake) = (keep, keep);
        self.mode = mode;
        self.last = None;
        self.choose_gestures();
        cx.emit(Changed);
        cx.notify();
    }
    /// For the tutorial: on, or waiting to be turned on.
    pub fn set_awake(&mut self, on: bool, cx: &mut Context<Self>) {
        self.ctl.rec.awake = on;
        self.last = None;
        cx.notify();
    }
    /// Which gestures to look for, given the app in front and what we're doing.
    fn choose_gestures(&mut self) {
        match &self.mode {
            Mode::TryOut(bundle) => { let b = bundle.clone(); self.ctl.watch_for(&b, true) }
            _ => { let f = self.front.clone(); self.ctl.watch_for(&f, false) }
        }
    }
    /// `replaces`: recording your own way of doing a built-in gesture.
    pub fn start_recorder(&mut self, name: &str, parts: Parts, kind: Kind, replaces: Option<Gesture>, cx: &mut Context<Self>) {
        self.draft = None;
        self.recent.clear();
        let mut r = Recorder::new(name, parts, kind);
        r.replaces = replaces;
        self.set_mode(Mode::Create(r), cx);
    }
    // ---- fitting the limits to someone ----
    pub fn start_fitting(&mut self, cx: &mut Context<Self>) {
        self.fitted = None;
        self.set_mode(Mode::Fit(Box::new(Fitting::new(&self.ctl.config))), cx);
    }
    /// Records only this one, leaving everything recorded before as it is.
    pub fn start_fitting_just(&mut self, ask: gesture_core::fit::Ask, cx: &mut Context<Self>) {
        self.fitted = None;
        self.set_mode(Mode::Fit(Box::new(Fitting::just(&self.ctl.config, ask))), cx);
    }
    /// Skips a step, say.
    pub fn change_fitting(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Fitting)) {
        if let Mode::Fit(f) = &mut self.mode { change(f) }
        self.finish_fitting(cx);
        cx.emit(Changed);
        cx.notify();
    }
    /// Does one step again, keeping the rest.
    pub fn redo_fit(&mut self, step: usize, cx: &mut Context<Self>) {
        let Some((mut f, _)) = self.fitted.take() else { return };
        f.redo(step);
        self.set_mode(Mode::Fit(f), cx);
    }
    fn finish_fitting(&mut self, cx: &mut Context<Self>) {
        if !matches!(&self.mode, Mode::Fit(f) if f.done()) { return }
        if let Mode::Fit(f) = std::mem::replace(&mut self.mode, Mode::Normal) {
            let outcome = f.outcome();
            let fit = outcome.fit.clone();
            self.fitted = Some((f, outcome));
            // Recognizing with the new limits, but doing nothing, so they can be tried before they're kept.
            self.set_mode(Mode::TryOut(String::new()), cx);
            self.use_fit(&fit);
            if self.replay.is_none() { actions::play(Sound::Ready) }
        }
    }
    fn use_fit(&mut self, fit: &Fit) {
        self.ctl.rec.fit = fit.clone();
        if let Some(t) = &self.tracker { t.set_limits(fit.shapes.unwrap_or_default()) }
    }
    /// Stops, or throws away what's waiting to be kept.
    pub fn drop_fit(&mut self, cx: &mut Context<Self>) {
        self.fitted = None;
        let fit = self.ctl.config.fit.clone();
        self.use_fit(&fit);
        self.set_mode(Mode::Normal, cx);
    }
    pub fn keep_fit(&mut self, fit: Fit, cx: &mut Context<Self>) {
        self.edit(cx, |c| c.fit = fit);
        self.drop_fit(cx);
    }

    pub fn keep_draft(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.draft.take() else { return };
        let (c, action) = (d.custom, d.action);
        self.edit(cx, |config| {
            if let Some(old) = c.replaces.and_then(|g| config.version_of(g)).map(|o| o.id) { config.remove_custom(old) }
            if let Some(a) = action.filter(|_| c.replaces.is_none()) { config.everywhere.insert(Gesture::Custom(c.id), a); }
            config.custom.push(c);
        })
    }
    /// Records one try again, keeping the others.
    pub fn redo_try(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(d) = self.draft.as_mut() else { return };
        let mut r = d.recorder.clone();
        r.redo(i);
        self.set_mode(Mode::Create(r), cx);
    }
    /// Shows how close you are to the gesture being looked over, and counts matches.
    fn test_draft(&mut self, now: f64, cx: &mut Context<Self>) {
        if !matches!(self.mode, Mode::Normal) { return }
        let Some(d) = self.draft.as_mut() else { return };
        let score = d.custom.score(&self.scene, &self.recent);
        d.meter = score.map_or(0.0, |s| ((2.0 - s) / 2.0).clamp(0.0, 1.0));
        let on = score.is_some_and(|s| s < 1.0);
        if on && !d.matching && now - d.last_match > 0.8 {
            d.last_match = now;
            d.matches += 1;
            actions::play(gesture_core::controller::Sound::Sent);
            cx.emit(Changed);
        }
        d.matching = on;
        cx.notify();
    }
    pub fn capturing(&self) -> Option<f64> { self.capture.as_ref().map(|c| c.left) }
    /// Saves what the camera sees, points only, for the next few seconds.
    pub fn start_capture(&mut self, label: &str, seconds: f64, cx: &mut Context<Self>) {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let safe: String = label.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '-' }).collect();
        let path = support_dir().join("samples").join(format!("{safe}-{stamp}.jsonl"));
        let file = std::fs::create_dir_all(path.parent().unwrap_or(&path)).and_then(|_| std::fs::File::create(&path));
        match file {
            Ok(f) => {
                self.capture = Some(Capture { file: std::io::BufWriter::new(f), path, began: -1.0, seconds, left: seconds });
                actions::play(gesture_core::controller::Sound::Wake);
            }
            Err(e) => self.save_error = Some(format!("Couldn't save samples: {e}")),
        }
        cx.emit(Changed);
    }
    pub fn stop_capture(&mut self, cx: &mut Context<Self>) {
        use std::io::Write;
        let Some(mut c) = self.capture.take() else { return };
        let _ = c.file.flush();
        self.last_capture = Some(c.path);
        actions::play(gesture_core::controller::Sound::Ready);
        cx.emit(Changed);
    }
    fn keep_sample(&mut self, now: f64, cx: &mut Context<Self>) {
        use std::io::Write;
        let Some(c) = self.capture.as_mut() else { return };
        if c.began < 0.0 { c.began = now }
        let line = gesture_core::capture::Frame::of(now - c.began, &self.scene).line();
        let failed = writeln!(c.file, "{line}").is_err();
        let left = c.seconds - (now - c.began);
        if (left.ceil() - c.left.ceil()).abs() >= 1.0 { cx.emit(Changed) }
        c.left = left;
        if failed || left <= 0.0 { self.stop_capture(cx) }
    }
    // ---- settings ----
    /// After the welcome: saves the settings, so it isn't shown again, and turns on the camera.
    pub fn begin(&mut self, cx: &mut Context<Self>) {
        self.welcome = false;
        self.edit(cx, |_| {});
        self.start_camera(cx);
    }
    pub fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Config)) {
        if self.config_error.is_some() { return } // never write over a file we couldn't read
        let mut config = self.ctl.config.clone();
        change(&mut config);
        self.save_error = config.save(&config_path()).err().map(|e| format!("Settings weren't saved: {e}"));
        let fit = config.fit.clone();
        self.ctl.set_config(config);
        self.use_fit(&fit);
        self.choose_gestures();
        cx.emit(Changed);
        cx.notify();
    }
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        match Config::load(&config_path()) {
            Ok(c) => { let fit = c.fit.clone(); self.ctl.set_config(c); self.use_fit(&fit); self.choose_gestures(); self.config_error = None }
            Err(e) => self.config_error = Some(e),
        }
        cx.emit(Changed);
        cx.notify();
    }

    /// What the floating panel shows. Nothing while the camera is off or you're trying gestures out.
    pub fn view(&self) -> Option<View> {
        if let CameraState::Problem(e) = &self.camera {
            return Some(View { state: State::Asleep, title: "Camera stopped".into(), lines: vec![], message: e.clone() });
        }
        if self.camera != CameraState::On { return None }
        match &self.mode {
            Mode::Normal => Some(self.ctl.view()),
            Mode::TryOut(_) => None,
            Mode::Create(r) => Some(r.view()),
            Mode::Fit(f) => Some(f.view()),
        }
    }

    pub fn shutdown(&mut self) {
        self.tracker = None;
        // Wait for this one: otherwise dictation would keep recording after the app is gone.
        for effect in self.ctl.release_all() {
            if let Ok(Some(slow)) = actions::perform_now(effect) { actions::perform_slow(slow, &self.ctl.config.dictation); }
        }
    }
}
