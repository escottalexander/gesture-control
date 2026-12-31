//! Looks for a newer version now and then, and installs it when Update is clicked. The work is in
//! `gesture_platform::update`; this decides when, and what the settings window says about it.
use crate::engine::{support_dir, Changed, Engine, Mode};
use gesture_core::update::{Release, Version};
use gesture_platform::update::{self, Place, Ready, Source, Step, Stuck};
use gpui::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

#[derive(Debug)]
pub enum State {
    Idle,
    Checking,
    /// Asked for by hand, and there was nothing newer.
    Newest,
    CheckFailed(String),
    Downloading(f32),
    Proving,
    /// Everything is ready, but this is in the way.
    Waiting(&'static str),
    Installing,
    Failed(String),
}

pub struct Updater {
    engine: Entity<Engine>,
    pub state: State,
    pub offer: Option<Release>,
    /// Why this copy can't update itself, found out when there is something to offer.
    pub stuck: Option<Stuck>,
    /// "Later" was clicked: quiet until the app is next opened, or a newer version still.
    pub later: bool,
    pub notes_open: bool,
    /// What the update that just finished has to say.
    pub news: Option<String>,
    place: Option<Place>,
    cancel: Arc<AtomicBool>,
    answered: Option<SystemTime>,
    asked: Option<SystemTime>,
}

pub fn current() -> Version { Version::parse(env!("CARGO_PKG_VERSION")).expect("the version is three numbers") }
fn work() -> PathBuf { support_dir().join("update") }
const DAY: Duration = Duration::from_secs(24 * 3600);
const AGAIN: Duration = Duration::from_secs(2 * 3600);

impl Updater {
    /// `installed`: the version an update put in place just before this start.
    pub fn new(engine: Entity<Engine>, installed: Option<Version>, cx: &mut Context<Self>) -> Self {
        let news = installed.map(|v| if v == current() { format!("Updated to {v}. Gestures start off, as always when the app opens.") }
            else { format!("Version {v} didn't start, so this is still {}.", current()) });
        cx.spawn(async move |this, cx| {
            // Not while everything else is starting. After that it looks at the clock rather than
            // counting, since a sleeping computer doesn't count.
            cx.background_executor().timer(Duration::from_secs(10)).await;
            while this.update(cx, |me, cx| me.check_if_due(cx)).is_ok() { cx.background_executor().timer(Duration::from_secs(300)).await }
        }).detach();
        Updater { engine, state: State::Idle, offer: None, stuck: None, later: false, notes_open: false, news, place: None,
                  cancel: Default::default(), answered: None, asked: None }
    }

    fn to(&mut self, state: State, cx: &mut Context<Self>) {
        if Source::find().test { eprintln!("update: {state:?}, offering {:?}, stuck {:?}", self.offer.as_ref().map(|o| o.version), self.stuck) }
        self.state = state;
        cx.notify();
    }
    /// Downloading or installing.
    pub fn working(&self) -> bool { matches!(self.state, State::Downloading(_) | State::Proving | State::Waiting(_) | State::Installing) }
    pub fn can_stop(&self) -> bool { self.working() && !matches!(self.state, State::Installing) }

    fn check_if_due(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.read(cx);
        // Before the welcome page has been read, nothing goes out.
        if !engine.ctl.config.check_updates || engine.welcome { return }
        // A clock set back shouldn't stop it for good.
        let past = |t: Option<SystemTime>, d: Duration| t.is_none_or(|t| t.elapsed().map_or(true, |e| e > d));
        if past(self.answered, DAY) && past(self.asked, AGAIN) { self.check(false, cx) }
    }

    /// `by_hand`: says how it went even if there's nothing new.
    pub fn check(&mut self, by_hand: bool, cx: &mut Context<Self>) {
        if self.working() || matches!(self.state, State::Checking) { return }
        self.asked = Some(SystemTime::now());
        if by_hand { self.to(State::Checking, cx) }
        let answer = cx.background_executor().spawn(async {
            let offer = update::check(&Source::find(), current())?;
            Ok(offer.map(|o| (o, Place::find())))
        });
        cx.spawn(async move |this, cx| {
            let answer: Result<_, String> = answer.await;
            let _ = this.update(cx, |me, cx| {
                if me.working() { return } // Update was clicked meanwhile
                match answer {
                    Ok(found) => {
                        me.answered = Some(SystemTime::now());
                        let none = found.is_none();
                        let (offer, place) = found.unzip();
                        if by_hand || offer.as_ref().map(|o| o.version) != me.offer.as_ref().map(|o| o.version) { me.later = false }
                        me.offer = offer;
                        (me.place, me.stuck) = match place { Some(Ok(p)) => (Some(p), None), Some(Err(s)) => (None, Some(s)), None => (None, None) };
                        me.to(if by_hand && none { State::Newest } else { State::Idle }, cx);
                        // For testing with made-up releases, when nobody is there to click.
                        if Source::find().test && std::env::var_os("GESTURE_CONTROL_UPDATE_CLICK").is_some() && matches!(me.state, State::Idle) { me.start(cx) }
                    }
                    // Being offline is nobody's news unless they asked.
                    Err(e) if by_hand => me.to(State::CheckFailed(e), cx),
                    Err(_) => {}
                }
                cx.notify();
            });
        }).detach();
    }

    /// The click on Update. Gestures go on working until it's ready.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if self.working() { return }
        let (Some(release), Some(place)) = (self.offer.clone(), self.place.clone()) else { return };
        self.cancel = Default::default();
        self.to(State::Downloading(0.0), cx);
        let (send, steps) = async_channel::unbounded();
        let (cancel, place2) = (self.cancel.clone(), place.clone());
        std::thread::spawn(move || {
            let tell = |s: Step| { let _ = send.try_send(Ok(s)); };
            let done = update::prepare(&Source::find(), &release, &place2, &work(), &cancel, tell);
            let _ = send.try_send(Err(done));
        });
        cx.spawn(async move |this, cx| {
            let ready = loop {
                match steps.recv().await {
                    Ok(Ok(step)) => { let _ = this.update(cx, |me, cx| me.to(match step { Step::Downloading(p) => State::Downloading(p), Step::Checking => State::Proving }, cx)); }
                    Ok(Err(done)) => break done,
                    Err(_) => break Err("The update stopped unexpectedly. Nothing was changed.".into()),
                }
            };
            Self::finish(this, ready, place, cx).await;
        }).detach();
    }

    async fn finish(this: WeakEntity<Self>, ready: Result<Ready, String>, place: Place, cx: &mut AsyncApp) {
        let fail = |e: String, cx: &mut AsyncApp| { let _ = this.update(cx, |me, cx| me.to(if me.cancel.load(Ordering::Relaxed) { State::Idle } else { State::Failed(e) }, cx)); };
        let ready = match ready { Ok(r) => r, Err(e) => return fail(e, cx) };
        // Doesn't cut off dictation, a drag or a recording.
        loop {
            let go = this.update(cx, |me, cx| {
                if me.cancel.load(Ordering::Relaxed) { return None }
                let busy = in_use(me.engine.read(cx));
                me.to(busy.map_or(State::Installing, State::Waiting), cx);
                Some(busy.is_none())
            });
            match go { Ok(Some(true)) => break, Ok(Some(false)) => cx.background_executor().timer(Duration::from_millis(300)).await,
                       Ok(None) => { let _ = std::fs::remove_dir_all(work()); return fail(String::new(), cx) } Err(_) => return }
        }
        let at = place.clone();
        if let Err(e) = cx.background_executor().spawn(async move { update::install(&ready, &at, &work()) }).await { return fail(e, cx) }
        // Something may have been started in that moment.
        while this.update(cx, |me, cx| in_use(me.engine.read(cx)).is_some()).unwrap_or(false) { cx.background_executor().timer(Duration::from_millis(300)).await }
        match update::reopen(&place) {
            Ok(()) => { cx.update(|cx| cx.quit()); }
            Err(_) => fail("The new version is installed. Quit Gesture Control and open it again to start using it.".into(), cx),
        }
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) { self.cancel.store(true, Ordering::Relaxed); cx.notify() }

    /// One line on where things stand, for Settings.
    pub fn line(&self) -> String {
        match &self.state {
            State::Checking => "Checking...".into(),
            State::CheckFailed(e) => e.clone(),
            State::Newest => "This is the newest version.".into(),
            _ => match &self.offer { Some(o) => format!("Version {} is out: see the top of this window.", o.version), None => "Each new version waits for you to click Update.".into() },
        }
    }
}

/// What an update would cut off right now, as the end of "It installs once ...".
fn in_use(e: &Engine) -> Option<&'static str> {
    if e.ctl.is_dictating() { Some("you've finished dictating") }
    else if e.ctl.is_dragging() { Some("you've let go") }
    else if matches!(e.mode, Mode::Create(_)) || e.draft.is_some() { Some("you've kept or discarded the gesture you recorded") }
    else if matches!(e.mode, Mode::Fit(_)) || e.fitted.is_some() { Some("you've finished fitting gestures to you") }
    else if e.capturing().is_some() { Some("the samples are recorded") }
    else { None }
}

/// The app's one updater.
pub struct Shared(pub Entity<Updater>);
impl Global for Shared {}

/// Redraws the window when the updater has something to say.
pub fn follow(engine: &Entity<Engine>, cx: &mut App) {
    let engine = engine.clone();
    let updater = cx.global::<Shared>().0.clone();
    cx.observe(&updater, move |_, cx| engine.update(cx, |_, cx| cx.emit(Changed))).detach();
}
