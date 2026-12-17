//! Runs the app: takes what the camera sees, asks the controller what to do, and does it.
use async_channel::Sender;
use gesture_core::config::Config;
use gesture_core::custom::{Custom, Kind, Parts, Recorder};
use gesture_core::controller::{Controller, Effect, Reply, State, View};
use gesture_core::poses::Scene;
use gesture_core::recognizer::Event;
use gesture_core::trial::{self, IdleTest, Method, Rng, Row, Trial};
use gesture_mac::actions;
use gesture_mac::camera::{self, Source, Tracker, Update};
use gpui::{Context, EventEmitter};
use std::path::PathBuf;
use std::time::Instant;

/// Something the editor shows has changed. Plain hand movement only notifies.
pub struct Changed;
impl EventEmitter<Changed> for Engine {}

enum Message { Hand(Result<Update, String>), Access(bool), Reply(Reply) }

pub enum Mode {
    Normal,
    /// Recognize gestures for this app's setup, but do nothing.
    TryOut(String),
    Trial(Trial),
    Idle(IdleTest),
    /// Recording a gesture of your own.
    Create(Recorder),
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
    pub results: Vec<Row>,
    /// A gesture just recorded, with notes about it, waiting to be kept or dropped.
    pub draft: Option<(Custom, Vec<String>)>,
    last_failure: Option<Instant>,
    start: Instant,
    tracker: Option<Tracker>,
    /// Goes up each time the camera restarts, so late frames from the old one are ignored.
    generation: u32,
    to_ui: Sender<(u32, Message)>,
    to_worker: std::sync::mpsc::Sender<(Effect, String)>,
    front: String,
    replay: Option<PathBuf>,
}

fn support_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("GESTURE_CONTROL_HOME") { return d.into() }
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Gesture Control")
}
pub fn config_path() -> PathBuf { support_dir().join("config.toml") }
fn results_path() -> PathBuf { support_dir().join("trials.tsv") }

/// Inside the app bundle, or next to the program when run during development.
fn resources() -> PathBuf {
    if let Some(d) = std::env::var_os("GESTURE_CONTROL_RESOURCES") { return d.into() }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent().and_then(|p| p.parent()).map(|p| p.join("Resources")).unwrap_or_default()
}

impl Engine {
    pub fn new(replay: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let (to_ui, from_threads) = async_channel::unbounded();
        let (to_worker, jobs) = std::sync::mpsc::channel::<(Effect, String)>();
        let replies = to_ui.clone();
        std::thread::spawn(move || for (effect, hex) in jobs {
            if let Some(r) = actions::perform_slow(effect, &hex) { let _ = replies.send_blocking((0, Message::Reply(r))); }
        });
        cx.spawn(async move |this, cx| {
            while let Ok((generation, message)) = from_threads.recv().await {
                if this.update(cx, |me, cx| me.receive(generation, message, cx)).is_err() { break }
            }
        }).detach();

        let (config, config_error) = match Config::load(&config_path()) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(e)),
        };
        let mut me = Engine {
            ctl: Controller::new(config), scene: Scene::default(), mode: Mode::Normal, camera: CameraState::Off, config_error,
            save_error: None, last: None, results: trial::load(&results_path()), draft: None, last_failure: None, start: Instant::now(), tracker: None,
            generation: 0, to_ui, to_worker, front: String::new(), replay,
        };
        me.start_camera(cx);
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
        self.tracker = Some(Tracker::start(source, resources(), move |u| { let _ = send.try_send((generation, Message::Hand(u))); }));
    }
    pub fn stop_camera(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        (self.tracker, self.scene, self.camera) = (None, Scene::default(), CameraState::Off);
        let effects = self.ctl.release_all(); // nothing could stop a recording or a drag without a camera
        self.carry_out(effects);
        if matches!(self.mode, Mode::Create(_)) { self.mode = Mode::Normal }
        self.ctl.rec.awake = false;
        cx.emit(Changed);
        cx.notify();
    }

    // ---- the loop ----
    fn receive(&mut self, generation: u32, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Reply(r) => {
                let effects = self.ctl.on_reply(r);
                self.carry_out(effects);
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
                self.watch_front_app();
                self.scene = update.scene;
                self.on_frame(update.at.saturating_duration_since(self.start).as_secs_f64(), cx);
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
                self.draft = r.finish(id, custom);
                self.set_mode(Mode::Normal, cx);
            }
            return;
        }
        if let Mode::Trial(t) = &self.mode { self.ctl.rec.scrolling = t.scrolling() }
        for event in self.ctl.rec.update(&self.scene, now) {
            let small = matches!(event, Event::Move(..) | Event::Scroll(_));
            if !matches!(event, Event::Move(..) | Event::End(_)) { self.last = Some((event, Instant::now())) }
            if self.replay.is_some() && !small { eprintln!("replay {now:.1}s: {event:?} in {}", self.front) }
            let sound = match &mut self.mode {
                Mode::Normal => {
                    let effects = self.ctl.on_event(event, now);
                    self.carry_out(effects);
                    None
                }
                Mode::TryOut(_) | Mode::Create(_) => None,
                Mode::Trial(t) => t.on_event(event, now),
                Mode::Idle(t) => {
                    t.on_event(event);
                    self.ctl.rec.awake = true; // being turned off by accident is one mistake, not the end of the test
                    None
                }
            };
            if let Some(s) = sound { actions::play(s) }
            if !small { cx.emit(Changed) }
        }
        if matches!(self.mode, Mode::Normal) {
            let effects = self.ctl.tick(now);
            self.carry_out(effects);
        }
        let finished = match &mut self.mode {
            Mode::Trial(t) => {
                if let Some(s) = t.tick(now) { actions::play(s) }
                t.done.then(|| std::mem::take(&mut t.rows))
            }
            Mode::Idle(t) => t.tick(now).map(|r| vec![r]),
            _ => None,
        };
        if let Some(rows) = finished { self.keep_results(rows, cx) }
    }

    fn carry_out(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match actions::perform_now(effect) {
                Ok(None) => {}
                Ok(Some(slow)) => { let _ = self.to_worker.send((slow, self.ctl.config.hex_path.clone())); }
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
        self.carry_out(effects);
        let keep = matches!(mode, Mode::TryOut(_) | Mode::Trial(_));
        (self.ctl.rec.awake, self.ctl.rec.keep_awake) = (keep || matches!(mode, Mode::Idle(_)), keep);
        self.mode = mode;
        self.last = None;
        self.choose_gestures();
        cx.emit(Changed);
        cx.notify();
    }
    /// Which gestures to look for, given the app in front and what we're doing.
    fn choose_gestures(&mut self) {
        match &self.mode {
            Mode::TryOut(bundle) => { let b = bundle.clone(); self.ctl.watch_for(&b, true) }
            Mode::Trial(_) => { self.ctl.watch_for("", false); self.ctl.rec.customs.clear(); self.ctl.rec.toggles.clear() }
            _ => { let f = self.front.clone(); self.ctl.watch_for(&f, false) }
        }
    }
    pub fn start_recorder(&mut self, name: &str, parts: Parts, kind: Kind, cx: &mut Context<Self>) {
        self.draft = None;
        self.set_mode(Mode::Create(Recorder::new(name, parts, kind)), cx);
    }
    pub fn keep_draft(&mut self, cx: &mut Context<Self>) {
        if let Some((c, _)) = self.draft.take() { self.edit(cx, |config| config.custom.push(c)) }
    }
    pub fn start_trial(&mut self, label: &str, method: Method, cx: &mut Context<Self>) {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64 | 1);
        self.set_mode(Mode::Trial(Trial::new(label, &[method], if method == Method::EachGesture { 30 } else { 10 }, Rng(seed))), cx);
    }
    fn keep_results(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if let Err(e) = trial::save(&rows, &time.to_string(), &results_path()) { self.save_error = Some(format!("Results weren't saved: {e}")) }
        self.results.extend(rows);
        cx.emit(Changed);
    }

    // ---- settings ----
    pub fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Config)) {
        if self.config_error.is_some() { return } // never write over a file we couldn't read
        let mut config = self.ctl.config.clone();
        change(&mut config);
        self.save_error = config.save(&config_path()).err().map(|e| format!("Settings weren't saved: {e}"));
        self.ctl.set_config(config);
        self.choose_gestures();
        cx.emit(Changed);
        cx.notify();
    }
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        match Config::load(&config_path()) {
            Ok(c) => { self.ctl.set_config(c); self.choose_gestures(); self.config_error = None }
            Err(e) => self.config_error = Some(e),
        }
        cx.emit(Changed);
        cx.notify();
    }

    /// What the floating panel shows. Nothing while the camera is off or you're trying gestures out.
    pub fn view(&self) -> Option<View> {
        if let CameraState::Problem(e) = &self.camera {
            return Some(View { state: State::Asleep, title: "Camera stopped".into(), lines: vec![], transcript: None, message: e.clone() });
        }
        if self.camera != CameraState::On { return None }
        match &self.mode {
            Mode::Normal => Some(self.ctl.view()),
            Mode::TryOut(_) => None,
            Mode::Trial(t) => Some(t.view()),
            Mode::Idle(t) => Some(t.view()),
            Mode::Create(r) => Some(r.view()),
        }
    }

    pub fn shutdown(&mut self) {
        self.tracker = None;
        // Wait for this one: otherwise Hex would keep recording after the app is gone.
        for effect in self.ctl.release_all() {
            if let Ok(Some(slow)) = actions::perform_now(effect) { actions::perform_slow(slow, &self.ctl.config.hex_path); }
        }
    }
}
