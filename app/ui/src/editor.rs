//! The settings window: what each gesture does in each app, tuning, and accuracy tests.
use crate::engine::{CameraState, Changed, Engine, Mode, config_path};
use crate::hud::{demonstration, drawing, replay, seeing, state_color};
use crate::style::{INK, group, page_head};
use crate::update;
use gesture_core::demo;
use gesture_core::config::{Action, ClickFinger, Combo, Controls, Modifier, Tweak, Config, Gesture, Gestures, Motion, ScrollWith, Timing, DictateWith, Starter, STARTERS, new_app};
use gesture_core::controller::{State, capital, describe};
use gesture_core::custom::{Kind, Parts};
use gesture_core::keys;
use gesture_core::recognizer::Event;
use gesture_platform::{actions, apps, camera};
use gpui::{prelude::*, *};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::scroll::ScrollableElement;
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::switch::Switch;
use gpui_component::text::TextView;
use gpui_component::{ActiveTheme, Disableable, Root, Sizable};
use std::time::{Duration, Instant};

mod fitting;
mod tutorial;
#[derive(Clone, Copy, PartialEq)]

enum Tab { Gestures, Create, Controls, Tuning, Tutorial, Settings }

/// Whose gestures are being edited: every app, or one app by bundle ID.
#[derive(Clone, PartialEq)]
enum Scope { Everywhere, App(String) }

#[derive(Clone, Copy, PartialEq)]
enum Text { Link, Command, Typing, Steps }
impl Text {
    fn hint(self) -> &'static str {
        match self {
            Text::Link => "https://example.com",
            Text::Command => "A terminal command",
            Text::Typing => "Text to type",
            Text::Steps => "keys cmd+k; type general; keys return",
        }
    }
    fn action(self, text: &str) -> Result<Action, String> {
        let t = text.trim();
        if t.is_empty() { return Err("Type something first".into()) }
        Ok(match self {
            Text::Link => Action::OpenUrl(t.into()),
            Text::Command => Action::Run(t.into()),
            Text::Typing => Action::Type(text.into()),
            Text::Steps => return Action::parse_steps(t),
        })
    }
}

/// Something that can be set to an action: a gesture, or a combo by its place in the list.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Slot { Gesture(Gesture), Combo(usize), /** The gesture just recorded. */ Draft }

/// `KeysFor`: recording the dictation app's shortcut by pressing it.
enum Editing { None, Shortcut(Slot), KeysFor(Field), Text { slot: Slot, kind: Text, input: Entity<InputState>, error: Option<String>, _sub: Subscription } }

/// The dictation fields in Settings: which one, its hint, and where it's kept.
#[derive(Clone, Copy, PartialEq)]
enum Field { Name, Keys, CancelKeys, Start, Stop, Cancel }
impl Field {
    const ALL: [Field; 6] = [Field::Name, Field::Keys, Field::CancelKeys, Field::Start, Field::Stop, Field::Cancel];
    fn hint(self) -> &'static str {
        match self {
            Field::Name => "Its name, for messages (optional)",
            Field::Keys => "Such as alt+space, f5 or right option",
            Field::CancelKeys => "Such as escape; empty presses nothing",
            Field::Start => "Command that starts dictating",
            Field::Stop => "Command that stops and pastes",
            Field::Cancel => "Command that throws it away (optional)",
        }
    }
    fn get(self, c: &mut Config) -> &mut String {
        match self {
            Field::Name => &mut c.dictation.name, Field::Keys => &mut c.dictation.keys, Field::CancelKeys => &mut c.dictation.cancel_keys,
            Field::Start => &mut c.dictation.start, Field::Stop => &mut c.dictation.stop, Field::Cancel => &mut c.dictation.cancel,
        }
    }
    fn read(self, c: &Config) -> &str {
        match self {
            Field::Name => &c.dictation.name, Field::Keys => &c.dictation.keys, Field::CancelKeys => &c.dictation.cancel_keys,
            Field::Start => &c.dictation.start, Field::Stop => &c.dictation.stop, Field::Cancel => &c.dictation.cancel,
        }
    }
    fn is_keys(self) -> bool { matches!(self, Field::Keys | Field::CancelKeys) }
}

struct Tuner { label: &'static str, help: &'static str, unit: &'static str, get: fn(&Config) -> f32, state: Entity<SliderState> }

pub struct Editor {
    engine: Entity<Engine>,
    lesson: tutorial::Lesson,
    /// The Tutorial page is fitting gestures to you.
    fitting: bool,
    live: Entity<Live>,
    stage: Entity<tutorial::Stage>,
    tab: Tab,
    scope: Scope,
    editing: Editing,
    tuners: Vec<Tuner>,
    /// Dictation settings as typed, saved when you press Return or leave the box; and a typo's message.
    fields: Vec<(Field, Entity<InputState>)>,
    field_error: Option<String>,
    /// The gesture about to be made.
    name: Entity<InputState>,
    parts: Parts,
    kind: Kind,
    /// Showing the gestures for when the other hand holds the modifier.
    modified: bool,
    /// The gesture whose own settings are open, with its slider.
    details: Option<(Gesture, Option<Entity<SliderState>>, Option<Subscription>)>,
    _subs: Vec<Subscription>,
}

struct Window1(AnyWindowHandle);
impl Global for Window1 {}

type Change = (&'static str, &'static str, &'static str, f32, f32, f32, fn(&Config) -> f32, fn(&mut Config, f32));
const TUNERS: [Change; 11] = [
    ("Hold palm to turn on", "How long your raised hand has to stay straight up and still. Longer means fewer accidental starts.", "s", 0.2, 3.0, 0.05,
     |c| c.timing.wake_hold as f32, |c, v| c.timing.wake_hold = v as f64),
    ("Keep recording", "How long your finger can leave your chin before dictation stops.", "s", 0.2, 1.5, 0.05,
     |c| c.timing.chin_release as f32, |c, v| c.timing.chin_release = v as f64),
    ("Cursor speed", "", "", 100.0, 1200.0, 20.0, |c| c.motion.cursor_speed, |c, v| c.motion.cursor_speed = v),
    ("Cursor steadiness", "Higher is steadier but a little slower to follow.", "", 0.0, 1.0, 0.05,
     |c| c.controls.steadiness, |c, v| c.controls.steadiness = v),
    ("Turning distance", "How far the cursor goes when you turn your hand as far as is comfortable while pinching. A laptop's screen is about 1500 wide. Lower is finer.", " pt", 300.0, 5000.0, 100.0,
     |c| c.motion.turn_distance, |c, v| c.motion.turn_distance = v),
    ("Hold fingers", "How long to hold up fingers, both palms or one of your own gestures.", "s", 0.15, 1.5, 0.05,
     |c| c.timing.count_hold as f32, |c, v| c.timing.count_hold = v as f64),
    ("Hold thumbs up", "This sends things, so keep it fairly long.", "s", 0.3, 2.0, 0.05,
     |c| c.timing.thumb_hold as f32, |c, v| c.timing.thumb_hold = v as f64),
    ("Hold fist", "Discards what you dictated. After an open palm, turns gestures off.", "s", 0.15, 1.5, 0.05,
     |c| c.timing.fist_hold as f32, |c, v| c.timing.fist_hold = v as f64),
    ("Swipe distance", "Raise this if walking sets off swipes. Up and down need about two thirds of this.", " palms", 0.5, 2.5, 0.05,
     |c| c.motion.swipe_distance, |c, v| c.motion.swipe_distance = v),
    ("Ignore the return swipe", "Raise this if moving your hand back counts as a swipe.", "s", 0.2, 2.5, 0.1,
     |c| c.motion.swipe_cooldown as f32, |c, v| c.motion.swipe_cooldown = v as f64),
    ("Scroll speed", "", "", 300.0, 4000.0, 100.0, |c| c.motion.scroll_speed, |c, v| c.motion.scroll_speed = v),
];

fn keystroke_text(k: &Keystroke) -> String {
    let m = &k.modifiers;
    let mut s = String::new();
    for (on, name) in [(m.control, "ctrl+"), (m.alt, "alt+"), (m.shift, "shift+"), (m.platform, if cfg!(target_os = "macos") { "cmd+" } else { "super+" })] { if on { s += name } }
    s + &k.key
}

impl Editor {
    /// Opens the window, or brings it forward if it is already open.
    pub fn show(engine: Entity<Engine>, cx: &mut App) {
        if let Some(h) = cx.try_global::<Window1>().map(|w| w.0)
            && h.update(cx, |_, window, _| window.activate_window()).is_ok() { cx.activate(true); return }
        // GESTURE_CONTROL_SIZE, such as 1660x980, for looking at big windows during development.
        let (w, h) = std::env::var("GESTURE_CONTROL_SIZE").ok().and_then(|s| { let (w, h) = s.split_once('x')?; Some((w.parse().ok()?, h.parse().ok()?)) }).unwrap_or((1040.0, 700.0));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(w), px(h)), cx)),
            window_min_size: Some(size(px(860.0), px(520.0))),
            titlebar: Some(TitlebarOptions { title: Some("Gesture Control".into()), ..Default::default() }),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            crate::style::apply(window, cx);
            let editor = cx.new(|cx| Editor::new(engine, window, cx));
            cx.new(|cx| Root::new(editor, window, cx))
        });
        cx.spawn(async move |cx| match opened.await {
            Ok(h) => cx.update(|cx| { cx.set_global(Window1(h.into())); cx.activate(true) }),
            Err(e) => eprintln!("Couldn't open the settings window: {e}"),
        }).detach();
    }

    fn new(engine: Entity<Engine>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subs = vec![cx.subscribe(&engine, |me: &mut Editor, _, _: &Changed, cx| { me.check_lesson(cx); cx.notify() })];
        let config = engine.read(cx).ctl.config.clone();
        let mut tuners = vec![];
        for (label, help, unit, min, max, step, get, set) in TUNERS {
            let state = cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(get(&config)));
            // Saves on release, so dragging doesn't rewrite the file dozens of times.
            subs.push(cx.subscribe(&state, move |me: &mut Editor, _, e: &SliderEvent, cx| match e {
                SliderEvent::Release(v) => { let v = v.end(); me.engine.update(cx, |en, cx| en.edit(cx, |c| set(c, v))) }
                SliderEvent::Change(_) => cx.notify(),
            }));
            tuners.push(Tuner { label, help, unit, get, state });
        }
        subs.push(cx.observe_window_appearance(window, |_, window, cx| crate::style::apply(window, cx)));
        // Runs before any shortcut in this app, so even ⌘Q can be recorded.
        let me = cx.weak_entity();
        subs.push(cx.intercept_keystrokes(move |event, window, cx| {
            let _ = me.update(cx, |me, cx| match me.editing {
                Editing::Shortcut(slot) => { cx.stop_propagation(); me.record_shortcut(slot, &event.keystroke, cx) }
                Editing::KeysFor(f) => { cx.stop_propagation(); me.record_field_keys(f, &event.keystroke, window, cx) }
                _ => {}
            });
        }));
        let mut fields = vec![];
        for f in Field::ALL {
            let start = f.read(&config).to_string();
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(f.hint()).default_value(start));
            subs.push(cx.subscribe(&input, move |me: &mut Editor, input, e: &InputEvent, cx| if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                let text = input.read(cx).value().trim().to_string();
                if f.is_keys() && !text.is_empty() && let Err(e) = keys::valid(&text) { me.field_error = Some(e); cx.notify(); return }
                me.field_error = None;
                me.engine.update(cx, |en, cx| if f.read(&en.ctl.config) != text { en.edit(cx, |c| *f.get(c) = text) });
                cx.notify();
            }));
            fields.push((f, input));
        }
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name, such as Raised eyebrows"));
        subs.push(cx.subscribe(&name, |_, _, e: &InputEvent, cx| if matches!(e, InputEvent::Change) { cx.notify() }));
        // Notices when Accessibility access is given, which happens outside this app.
        let mut allowed = actions::can_press_keys();
        cx.spawn(async move |this, cx| while this.update(cx, |_, cx| {
            let now = actions::can_press_keys();
            if now != allowed { allowed = now; cx.notify() }
        }).is_ok() { cx.background_executor().timer(Duration::from_secs(1)).await }).detach();
        let live = cx.new(|cx| { cx.observe(&engine, |_, _, cx| cx.notify()).detach(); Live { engine: engine.clone() } });
        let stage = cx.new(|cx| tutorial::Stage::new(engine.clone(), window, cx));
        let scope = match actions::front_app() {
            Some(a) if config.app(&a.bundle_id).is_some() => Scope::App(a.bundle_id),
            _ => Scope::Everywhere,
        };
        let (tab, scope) = match std::env::var("GESTURE_CONTROL_PAGE").as_deref() {
            Ok("tuning") => (Tab::Tuning, scope),
            Ok("create") => (Tab::Create, scope),
            Ok("basics" | "controls") => (Tab::Controls, scope),
            Ok("settings") => (Tab::Settings, scope),
            Ok("tutorial" | "fit") => (Tab::Tutorial, Scope::Everywhere),
            Ok(id) => (Tab::Gestures, Scope::App(id.into())),
            Err(_) => (Tab::Gestures, scope),
        };
        // Opening the window partway through a recording, which an agent may have started, goes straight to it.
        let fitting = std::env::var("GESTURE_CONTROL_PAGE").is_ok_and(|p| p == "fit") || matches!(engine.read(cx).mode, Mode::Fit(_)) || engine.read(cx).fitted.is_some();
        let tab = if fitting { Tab::Tutorial } else { tab };
        if tab == Tab::Tutorial && !fitting {
            // GESTURE_CONTROL_STEP starts partway through, for checking a step during development.
            let step = std::env::var("GESTURE_CONTROL_STEP").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
            cx.spawn(async move |this, cx| { let _ = this.update(cx, |me: &mut Editor, cx| { me.open_tab(Tab::Tutorial, cx); if step > 0 { me.start_lesson(step, cx) } }); }).detach();
        }
        Editor { engine, lesson: tutorial::Lesson::default(), fitting, live, stage, tab, scope, editing: Editing::None, tuners, fields, field_error: None, name, parts: Parts::OneHand, kind: Kind::Hold, modified: false, details: None, _subs: subs }
    }

    // ---- changes ----
    fn record_shortcut(&mut self, slot: Slot, k: &Keystroke, cx: &mut Context<Self>) {
        let plain = !k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift && !k.modifiers.platform;
        if plain && k.key == "escape" { self.editing = Editing::None; cx.notify(); return }
        if let Ok(c) = keys::parse(&keystroke_text(k)) { self.set(slot, Some(Action::Keys(c.text())), cx) }
    }

    /// The dictation shortcut, pressed rather than typed. Escape cancels, except as the throw-away key.
    fn record_field_keys(&mut self, f: Field, k: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let plain = !k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift && !k.modifiers.platform;
        if plain && k.key == "escape" && f != Field::CancelKeys { self.editing = Editing::None; cx.notify(); return }
        let Ok(c) = keys::parse(&keystroke_text(k)) else { return };
        let text = c.text();
        self.editing = Editing::None;
        self.field_error = None;
        if let Some((_, input)) = self.fields.iter().find(|(x, _)| *x == f) { input.update(cx, |s, cx| s.set_value(text.clone(), window, cx)) }
        self.engine.update(cx, |e, cx| e.edit(cx, |c| *f.get(c) = text));
        cx.notify();
    }

    /// `None` removes the app's own setting, so the one for all apps applies.
    fn set(&mut self, slot: Slot, action: Option<Action>, cx: &mut Context<Self>) {
        let (scope, modified) = (self.scope.clone(), self.modified);
        self.editing = Editing::None;
        if slot == Slot::Draft {
            self.engine.update(cx, |e, cx| { if let Some(d) = e.draft.as_mut() { d.action = action } cx.emit(Changed) });
            return cx.notify();
        }
        self.engine.update(cx, |e, cx| e.edit(cx, |c| match slot {
            Slot::Draft => {}
            Slot::Gesture(g) => {
                let map = match &scope {
                    Scope::Everywhere => Some(if modified { &mut c.everywhere_modified } else { &mut c.everywhere }),
                    Scope::App(id) => c.apps.iter_mut().find(|a| a.bundle_id == *id).map(|a| if modified { &mut a.modified } else { &mut a.gestures }),
                };
                if let Some(m) = map { match action { Some(a) => { m.insert(g, a); } None => { m.remove(&g); } } }
            }
            Slot::Combo(i) => if let Some(x) = combos_mut(c, &scope).and_then(|l| l.get_mut(i)) { x.action = action.unwrap_or(Action::Nothing) },
        }));
        cx.notify();
    }
    fn current(&self, slot: Slot, cx: &App) -> Option<Action> {
        match slot {
            Slot::Gesture(g) => self.gestures(cx).get(&g).cloned(),
            Slot::Combo(i) => self.combos(cx).get(i).map(|c| c.action.clone()),
            Slot::Draft => self.engine.read(cx).draft.as_ref().and_then(|d| d.action.clone()),
        }
    }

    fn edit_text(&mut self, slot: Slot, kind: Text, window: &mut Window, cx: &mut Context<Self>) {
        let start = match (self.current(slot, cx), kind) {
            (Some(Action::OpenUrl(t)), Text::Link) | (Some(Action::Run(t)), Text::Command) | (Some(Action::Type(t)), Text::Typing) => t,
            (Some(a @ Action::Steps(_)), Text::Steps) => a.to_string(),
            _ => String::new(),
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(kind.hint()).default_value(start));
        input.update(cx, |i, cx| i.focus(window, cx));
        let sub = cx.subscribe(&input, |me, _, e: &InputEvent, cx| if matches!(e, InputEvent::PressEnter { .. }) { me.save_text(cx) });
        self.editing = Editing::Text { slot, kind, input, error: None, _sub: sub };
        cx.notify();
    }
    fn save_text(&mut self, cx: &mut Context<Self>) {
        let Editing::Text { slot, kind, input, error, .. } = &mut self.editing else { return };
        match kind.action(&input.read(cx).value()) {
            Ok(a) => { let s = *slot; self.set(s, Some(a), cx) }
            Err(e) => { *error = Some(e); cx.notify() }
        }
    }

    fn change_tweak(&mut self, g: Gesture, cx: &mut Context<Self>, change: impl FnOnce(&mut Tweak)) {
        self.engine.update(cx, |e, cx| e.edit(cx, |c| {
            let t = c.tweaks.entry(g).or_default();
            change(t);
            if *t == Tweak::default() { c.tweaks.remove(&g); }
        }));
    }
    fn change_controls(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Controls)) {
        self.engine.update(cx, |e, cx| e.edit(cx, |c| change(&mut c.controls)));
    }
    /// Opens or closes a gesture's own settings.
    fn toggle_details(&mut self, g: Gesture, cx: &mut Context<Self>) {
        if self.details.as_ref().is_some_and(|d| d.0 == g) { self.details = None; cx.notify(); return }
        let config = self.engine.read(cx).ctl.config.clone();
        let t = config.tweak(g);
        let custom = match g { Gesture::Custom(id) => config.custom(id).cloned(), _ => None };
        // Swipes: how far. Your own: how forgiving. Held gestures: how long.
        let slider = if g.is_swipe() {
            Some((0.5, 2.5, 0.05, t.distance.unwrap_or(config.motion.swipe_need(g))))
        } else if custom.is_some() {
            Some((0.6, 1.6, 0.05, t.leeway.unwrap_or(1.0)))
        } else if config.can_hold(g) {
            let usual = match g { Gesture::ThumbsUp | Gesture::ThumbsDown => config.timing.thumb_hold, Gesture::Chin => config.timing.chin_hold, _ => config.timing.count_hold };
            Some((0.1, 2.0, 0.05, t.hold.map_or(usual as f32, |h| h as f32)))
        } else { None };
        let (state, sub) = match slider {
            Some((min, max, step, value)) => {
                let state = cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(value));
                let sub = cx.subscribe(&state, move |me: &mut Editor, _, e: &SliderEvent, cx| match e {
                    SliderEvent::Release(v) => {
                        let v = v.end();
                        let is_custom = custom.is_some();
                        me.change_tweak(g, cx, |t| if g.is_swipe() { t.distance = Some(v) } else if is_custom { t.leeway = Some(v) } else { t.hold = Some(v as f64) });
                    }
                    SliderEvent::Change(_) => cx.notify(),
                });
                (Some(state), Some(sub))
            }
            None => (None, None),
        };
        self.details = Some((g, state, sub));
        cx.notify();
    }
    /// Record your own way of doing a built-in gesture.
    fn record_version(&mut self, g: Gesture, cx: &mut Context<Self>) {
        let (parts, kind) = match g {
            Gesture::Chin => (Parts::HandAndFace, Kind::Hold),
            Gesture::BothPalms => (Parts::TwoHands, Kind::Hold),
            g if g.is_swipe() => (Parts::OneHand, Kind::Move),
            _ => (Parts::OneHand, Kind::Hold),
        };
        let name = format!("Your {}", g.name());
        self.engine.update(cx, |e, cx| e.start_recorder(&name, parts, kind, Some(g), cx));
        self.tab = Tab::Create;
        cx.notify();
    }

    fn pick_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        (self.scope, self.editing, self.details) = (scope, Editing::None, None);
        if matches!(self.engine.read(cx).mode, Mode::TryOut(_)) { self.try_out(true, cx) }
        cx.notify();
    }
    fn try_out(&mut self, on: bool, cx: &mut Context<Self>) {
        let id = match &self.scope { Scope::App(id) => id.clone(), Scope::Everywhere => String::new() };
        self.engine.update(cx, |e, cx| e.set_mode(if on { Mode::TryOut(id) } else { Mode::Normal }, cx));
    }
    fn add_app(&mut self, name: String, bundle_id: String, cx: &mut Context<Self>) {
        let profile = new_app(&bundle_id, &name, None);
        let id = profile.bundle_id.clone();
        self.engine.update(cx, |e, cx| e.edit(cx, |c| if c.app(&bundle_id).is_none() { c.apps.push(profile) }));
        self.pick_scope(Scope::App(id), cx);
    }
    /// Puts a starter's gestures on an app, keeping any it sets that the starter doesn't.
    fn apply_starter(&mut self, id: String, s: &'static Starter, cx: &mut Context<Self>) {
        self.engine.update(cx, |e, cx| e.edit(cx, |c| if let Some(a) = c.apps.iter_mut().find(|a| a.bundle_id == id) { a.gestures.extend(s.gestures()) }));
        cx.notify();
    }
    fn remove_app(&mut self, id: &str, cx: &mut Context<Self>) {
        self.engine.update(cx, |e, cx| e.edit(cx, |c| c.apps.retain(|a| a.bundle_id != id)));
        self.pick_scope(Scope::Everywhere, cx);
    }

    fn gestures(&self, cx: &App) -> Gestures {
        let c = &self.engine.read(cx).ctl.config;
        let m = self.modified;
        match &self.scope {
            Scope::Everywhere => if m { c.everywhere_modified.clone() } else { c.everywhere.clone() },
            Scope::App(id) => c.app(id).map(|a| if m { a.modified.clone() } else { a.gestures.clone() }).unwrap_or_default(),
        }
    }
    fn combos(&self, cx: &App) -> Vec<Combo> {
        let c = &self.engine.read(cx).ctl.config;
        match &self.scope { Scope::Everywhere => c.combos.clone(), Scope::App(id) => c.app(id).map(|a| a.combos.clone()).unwrap_or_default() }
    }

    // ---- left side ----
    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (border, sidebar_bg, muted) = (t.border, t.sidebar, t.muted_foreground);
        let mut rows = vec![("All apps".to_string(), Scope::Everywhere)];
        rows.extend(self.engine.read(cx).ctl.config.apps.iter().map(|a| (a.name.clone(), Scope::App(a.bundle_id.clone()))));
        let me = cx.entity().downgrade();
        let label = |text: &'static str| div().px_2().pt_3().pb_1().text_sm().font_weight(FontWeight::MEDIUM).text_color(muted).child(text);
        div().flex().flex_col().flex_none().w(px(204.0)).h_full().px_3().pb_3().pt_1().gap_0p5().border_r_1().border_color(border).bg(sidebar_bg)
            .child(label("Gestures in"))
            .child(div().id("apps").flex().flex_col().gap_0p5().min_h_0().overflow_y_scroll()
                .children(rows.into_iter().enumerate().map(|(i, (name, scope))| {
                    // Adding a gesture is part of All apps.
                    let on = (self.tab == Tab::Gestures || self.tab == Tab::Create) && self.scope == scope;
                    side_item(("app", i), name, on, cx).on_click(cx.listener(move |me, _, _, cx| { me.open_tab(Tab::Gestures, cx); me.pick_scope(scope.clone(), cx) }))
                })))
            .child(Button::new("add-app").small().ghost().label("Add an app").dropdown_caret(true).w_full().text_color(muted).dropdown_menu(move |menu, window, cx| {
                let have: Vec<String> = me.upgrade().map(|m| m.read(cx).engine.read(cx).ctl.config.apps.iter()
                    .map(|a| a.bundle_id.to_lowercase()).collect()).unwrap_or_default();
                let pick = { let me = me.clone(); move |name: String, id: String| {
                    let me = me.clone();
                    PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| { let _ = me.update(cx, |me, cx| me.add_app(name.clone(), id.clone(), cx)); })
                }};
                let new = |id: &str| !have.contains(&id.to_lowercase());
                let mut menu = menu.label("Open now").max_h(px(460.0)).scrollable(true);
                for a in actions::running_apps().into_iter().filter(|a| new(&a.bundle_id)) { menu = menu.item(pick(a.name, a.bundle_id)) }
                let installed: Vec<_> = apps::installed_apps().into_iter().filter(|a| new(&a.bundle_id)).collect();
                let pick = pick.clone();
                menu.separator().submenu("Every installed app", window, cx, move |m, _, _| installed.iter()
                    .fold(m.max_h(px(460.0)).scrollable(true), |m, a| m.item(pick(a.name.clone(), a.bundle_id.clone()))))
            }))
            .child(label("Setup"))
            .child(self.tab_button("Tutorial", Tab::Tutorial, cx))
            .child(self.tab_button("Controls", Tab::Controls, cx))
            .child(self.tab_button("Tuning", Tab::Tuning, cx))
            .child(self.tab_button("Settings", Tab::Settings, cx))
            .child(div().flex_1())
            .child(div().id("file").px_2().py_1().text_sm().text_color(muted).cursor_pointer().hover(|d| d.text_color(cx.theme().foreground)).child("Show settings file").on_click(|_, _, _| {
                let path = config_path();
                let target = if path.exists() { path } else { path.parent().map(Into::into).unwrap_or_default() };
                actions::reveal(&target);
            }))
    }
    fn tab_button(&self, name: &'static str, tab: Tab, cx: &mut Context<Self>) -> impl IntoElement {
        side_item(name, name, self.tab == tab, cx).on_click(cx.listener(move |me, _, _, cx| me.open_tab(tab, cx)))
    }

    // ---- gestures ----
    fn gesture_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let app = match &self.scope { Scope::App(id) => self.engine.read(cx).ctl.config.app(id).cloned(), Scope::Everywhere => None };
        let (title, help) = match &app {
            Some(a) => (a.name.clone(), "Applies while this app is in front. Anything not set here uses All apps."),
            None => ("All apps".into(), "Applies in every app that doesn't set the gesture itself."),
        };
        let everywhere = app.is_none();
        let all = self.engine.read(cx).ctl.config.all_gestures();
        let kinds: [(&'static str, fn(Gesture) -> bool); 4] = [
            ("Dictation", |g| g == Gesture::Chin),
            ("Swipes", |g| g.is_swipe()),
            ("Hand shapes", |g| matches!(g, Gesture::One | Gesture::Two | Gesture::ThumbsUp | Gesture::ThumbsDown | Gesture::ThumbLeft | Gesture::RockOn | Gesture::BothPalms)),
            ("Yours", |g| matches!(g, Gesture::Custom(_))),
        ];
        let groups: Vec<AnyElement> = kinds.into_iter().filter_map(|(title, is)| {
            let rows: Vec<AnyElement> = all.iter().copied().filter(|g| is(*g)).map(|g| self.row(g, cx)).collect();
            (!rows.is_empty()).then(|| group(title, None, rows, border, muted).into_any_element())
        }).collect();
        let starters = app.clone().filter(|_| !self.modified).map(|a| {
            let me = cx.entity().downgrade();
            let empty = a.gestures.is_empty();
            let menu = Button::new("starter").small().map(|b| if empty { b.primary() } else { b.outline() }).label("Start from a set").dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for s in STARTERS {
                        let (me, id) = (me.clone(), a.bundle_id.clone());
                        menu = menu.item(PopupMenuItem::new(format!("{}: {}", s.name, s.about)).on_click(move |_, _, cx| { let _ = me.update(cx, |me, cx| me.apply_starter(id.clone(), s, cx)); }));
                    }
                    menu
                });
            div().flex().items_center().gap_3().p_3().rounded_lg().border_1().border_color(border)
                .child(div().flex_1().min_w_0().text_sm().text_color(muted).child(if empty {
                    "Nothing set for this app yet. Start from a set for its kind of app, or pick an action for any gesture below. \
                     Every action menu lists this app's own menu commands while it's open."
                } else { "Add a set's gestures to this app, or pick any of this app's menu commands from a gesture's action menu." }))
                .child(div().flex_none().child(menu))
        });
        let offer = (everywhere && !self.modified).then(|| self.dictation_offer(cx)).flatten();
        div().flex().flex_col().gap_6()
            .child(div().flex().items_start().gap_3()
                .child(page_head(title, help, muted).flex_1().min_w_0())
                .children(app.map(|a| Button::new("remove").small().ghost().label("Remove app")
                    .on_click(cx.listener(move |me, _, _, cx| me.remove_app(&a.bundle_id, cx))))))
            .children(offer)
            .children(starters)
            .children(self.modifier_switch(cx))
            .children(groups)
            .when(everywhere && !self.modified, |d| d.child(div().flex().child(Button::new("add-gesture").primary().label("Add new gesture")
                .on_click(cx.listener(|me, _, _, cx| me.open_tab(Tab::Create, cx))))))
            .when(!self.modified, |d| d.child(self.combo_list(cx)))
            .child(div().text_sm().text_color(muted).child(
                "Click a gesture's name for its own settings. Turning on and off, the cursor and the modifier hand are under Controls."))
            .into_any_element()
    }

    /// Asks once, and only until it's done or turned down, whether to set up a dictation app.
    /// The first page anyone sees: what the app needs and why, before the system asks.
    fn welcome(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let keys = if cfg!(target_os = "macos") {
            "To move the cursor, scroll and press shortcuts in other apps, macOS needs Gesture Control turned on under \
             Privacy & Security › Accessibility. The Allow button on the right opens that list."
        } else if cfg!(target_os = "windows") {
            "Windows lets Gesture Control press keys and move the cursor without asking, except in apps running as administrator."
        } else {
            "Pressing keys and moving the cursor need an X11 session. On Wayland, choose an X11 (Xorg) session when you log in."
        };
        let camera = if cfg!(target_os = "macos") {
            "Gesture Control watches your hands and face through the camera. Pictures are looked at on this computer and never saved \
             or sent anywhere. macOS asks next: choose Allow."
        } else {
            "Gesture Control watches your hands and face through the camera. Pictures are looked at on this computer and never saved \
             or sent anywhere. If the camera won't turn on, check that camera access is on in the system's privacy settings."
        };
        let step = |n: &'static str, title: &'static str, text: &'static str| div().flex().gap_3().p_4().rounded_lg().border_1().border_color(border)
            .child(div().flex_none().size(px(26.0)).rounded_full().bg(t.primary).text_color(t.primary_foreground).flex().items_center().justify_center().child(n))
            .child(div().flex_1().min_w_0().flex().flex_col().gap_1().child(div().font_weight(FontWeight::SEMIBOLD).child(title)).child(div().text_sm().text_color(muted).child(text)));
        div().flex().flex_col().gap_5()
            .child(crate::style::page_head("Welcome to Gesture Control", "Control your computer with your hands while you walk, cook or stand back from the screen.", muted))
            .child(step("1", "The camera", camera))
            .child(step("2", "Pressing keys", keys))
            .child(step("3", "The tutorial", "A few minutes of practice, on a screen only your hands can move. You can change what any gesture does as you go."))
            .child(div().flex().gap_2().child(Button::new("begin").primary().label("Turn on the camera and start the tutorial")
                .on_click(cx.listener(|me, _, _, cx| { me.engine.update(cx, |e, cx| e.begin(cx)); me.open_tab(Tab::Tutorial, cx) }))))
            .into_any_element()
    }

    fn dictation_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = &self.engine.read(cx).ctl.config;
        if c.dictation.is_set_up() || c.skip_dictation_setup { return None }
        let t = cx.theme();
        Some(div().flex().flex_col().gap_3().p_4().rounded_lg().border_1().border_color(t.primary).bg(t.primary.opacity(0.06))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Dictate without touching the keyboard?"))
            .child(div().text_sm().text_color(t.muted_foreground).child(
                "Put a finger on your chin and Gesture Control starts your dictation app; take it away and it stops and pastes. \
                 It works with any dictation app that has a keyboard shortcut or a command line. Optional, and you can set it up later in Settings."))
            .child(div().flex().gap_2()
                // Windows has dictation built in: Win+H starts voice typing and stops it.
                .when(cfg!(target_os = "windows"), |d| d.child(Button::new("dictation-windows").primary().small().label("Use Windows voice typing")
                    .on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.edit(cx, |c| {
                        c.dictation.with = gesture_core::config::DictateWith::Keys;
                        (c.dictation.keys, c.dictation.hold, c.dictation.name) = ("super+h".into(), false, "Windows voice typing".into());
                    }))))))
                .child(Button::new("dictation-yes").primary().small().label("Set up dictation").on_click(cx.listener(|me, _, _, cx| me.open_tab(Tab::Settings, cx))))
                .child(Button::new("dictation-no").ghost().small().label("Not now").on_click(cx.listener(|me, _, _, cx| {
                    me.engine.update(cx, |e, cx| e.edit(cx, |c| c.skip_dictation_setup = true))
                }))))
            .into_any_element())
    }

    fn modifier_switch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.engine.read(cx).ctl.config.controls.modifier;
        if m == Modifier::Off { return None }
        let tab = |id: &'static str, label: String, on: bool, cx: &mut Context<Self>| Button::new(id).small().label(label)
            .map(|b| if on == self.modified { b.primary() } else { b.outline() })
            .on_click(cx.listener(move |me, _, _, cx| { (me.modified, me.editing) = (on, Editing::None); cx.notify() }));
        Some(div().flex().gap_2()
            .child(tab("plain", "Usual".into(), false, cx))
            .child(tab("modified", format!("With {} in the other hand", m.name().to_lowercase()), true, cx))
            .into_any_element())
    }

    fn combo_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let combos = self.combos(cx);
        let config = self.engine.read(cx).ctl.config.clone();
        let locked = self.engine.read(cx).config_error.is_some();
        let me = cx.entity().downgrade();
        let scope = self.scope.clone();
        let picker = |id: (&'static str, usize), current: Gesture, i: usize, first: bool| {
            let (me, config, scope) = (me.clone(), config.clone(), scope.clone());
            Button::new(id).small().outline().label(capital(&config.gesture_name(current))).dropdown_caret(true).disabled(locked)
                .dropdown_menu(move |menu, _, _| config.all_gestures().into_iter().fold(menu.max_h(px(420.0)).scrollable(true), |m, g| {
                    let (me, scope) = (me.clone(), scope.clone());
                    m.item(PopupMenuItem::new(capital(&config.gesture_name(g))).on_click(move |_, _, cx| {
                        let scope = scope.clone();
                        let _ = me.update(cx, |me, cx| me.engine.update(cx, |e, cx| e.edit(cx, |c| {
                            if let Some(x) = combos_mut(c, &scope).and_then(|l| l.get_mut(i)) { if first { x.first = g } else { x.then = g } }
                        })));
                    }))
                }))
        };
        div().flex().flex_col().gap_2()
            .child(div().flex().items_center().gap_3()
                .child(div().flex_1().flex().flex_col().gap_0p5().px_1().child(div().font_weight(FontWeight::SEMIBOLD).child("Combos"))
                    .child(div().text_sm().text_color(muted).child("Two gestures in a row. The first waits a moment to see if the second follows.")))
                .child(Button::new("add-combo").small().outline().label("Add combo").disabled(locked).on_click(cx.listener(|me, _, _, cx| {
                    let scope = me.scope.clone();
                    me.engine.update(cx, |e, cx| e.edit(cx, |c| if let Some(l) = combos_mut(c, &scope) {
                        l.push(Combo { first: Gesture::Two, then: Gesture::SwipeRight, action: Action::Nothing })
                    }));
                }))))
            .when(!combos.is_empty(), |d| d.child(div().flex().flex_col().border_1().border_color(border).rounded_lg()
                .children(combos.iter().enumerate().map(|(i, c)| {
                    let control = self.action_control(Slot::Combo(i), Some(c.action.clone()).filter(|a| *a != Action::Nothing), None, false, cx);
                    div().flex().flex_wrap().items_center().gap_2().px_4().py_2().when(i > 0, |d| d.border_t_1().border_color(border))
                        .child(picker(("first", i), c.first, i, true)).child(div().text_sm().text_color(muted).child("then"))
                        .child(picker(("then", i), c.then, i, false)).child(div().flex_1()).child(control)
                        .child(Button::new(("remove-combo", i)).small().ghost().label("Remove").on_click(cx.listener(move |me, _, _, cx| {
                            let scope = me.scope.clone();
                            me.editing = Editing::None;
                            me.engine.update(cx, |e, cx| e.edit(cx, |c| if let Some(l) = combos_mut(c, &scope) && i < l.len() { l.remove(i); }));
                        })))
                }))))
            .into_any_element()
    }

    /// The button that shows and changes what a gesture or combo does, or the box being typed in.
    fn action_control(&self, slot: Slot, own: Option<Action>, inherited: Option<Action>, can_hold: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, danger) = (t.muted_foreground, t.danger);
        let text = match (&own, &inherited) {
            (Some(a), _) => capital(&describe(a)),
            (None, Some(a)) => format!("{} (All apps)", capital(&describe(a))),
            _ => "Not set".into(),
        };
        match &self.editing {
            Editing::Shortcut(x) if *x == slot => div().text_sm().child("Press a shortcut, or Esc to cancel").into_any_element(),
            Editing::Text { slot: x, input, error, .. } if *x == slot => div().flex().flex_col().gap_1().w(px(360.0))
                .child(div().flex().gap_2().child(div().flex_1().child(Input::new(input)))
                    .child(Button::new("save").primary().label("Save").on_click(cx.listener(|me, _, _, cx| me.save_text(cx))))
                    .child(Button::new("cancel").ghost().label("Cancel").on_click(cx.listener(|me, _, _, cx| { me.editing = Editing::None; cx.notify() }))))
                .children(error.clone().map(|e| div().text_sm().text_color(danger).child(e)))
                .into_any_element(),
            _ => {
                let me = cx.entity().downgrade();
                let engine = self.engine.read(cx);
                let inherit = match (&self.scope, slot) {
                    (_, Slot::Combo(_) | Slot::Draft) => None,
                    (Scope::App(_), _) => Some("Use the All apps setting"),
                    (Scope::Everywhere, _) => Some("Not set"),
                };
                let app = match (&self.scope, slot) { (Scope::App(id), Slot::Gesture(_) | Slot::Combo(_)) => Some(id.clone()), _ => None };
                let id = ElementId::Name(match slot { Slot::Gesture(g) => format!("action-{}", g.name()), Slot::Combo(i) => format!("combo-action-{i}"), Slot::Draft => "draft-action".into() }.into());
                Button::new(id).outline().label(text).dropdown_caret(true).min_w(px(240.0)).justify_between()
                    .when(own.is_none(), |b| b.text_color(muted))
                    .disabled(engine.config_error.is_some())
                    .dropdown_menu(move |menu, window, cx| action_menu(menu, me.clone(), slot, inherit, app.clone(), can_hold, window, cx))
                    .into_any_element()
            }
        }
    }

    fn row(&self, g: Gesture, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, flash) = (t.muted_foreground, t.primary.opacity(0.16));
        let engine = self.engine.read(cx);
        let config = &engine.ctl.config;
        let own = self.gestures(cx).get(&g).cloned();
        let shared = if self.modified { &config.everywhere_modified } else { &config.everywhere };
        let inherited = match &self.scope { Scope::App(_) if own.is_none() => shared.get(&g).cloned(), _ => None };
        let can_hold = config.can_hold(g);
        let seen = engine.last.is_some_and(|(e, at)| at.elapsed() < Duration::from_millis(1200) && e == Event::Do(g));
        let tweak = config.tweak(g);
        let control_use = if config.controls.turn_on == Some(g) { Some("Turns gestures on (see Controls)") }
            else if config.controls.cursor == Some(g) { Some("Moves the cursor (see Controls)") }
            else if config.controls.scroll_with.gesture() == Some(g) { Some("Scrolls (see Controls)") } else { None };
        let name = capital(&config.gesture_name(g));
        let note = if tweak.off { Some("Off") } else if config.version_of(g).is_some() { Some("Your version") } else { None };
        let control = match control_use {
            Some(u) => div().text_sm().text_color(muted).child(u).into_any_element(),
            None => self.action_control(Slot::Gesture(g), own, inherited, can_hold, cx),
        };
        let open = self.details.as_ref().is_some_and(|d| d.0 == g);
        div().flex().flex_col().when(seen, |d| d.bg(flash))
            .child(div().flex().items_center().justify_between().gap_4().pl_3().pr_2().py_1p5().min_h(px(46.0))
                .child(div().id(ElementId::Name(format!("name-{}", g.name()).into())).flex_1().min_w_0().flex().items_center().gap_2().cursor_pointer()
                    .child(div().w(px(12.0)).text_sm().text_color(muted).child(if open { "▾" } else { "▸" }))
                    .child(div().when(tweak.off, |d| d.text_color(muted)).child(name))
                    .children(note.map(|n| div().text_size(px(11.5)).px_1p5().rounded_sm().text_color(muted).border_1().border_color(muted.opacity(0.4)).child(n)))
                    .on_click(cx.listener(move |me, _, _, cx| me.toggle_details(g, cx))))
                .child(control))
            .when(open, |d| d.child(self.details_panel(g, cx)))
            .into_any_element()
    }

    /// A gesture's own settings.
    fn details_panel(&self, g: Gesture, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, bg) = (t.muted_foreground, t.secondary);
        let engine = self.engine.read(cx);
        let config = &engine.ctl.config;
        let tweak = config.tweak(g);
        let builtin = !matches!(g, Gesture::Custom(_));
        let version = config.version_of(g).cloned();
        let ready = engine.camera == CameraState::On && engine.config_error.is_none();
        let slider = self.details.as_ref().and_then(|d| d.1.clone());
        let (label, unit) = if g.is_swipe() { ("How far", " palms") } else if builtin { ("Hold for", "s") } else { ("How forgiving", "×") };
        let line = |title: &'static str, help: &'static str| div().flex().items_center().gap_4()
            .child(div().flex_1().min_w_0().flex().flex_col().child(div().child(title)).child(div().text_sm().text_color(muted).child(help)));
        let mine = match g { Gesture::Custom(id) => config.custom.iter().find(|c| c.id == id).cloned(), _ => None };
        let accent = t.primary;
        div().flex().flex_col().gap_4().mx_3().mb_3().p_4().rounded_md().bg(bg)
            .child(demonstration(move |t| demo::gesture(g, mine.as_ref(), t), accent, 110.0))
            .child(line("Recognize it", "Off means this gesture never fires.")
                .child(Switch::new("on").checked(!tweak.off).on_click(cx.listener(move |me, on: &bool, _, cx| { let on = *on; me.change_tweak(g, cx, |t| t.off = !on) }))))
            .children(slider.map(|state| {
                let v = state.read(cx).value().end();
                line(label, if g.is_swipe() { "Shorter swipes are easier, but walking may set them off." } else if builtin { "Longer means fewer accidents." } else { "Higher matches looser versions of it, and more accidents." })
                    .child(div().w(px(160.0)).child(Slider::new(&state)))
                    .child(div().w(px(70.0)).text_right().text_sm().child(format!("{v:.2}{unit}")))
                    .child(Button::new("reset-tweak").xsmall().ghost().label("Reset").on_click(cx.listener(move |me, _, _, cx| {
                        me.change_tweak(g, cx, |t| (t.hold, t.distance, t.leeway) = (None, None, None));
                        me.details = None;
                        me.toggle_details(g, cx);
                    })))
            }))
            .when(!builtin, |d| d.child(div().flex().child(Button::new("delete-gesture").small().ghost().label("Delete this gesture")
                .on_click(cx.listener(move |me, _, _, cx| if let Gesture::Custom(id) = g {
                    me.details = None;
                    me.engine.update(cx, |e, cx| e.edit(cx, |c| c.remove_custom(id)));
                })))))
            .when(builtin, |d| d.child(match version {
                None => line("Record my version", "Do it your way five times. Then your way works too.")
                    .child(Button::new("record-version").small().outline().label("Record").disabled(!ready)
                        .on_click(cx.listener(move |me, _, _, cx| me.record_version(g, cx)))).into_any_element(),
                Some(v) => div().flex().flex_col().gap_2()
                    .child(line("Only my version", "Off means both your way and the usual way work.")
                        .child(Switch::new("only-mine").checked(tweak.only_mine).on_click(cx.listener(move |me, on: &bool, _, cx| { let on = *on; me.change_tweak(g, cx, |t| t.only_mine = on) }))))
                    .child(div().flex().gap_2()
                        .child(Button::new("record-again").small().outline().label("Record it again").disabled(!ready)
                            .on_click(cx.listener(move |me, _, _, cx| me.record_version(g, cx))))
                        .child(Button::new("forget").small().ghost().label("Forget my version")
                            .on_click(cx.listener(move |me, _, _, cx| { let id = v.id; me.engine.update(cx, |e, cx| e.edit(cx, |c| c.remove_custom(id))) }))))
                    .into_any_element(),
            }))
            .into_any_element()
    }

    // ---- basics ----
    fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let config = self.engine.read(cx).ctl.config.clone();
        let c = config.controls.clone();
        let locked = self.engine.read(cx).config_error.is_some();
        let me = cx.entity().downgrade();
        let name = |g: Option<Gesture>, none: &str| g.map_or(none.to_string(), |g| capital(&config.gesture_name(g)));
        let choices = |cursor: bool| -> Vec<Option<Gesture>> {
            let mut v: Vec<Option<Gesture>> = vec![None];
            let builtin: &[Gesture] = if cursor { &[Gesture::One, Gesture::Two, Gesture::ThumbsUp, Gesture::ThumbsDown] }
                else { &[Gesture::One, Gesture::Two, Gesture::ThumbsUp, Gesture::ThumbsDown, Gesture::ThumbLeft, Gesture::RockOn, Gesture::BothPalms] };
            v.extend(builtin.iter().map(|g| Some(*g)));
            v.extend(config.custom.iter().filter(|x| x.replaces.is_none() && (!cursor || (x.kind == Kind::Hold && x.parts == Parts::OneHand)))
                .map(|x| Some(Gesture::Custom(x.id))));
            v
        };
        let picker = |id: &'static str, current: Option<Gesture>, none: &'static str, cursor: bool| {
            let (me, list) = (me.clone(), choices(cursor));
            let names: Vec<String> = list.iter().map(|g| name(*g, none)).collect();
            Button::new(id).small().outline().dropdown_caret(true).label(name(current, none)).disabled(locked)
                .dropdown_menu(move |menu, _, _| list.iter().zip(&names).fold(menu, |m, (g, n)| {
                    let (me, g) = (me.clone(), *g);
                    m.item(PopupMenuItem::new(n.clone()).on_click(move |_, _, cx| {
                        let _ = me.update(cx, |me, cx| me.change_controls(cx, |c| if cursor { c.cursor = g } else { c.turn_on = g }));
                    }))
                }))
        };
        let row = |title: &'static str, help: &'static str| switch_row(title, help, border, muted, false);
        let toggle = |id: &'static str, on: bool, change: fn(&mut Controls, bool), cx: &mut Context<Self>|
            Switch::new(id).checked(on).disabled(locked).on_click(cx.listener(move |me, on: &bool, _, cx| { let on = *on; me.change_controls(cx, |c| change(c, on)) }));
        div().flex().flex_col().gap_6()
            .child(page_head("Controls", "Turning gestures on and off, the cursor, clicking and scrolling. A gesture used for one of these does nothing else.", muted))
            .child({
                let accent = t.primary;
                let mut shows = vec![];
                if c.turn_on.is_none() { shows.push(demo::Basic::TurnOn) }
                if c.curl_off { shows.push(demo::Basic::TurnOff) }
                if c.cursor.is_none() {
                    shows.push(demo::Basic::Cursor);
                    if c.turn_cursor { shows.push(demo::Basic::Turn) }
                    if config.click_finger != ClickFinger::Off { shows.push(demo::Basic::Click(config.click_finger)) }
                    if c.right_click { shows.push(demo::Basic::RightClick) }
                    if c.two_hands { shows.push(demo::Basic::TwoHands) }
                }
                if c.scroll_with != ScrollWith::Off { shows.push(demo::Basic::Scroll(c.scroll_with)) }
                div().grid().grid_cols(2).gap_3().children(shows.into_iter().map(move |b| demonstration(move |t| demo::basic(b, t), accent, 84.0)))
            })
            .child(group("Turning on and off", None, vec![
                row("Turn on", "Held for a moment while gestures are off.").child(picker("turn-on", c.turn_on, "Raised hand, held still", false)).into_any_element(),
                row("Turn off by curling", "Show an open palm, then curl it into a fist. Any gesture can also be set to \"Turn off\".")
                    .child(toggle("curl", c.curl_off, |c, on| c.curl_off = on, cx)).into_any_element(),
            ], border, muted))
            .child(group("Cursor and clicks", None, vec![
                row("Cursor", "Hold this shape and move your hand.").child(picker("cursor", c.cursor, "Pinch", true)).into_any_element(),
                choice_row("Click while pinching", "While holding the cursor, touch your pinky to the pinch, or flick a finger, to click. The cursor waits meanwhile.", border, muted)
                    .child(div().flex().flex_wrap().gap_1().children(ClickFinger::ALL.into_iter().enumerate().map(|(i, f)| Button::new(("finger", i)).small().label(f.name())
                        .map(|b| if f == config.click_finger { b.primary() } else { b.outline() }).disabled(locked)
                        .on_click(cx.listener(move |me, _, _, cx| me.engine.update(cx, |e, cx| e.edit(cx, |c| c.click_finger = f))))))).into_any_element(),
                row("Right click", "While holding the cursor, touch your middle finger to the pinch.").child(toggle("right", c.right_click, |c, on| c.right_click = on, cx)).into_any_element(),
                row("Both hands drag and zoom", "The cursor shape with both hands: move them together to drag, apart to zoom.").child(toggle("two", c.two_hands, |c, on| c.two_hands = on, cx)).into_any_element(),
                choice_row("Scroll", c.scroll_with.how(), border, muted)
                    .child(div().flex().flex_wrap().gap_1().children(ScrollWith::ALL.into_iter().enumerate().map(|(i, s)| Button::new(("scroll", i)).small().label(s.name())
                        .map(|b| if s == c.scroll_with { b.primary() } else { b.outline() }).disabled(locked)
                        .on_click(cx.listener(move |me, _, _, cx| me.change_controls(cx, |c| c.scroll_with = s)))))).into_any_element(),
                row("Turn to move further", "While holding the cursor, turn your hand to the right or left, as if around a pole standing up through it, and the cursor goes that way by as much as you turn. Hold still and it stays, turn back and it comes back. How far is under Tuning.")
                    .child(toggle("turn", c.turn_cursor, |c, on| c.turn_cursor = on, cx)).into_any_element(),
                row("Steady while walking", "Senses the rhythm of your steps and moves the cursor with your hand relative to your head. Standing still, moving your head moves nothing. Steadiness itself is under Tuning.")
                    .child(toggle("steady", c.steady_walk, |c, on| c.steady_walk = on, cx)).into_any_element(),
            ], border, muted))
            .child(group("Modifier hand", None, vec![
                row("Second set", "Hold this with your other hand to switch your gestures to a second set, chosen under each app.")
                    .child(div().flex().gap_1().children(Modifier::ALL.into_iter().enumerate().map(|(i, m)| Button::new(("modifier", i)).small().label(m.name())
                        .map(|b| if m == c.modifier { b.primary() } else { b.outline() }).disabled(locked)
                        .on_click(cx.listener(move |me, _, _, cx| { if m == Modifier::Off { me.modified = false } me.change_controls(cx, |c| c.modifier = m) }))))).into_any_element(),
            ], border, muted))
            .into_any_element()
    }

    // ---- settings ----
    fn settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let config = self.engine.read(cx).ctl.config.clone();
        let locked = self.engine.read(cx).config_error.is_some();
        let row = |title: &'static str, help: &'static str| switch_row(title, help, border, muted, false);
        let toggle = |id: &'static str, on: bool, change: fn(&mut Config, bool), cx: &mut Context<Self>|
            Switch::new(id).checked(on).disabled(locked).on_click(cx.listener(move |me, on: &bool, _, cx| { let on = *on; me.engine.update(cx, |e, cx| e.edit(cx, |c| change(c, on))) }));
        div().flex().flex_col().gap_6()
            .child(page_head("Settings", "How Gesture Control shows itself, dictates, listens and updates.", muted))
            .child({
                let updater = cx.global::<update::Shared>().0.clone();
                let u = updater.read(cx);
                let (line, busy) = (u.line(), u.working() || matches!(u.state, update::State::Checking));
                group("Updates", None, vec![
                    div().flex().items_center().gap_4().px_4().py_3()
                        .child(div().flex_1().min_w_0().flex().flex_col().gap_0p5().child(format!("Version {}", update::current())).child(div().text_sm().text_color(muted).child(line)))
                        .child(Button::new("check-updates").small().outline().label("Check for updates").disabled(busy)
                            .on_click(move |_, _, cx| updater.update(cx, |u, cx| u.check(true, cx)))).into_any_element(),
                    row("Check automatically", "About once a day, this looks at the list of releases on GitHub. Like opening any web page, that shows GitHub your internet address; nothing else about you is sent.")
                        .child(toggle("auto-updates", config.check_updates, |c, on| c.check_updates = on, cx)).into_any_element(),
                ], border, muted)
            })
            .child(group("On screen", None, vec![
                row("Show the floating panel", "The panel in the top corner of the screen. Hidden, it still appears while you show every gesture (both palms, at first).")
                    .child(toggle("panel", config.show_panel, |c, on| c.show_panel = on, cx)).into_any_element(),
                row("Coach me", "Tips in the panel when a gesture nearly works, such as a swipe that stopped short.")
                    .child(toggle("coach", config.coach, |c, on| c.coach = on, cx)).into_any_element(),
                row("Draw my face", "Shows the lines of your face next to your hands. Off, face gestures such as a finger on your chin still work.")
                    .child(toggle("face", config.show_face, |c, on| c.show_face = on, cx)).into_any_element(),
            ], border, muted))
            .child({
                let d = config.dictation.clone();
                let field = |f: Field| self.fields.iter().find(|(x, _)| *x == f).map(|(_, i)| Input::new(i).small().disabled(locked)).unwrap();
                let labelled = |label: &'static str, f: Field| div().flex().items_center().gap_3().px_4().py_2()
                    .child(div().w(px(110.0)).flex_none().text_sm().text_color(muted).child(label)).child(div().flex_1().child(field(f))).into_any_element();
                let mut rows = vec![choice_row("Dictate with", d.with.how(), border, muted)
                    .child(div().flex().flex_wrap().gap_1().children(DictateWith::ALL.into_iter().enumerate().map(|(i, w)| Button::new(("dictate", i)).small().label(w.name())
                        .map(|b| if w == d.with { b.primary() } else { b.outline() }).disabled(locked)
                        .on_click(cx.listener(move |me, _, _, cx| me.engine.update(cx, |e, cx| e.edit(cx, |c| c.dictation.with = w))))))).into_any_element()];
                let recordable = |label: &'static str, f: Field, cx: &mut Context<Self>| {
                    let listening = matches!(self.editing, Editing::KeysFor(x) if x == f);
                    div().flex().items_center().gap_3().px_4().py_2()
                        .child(div().w(px(110.0)).flex_none().text_sm().text_color(muted).child(label))
                        .child(div().flex_1().child(if listening { div().text_sm().child("Press the shortcut now...").into_any_element() } else { field(f).into_any_element() }))
                        .child(Button::new(("record-keys", f as usize)).small().outline().label(if listening { "Cancel" } else { "Press keys" }).disabled(locked)
                            .on_click(cx.listener(move |me, _, window, cx| {
                                me.editing = if listening { Editing::None } else { Editing::KeysFor(f) };
                                window.blur(cx);
                                cx.notify();
                            })))
                        .into_any_element()
                };
                rows.push(labelled("App", Field::Name));
                match d.with {
                    DictateWith::Keys => {
                        rows.push(recordable("Shortcut", Field::Keys, cx));
                        rows.push(row("Hold it down while dictating", "For apps that listen while the key is held (push to talk). Off presses it once to start and again to stop.")
                            .child(toggle("hold", d.hold, |c, on| c.dictation.hold = on, cx)).into_any_element());
                        rows.push(recordable("Throw away with", Field::CancelKeys, cx));
                        rows.push(div().px_4().pb_2().text_xs().text_color(muted).child(
                            "A key held on its own, such as right option or fn, can't be pressed in here: type its name instead.").into_any_element());
                    }
                    DictateWith::Commands => for (label, f) in [("Start", Field::Start), ("Stop and paste", Field::Stop), ("Throw away", Field::Cancel)] { rows.push(labelled(label, f)) },
                }
                if let Some(e) = &self.field_error { rows.push(div().px_4().pb_2().text_sm().text_color(cx.theme().warning).child(format!("Not saved: {e}")).into_any_element()) }
                group("Dictation", Some("Optional. A finger on your chin starts your dictation app, and taking it away stops it so it pastes. Thumbs up then presses Return."), rows, border, muted)
            })
            .child(group("Listening", None, vec![
                row("Pause when I look away", "Ignores gestures while your head is turned.")
                    .child(toggle("away", config.pause_when_away, |c, on| c.pause_when_away = on, cx)).into_any_element(),
            ], border, muted))
            .child({
                let command = crate::mcp::command();
                let copy = command.clone();
                group("Agents", Some("Claude and other agents can change any setting here, record and trim gestures, and watch what's recognized, through an MCP server."), vec![
                    row("Let agents control Gesture Control", "Off, agents can still connect, but every request is refused.")
                        .child(toggle("agents", config.agents, |c, on| c.agents = on, cx)).into_any_element(),
                    div().flex().flex_col().gap_2().px_4().py_3()
                        .child(div().text_sm().child("To add it to Claude Code, run this in a terminal. Other agents: run the same program with --mcp."))
                        .child(div().flex().items_center().gap_2()
                            .child(div().flex_1().min_w_0().text_xs().font_family("Menlo").p_2().rounded_md().border_1().border_color(border).child(command))
                            .child(Button::new("copy-mcp").small().outline().label("Copy").on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone())))))
                        .into_any_element(),
                ], border, muted)
            })
            .into_any_element()
    }

    // ---- your own ----
    fn create(&self, cx: &mut Context<Self>) -> AnyElement {
        let draft_control = self.engine.read(cx).draft.as_ref().filter(|d| d.custom.replaces.is_none())
            .map(|d| (d.action.clone(), d.custom.kind == Kind::Hold));
        let draft_control = draft_control.map(|(a, hold)| self.action_control(Slot::Draft, a, None, hold, cx));
        let t = cx.theme();
        let (muted, border, warn) = (t.muted_foreground, t.border, t.warning);
        let engine = self.engine.read(cx);
        let ready = engine.camera == CameraState::On && engine.config_error.is_none();
        let recording = match &engine.mode { Mode::Create(r) => Some(r.count()), _ => None };
        let card = || div().flex().flex_col().gap_3().p_4().border_1().border_color(border).rounded_lg();
        let name = self.name.read(cx).value().trim().to_string();
        let top = if let Some(d) = &engine.draft {
            let accent = t.primary;
            let (c, notes) = (&d.custom, &d.notes);
            let tries: Vec<_> = d.recorder.tries().iter().map(|t| (std::rc::Rc::new(t.clip.clone()), t.kept)).collect();
            let (meter, matches) = (d.meter, d.matches);
            let section = |title: &'static str, help: &'static str| div().flex().flex_col().gap_1()
                .child(div().font_weight(FontWeight::MEDIUM).child(title)).child(div().text_sm().text_color(muted).child(help));
            card().gap_4().child(div().text_size(px(16.0)).font_weight(FontWeight::SEMIBOLD).child(format!("\"{}\" is recorded", c.name)))
                .children(notes.iter().map(|n| div().text_sm().text_color(warn).child(n.clone())))
                // 1. Your tries, played back.
                .child(section("Your tries", "The bright part is what's kept. Redo any that look wrong."))
                .child(div().flex().gap_2().children(tries.into_iter().enumerate().map(|(i, (clip, kept))| div().flex().flex_col().gap_1()
                    .child(div().w(px(150.0)).h(px(96.0)).rounded_md().overflow_hidden().bg(rgb(INK)).child(replay(clip, kept, accent)))
                    .child(Button::new(("redo", i)).xsmall().outline().label(format!("Redo try {}", i + 1)).disabled(!ready)
                        .on_click(cx.listener(move |me, _, _, cx| me.engine.update(cx, |e, cx| e.redo_try(i, cx))))))))
                // 2. Try it out.
                .child(section("Try it now", "Do it in front of the camera. The bar fills as you get close; past the line it counts."))
                .child(div().flex().items_center().gap_3()
                    .child(div().relative().flex_1().h(px(10.0)).rounded_full().bg(t.switch).overflow_hidden()
                        .child(div().absolute().left_0().top_0().h_full().w(relative(meter)).bg(if meter >= 0.5 { accent } else { accent.opacity(0.45) }))
                        .child(div().absolute().left(relative(0.5)).top_0().h_full().w(px(2.0)).bg(t.foreground)))
                    .child(div().w(px(110.0)).text_sm().child(format!("Matched {matches} time{}", if matches == 1 { "" } else { "s" }))))
                // 3. What it does.
                .children(draft_control.map(|control| div().flex().items_center().gap_3()
                    .child(section("What it does", "In all apps. You can change it per app later."))
                    .child(control)))
                .child(div().flex().gap_2()
                    .child(Button::new("keep").primary().label("Keep it").on_click(cx.listener(|me, _, window, cx| {
                        me.engine.update(cx, |e, cx| e.keep_draft(cx));
                        me.name.update(cx, |n, cx| n.set_value("", window, cx));
                        me.tab = Tab::Gestures;
                        me.pick_scope(Scope::Everywhere, cx);
                    })))
                    .child(Button::new("again").outline().label("Record all again").disabled(!ready).on_click(cx.listener(|me, _, _, cx| me.start_recorder(cx))))
                    .child(Button::new("drop").ghost().label("Discard").on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| { e.draft = None; cx.emit(Changed) })))))
        } else if let Some(n) = recording {
            card().child(div().font_weight(FontWeight::MEDIUM).child("Follow the prompts in the floating panel"))
                .child(div().text_sm().text_color(muted).child(format!("{n} of {} recorded", gesture_core::custom::TRIES)))
                .child(div().flex().child(Button::new("stop-recorder").outline().label("Cancel")
                    .on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.set_mode(Mode::Normal, cx))))))
        } else {
            let kinds = [(Kind::Hold, "Hold still"), (Kind::Move, "Movement")];
            card().child(Input::new(&self.name))
                .child(div().flex().flex_wrap().items_center().gap_2().child(div().w(px(50.0)).text_sm().text_color(muted).child("Uses"))
                    .children(Parts::ALL.into_iter().enumerate().map(|(i, p)| Button::new(("parts", i)).small().label(p.name())
                        .map(|b| if p == self.parts { b.primary() } else { b.outline() })
                        .on_click(cx.listener(move |me, _, _, cx| { me.parts = p; cx.notify() })))))
                .child(div().flex().flex_wrap().items_center().gap_2().child(div().w(px(50.0)).text_sm().text_color(muted).child("Type"))
                    .children(kinds.into_iter().enumerate().map(|(i, (k, label))| Button::new(("kind", i)).small().label(label)
                        .map(|b| if k == self.kind { b.primary() } else { b.outline() })
                        .on_click(cx.listener(move |me, _, _, cx| { me.kind = k; cx.notify() })))))
                .child(div().text_sm().text_color(muted).child(match (self.parts, self.kind) {
                    (Parts::Face, Kind::Hold) => "An expression you hold briefly. Big ones work best, such as raised eyebrows or an open mouth.",
                    (Parts::Face, Kind::Move) => "A head movement, such as a nod or a shake.",
                    (_, Kind::Hold) => "A shape you hold for about half a second.",
                    (_, Kind::Move) => "A movement that takes up to two seconds, such as drawing a circle.",
                }))
                .child(div().flex().items_center().gap_3()
                    .child(Button::new("record").primary().label(format!("Record it {} times", gesture_core::custom::TRIES)).disabled(!ready || name.is_empty())
                        .on_click(cx.listener(|me, _, _, cx| me.start_recorder(cx))))
                    .when(!ready, |d| d.child(div().text_sm().text_color(muted).child("Turn on the camera first."))))
        };
        div().flex().flex_col().gap_6()
            .child(div().flex().child(Button::new("back").small().ghost().label("‹ All apps").on_click(cx.listener(|me, _, _, cx| { me.open_tab(Tab::Gestures, cx); me.pick_scope(Scope::Everywhere, cx) }))))
            .child(page_head("Add a gesture", "Show the camera a gesture three times, then choose what it does.", muted))
            .child(top)
            .into_any_element()
    }
    fn start_recorder(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        let (parts, kind) = (self.parts, self.kind);
        if !name.is_empty() { self.engine.update(cx, |e, cx| e.start_recorder(&name, parts, kind, None, cx)) }
    }

    // ---- tuning ----
    fn tuning(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let config = &self.engine.read(cx).ctl.config;
        let same = config.timing == Timing::default() && config.motion == Motion::default();
        div().flex().flex_col().gap_6()
            .child(div().flex().items_start().gap_3()
                .child(page_head("Tuning", "Distances are in palm lengths, so they don't depend on how far away you stand.", muted).flex_1().min_w_0())
                .child(Button::new("reset").small().ghost().label("Reset to defaults").disabled(same)
                    .on_click(cx.listener(|me, _, window, cx| {
                        me.engine.update(cx, |e, cx| e.edit(cx, |c| (c.timing, c.motion) = (Timing::default(), Motion::default())));
                        let c = me.engine.read(cx).ctl.config.clone();
                        for t in &me.tuners { let v = (t.get)(&c); t.state.update(cx, |s, cx| s.set_value(v, window, cx)) }
                    }))))
            .child(self.fitted_box(cx))
            .child(group("Timing and distance", None, self.tuners.iter().map(|t| {
                    let v = t.state.read(cx).value().end();
                    let shown = if v >= 100.0 { format!("{v:.0}{}", t.unit) } else { format!("{v:.2}{}", t.unit) };
                    div().flex().items_center().gap_4().px_4().py_2p5()
                        .child(div().flex_1().min_w_0().flex().flex_col().child(t.label)
                            .when(!t.help.is_empty(), |d| d.child(div().text_sm().text_color(muted).child(t.help))))
                        .child(div().w(px(180.0)).child(Slider::new(&t.state)))
                        .child(div().w(px(80.0)).text_right().text_sm().child(shown)).into_any_element()
                }).collect(), border, muted))
            .child(self.samples(cx))
            .into_any_element()
    }

    /// Saves tracked points for study, for a gesture that keeps getting missed.
    fn samples(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let engine = self.engine.read(cx);
        let ready = engine.camera == CameraState::On;
        let (capturing, saved) = (engine.capturing(), engine.last_capture.clone());
        let body = div().flex().items_center().gap_2().px_4().py_3()
                .child(match capturing {
                    Some(left) => Button::new("capture-stop").danger().label(format!("Stop ({left:.0}s left)"))
                        .on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.stop_capture(cx)))),
                    None => Button::new("capture").outline().label("Record 30 seconds").disabled(!ready)
                        .on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.start_capture("samples", crate::engine::CAPTURE_SECONDS, cx)))),
                })
                .children(saved.filter(|_| capturing.is_none()).map(|path| {
                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    div().flex().items_center().gap_2().child(div().text_sm().child(format!("Saved {name}")))
                        .child(Button::new("capture-show").small().ghost().label(if cfg!(target_os = "macos") { "Show in Finder" } else { "Show file" }).on_click(move |_, _, _| {
                            actions::reveal(&path);
                        }))
                }));
        group("Record samples", Some("For a gesture that keeps getting missed: start this, then do it your natural way several times for 30 seconds. \
            Only the tracked points are saved, never video."), vec![body.into_any_element()], border, muted).into_any_element()
    }

    // ---- right side ----
    fn status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let engine = self.engine.read(cx);
        let on = !matches!(engine.camera, CameraState::Off | CameraState::Problem(_));
        let denied = matches!(&engine.camera, CameraState::Problem(p) if p == "No camera access");
        let trying = matches!(engine.mode, Mode::TryOut(_));
        let chosen = engine.ctl.config.camera.clone();
        let me = cx.entity().downgrade();
        let setting = |title: &'static str, help: &'static str, switch: Switch| div().flex().items_start().gap_3()
            .child(div().flex_1().min_w_0().flex().flex_col().child(title).child(div().text_sm().text_color(muted).child(help))).child(switch);
        div().id("status").flex().flex_col().flex_none().w(px(264.0)).h_full().p_4().gap_5().border_l_1().border_color(border).bg(cx.theme().sidebar).overflow_y_scroll()
            .child(self.live.clone())
            .when(!actions::can_press_keys(), |d| d.child(div().flex().flex_col().gap_2().p_3().rounded_lg().border_1().border_color(border)
                .when(cfg!(target_os = "macos"), |d| d
                    .child(div().text_sm().child("The cursor, scrolling and shortcuts need Accessibility access. Allow opens the list: turn on Gesture Control there."))
                    .child(Button::new("allow-keys").small().primary().label("Allow").on_click(|_, _, _| actions::ask_for_keys())))
                .when(cfg!(not(target_os = "macos")), |d| d
                    .child(div().text_sm().child("The cursor, scrolling and shortcuts need an X11 session. Wayland doesn't let one app press keys in another, so choose an X11 (Xorg) session when you log in.")))))
            .child(setting("Camera", "Pictures stay on this computer and are never saved.", Switch::new("camera").checked(on)
                .on_click(cx.listener(|me, on: &bool, _, cx| { let on = *on; me.engine.update(cx, |e, cx| if on { e.start_camera(cx) } else { e.stop_camera(cx) }) }))))
            .when(denied, |d| d.child(Button::new("allow-camera").small().outline().label("Open camera settings")
                .on_click(|_, _, cx| cx.open_url(if cfg!(target_os = "windows") { "ms-settings:privacy-webcam" } else { "x-apple.systempreferences:com.apple.preference.security?Privacy_Camera" }))))
            .child(Button::new("which-camera").small().outline().dropdown_caret(true)
                .label(if chosen.is_empty() { "Default camera".to_string() } else { chosen })
                .dropdown_menu(move |menu, _, _| {
                    let names = std::iter::once(String::new()).chain(camera::names());
                    names.fold(menu, |menu, name| {
                        let me = me.clone();
                        menu.item(PopupMenuItem::new(if name.is_empty() { "Default camera".into() } else { name.clone() })
                            .on_click(move |_, _, cx| {
                                let _ = me.update(cx, |me, cx| me.engine.update(cx, |e, cx| {
                                    e.edit(cx, |c| c.camera = name.clone());
                                    e.start_camera(cx);
                                }));
                            }))
                    })
                }))
            .child(setting("Try it", "Highlights the matching row and does nothing else.", Switch::new("try").checked(trying)
                .on_click(cx.listener(|me, on: &bool, _, cx| { me.tab = Tab::Gestures; me.try_out(*on, cx) }))))
    }
}

fn switch_row(title: &'static str, help: &'static str, border: Hsla, muted: Hsla, line: bool) -> Div {
    div().flex().items_center().gap_4().px_4().py_3().when(line, |d| d.border_t_1().border_color(border))
        .child(div().flex_1().min_w_0().flex().flex_col().gap_0p5().child(title).child(div().max_w(px(460.0)).text_sm().text_color(muted).child(help)))
}

/// A setting chosen from a row of buttons, which sit under its description so neither gets squeezed.
fn choice_row(title: &'static str, help: &'static str, _border: Hsla, muted: Hsla) -> Div {
    div().flex().flex_col().gap_2p5().px_4().py_3()
        .child(div().flex().flex_col().gap_0p5().child(title).child(div().max_w(px(560.0)).text_sm().text_color(muted).child(help)))
}

fn side_item(id: impl Into<ElementId>, name: impl Into<SharedString>, on: bool, cx: &App) -> Stateful<Div> {
    let t = cx.theme();
    let (active, hover, accent) = (t.secondary_active, t.secondary_hover, t.primary);
    div().id(id).w_full().flex_none().px_2().py_1().rounded_md().truncate().cursor_pointer()
        .map(|d| if on { d.bg(active).text_color(accent).font_weight(FontWeight::MEDIUM) } else { d.hover(|d| d.bg(hover)) }).child(name.into())
}

fn combos_mut<'a>(c: &'a mut Config, scope: &Scope) -> Option<&'a mut Vec<Combo>> {
    match scope { Scope::Everywhere => Some(&mut c.combos), Scope::App(id) => c.apps.iter_mut().find(|a| a.bundle_id == *id).map(|a| &mut a.combos) }
}

/// Everything a gesture or combo can be set to.
#[allow(clippy::too_many_arguments)]
/// `app`: the app being set up, whose own menu commands are offered.
fn action_menu(menu: PopupMenu, me: WeakEntity<Editor>, slot: Slot, inherit: Option<&'static str>, app: Option<String>, can_hold: bool,
               window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let set = { let me = me.clone(); move |name: &str, action: Option<Action>| {
        let me = me.clone();
        PopupMenuItem::new(name.to_string()).on_click(move |_, _, cx| { let _ = me.update(cx, |me, cx| me.set(slot, action.clone(), cx)); })
    }};
    let text = { let me = me.clone(); move |name: &'static str, kind: Text| {
        let me = me.clone();
        PopupMenuItem::new(name).on_click(move |_, window, cx| { let _ = me.update(cx, |me, cx| me.edit_text(slot, kind, window, cx)); })
    }};
    let shortcut = me.clone();
    let mut menu = menu.max_h(px(460.0)).item(PopupMenuItem::new("Keyboard shortcut...").on_click(move |_, window, cx| {
        let _ = shortcut.update(cx, |me, cx| { me.editing = Editing::Shortcut(slot); cx.notify() });
        window.blur(cx);
    }));
    let mac = set.clone();
    menu = menu.submenu(gesture_core::keys::OS.name(), window, cx, move |m, _, _| gesture_core::keys::system().iter()
        .fold(m.max_h(px(420.0)).scrollable(true), |m, (name, k)| m.item(mac(name, Some(Action::Keys((*k).into()))))));
    let edit = set.clone();
    menu = menu.submenu("Editing text", window, cx, move |m, _, _| gesture_core::keys::editing().iter()
        .fold(m, |m, (name, k)| m.item(edit(name, Some(Action::Keys((*k).into()))))));
    if can_hold { menu = menu.item(set("Dictate while held", Some(Action::Record))) }
    menu = menu.item(set("Start or finish dictating", Some(Action::ToggleRecord)));
    menu = menu.item(set("Press Return", Some(Action::Confirm)))
        .item(set("Click", Some(Action::Click))).item(set("Double click", Some(Action::DoubleClick)));
    if let Some(app) = app {
        let set = set.clone();
        menu = menu.submenu(format!("{}'s menu commands", gesture_core::config::app_name(&app)), window, cx, move |m, _, _| {
            let m = m.max_h(px(460.0)).scrollable(true);
            match apps::menu_commands(&app) {
                Err(e) => m.label(e),
                Ok(list) => {
                    let with_keys: Vec<_> = list.into_iter().filter_map(|c| Some((c.path.join(" › "), c.keys?))).collect();
                    if with_keys.is_empty() { return m.label("No menu commands with shortcuts") }
                    with_keys.into_iter().fold(m, |m, (path, k)| {
                        let shown = keys::parse(&k).map(|c| c.symbols()).unwrap_or_else(|_| k.clone());
                        m.item(set(&format!("{path}   {shown}"), Some(Action::Keys(k))))
                    })
                }
            }
        });
    }
    let open = set.clone();
    menu = menu.submenu("Open app", window, cx, move |m, window, cx| {
        let open2 = open.clone();
        let m = actions::running_apps().into_iter().fold(m.max_h(px(460.0)).scrollable(true), |m, a| m.item(open(&a.name, Some(Action::OpenApp(a.bundle_id)))));
        m.separator().submenu("Every installed app", window, cx, move |m, _, _| apps::installed_apps().into_iter()
            .fold(m.max_h(px(460.0)).scrollable(true), |m, a| m.item(open2(&a.name, Some(Action::OpenApp(a.bundle_id))))))
    });
    menu = menu.item(text("Open link...", Text::Link)).item(text("Type text...", Text::Typing))
        .item(text("Run command...", Text::Command)).item(text("Several steps...", Text::Steps))
        .item(set("Show all gestures", Some(Action::Help))).item(set("Turn off", Some(Action::TurnOff))).separator()
        .item(set("Do nothing", Some(Action::Nothing)));
    match inherit { Some(label) => menu.item(set(label, None)), None => menu }
}

impl Editor {
    /// The strip at the top when there's a new version, while it installs, and once it's in.
    fn update_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use update::State;
        let updater = cx.global::<update::Shared>().0.clone();
        let t = cx.theme();
        let (muted, tint) = (t.muted_foreground, t.primary.opacity(0.12));
        let button = |id: &'static str, label: &'static str, act: fn(&mut update::Updater, &mut Context<update::Updater>)| {
            let updater = updater.clone();
            Button::new(id).small().label(label).on_click(move |_, _, cx| updater.update(cx, |u, cx| { act(u, cx); cx.notify() }))
        };
        let strip = |text: String| div().flex().items_center().gap_2().child(div().flex_1().min_w_0().text_sm().child(text));
        let page = || Button::new("update-page").small().outline().label("Open the download page").on_click(|_, _, cx| cx.open_url(gesture_platform::update::PAGE));
        let u = updater.read(cx);
        let hide = || button("update-later", "Later", |u, _| u.later = true).ghost();
        let mut notes = None;
        let line = if let Some(news) = &u.news {
            strip(news.clone()).child(button("update-news", "OK", |u, _| u.news = None).outline())
        } else {
            let offer = u.offer.as_ref().filter(|_| !u.later || u.working())?;
            let v = offer.version;
            if u.notes_open { notes = Some(offer.notes.clone()) }
            let more = button("update-notes", if u.notes_open { "Hide changes" } else { "What's new" }, |u, _| u.notes_open = !u.notes_open).ghost();
            match &u.state {
                State::Downloading(p) => strip(format!("Downloading {v}: {:.0}%. Gestures keep working.", p * 100.0)),
                State::Proving => strip(format!("Checking that {v} is genuine and runs here...")),
                State::Waiting(what) => strip(format!("Version {v} is ready. It installs once {what}.")),
                State::Installing => strip(format!("Installing {v}. Gesture Control closes and opens again by itself.")),
                State::Failed(e) => strip(e.clone()).child(button("update-again", "Try again", |u, cx| u.start(cx)).outline()).child(page()).child(hide()),
                _ => match u.stuck {
                    Some(why) => strip(format!("Gesture Control {v} is out. {}", why.text())).child(more).child(page()).child(hide()),
                    None => strip(format!("Gesture Control {v} is out. You have {}.", update::current())).child(more)
                        .child(hide()).child(button("update-now", "Update", |u, cx| u.start(cx)).primary()),
                },
            }.when(u.can_stop(), |d| d.child(button("update-stop", "Stop", |u, cx| u.stop(cx)).outline()))
        };
        Some(div().flex().flex_col().gap_2().px_4().py_2().bg(tint).child(line)
            .children(notes.map(|n| div().id("update-notes-text").max_h(px(240.0)).overflow_y_scroll().flex().flex_col().gap_3().pb_1().text_sm()
                .children(n.into_iter().map(|(v, text)| div().flex().flex_col().gap_1().max_w(px(720.0))
                    .child(div().text_color(muted).child(format!("Version {v}")))
                    .child(TextView::markdown(ElementId::Name(format!("notes-{v}").into()), text))))))
            .into_any_element())
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The room the page has between the two side panels, for the tutorial to fill.
        let view = window.viewport_size();
        let room = (f32::from(view.width) - 204.0 - 264.0 - 64.0, f32::from(view.height));
        let body = if self.engine.read(cx).welcome { self.welcome(cx) } else { match self.tab { Tab::Gestures => self.gesture_list(cx), Tab::Create => self.create(cx), Tab::Controls => self.controls(cx), Tab::Tuning => self.tuning(cx), Tab::Tutorial => self.tutorial(room, cx), Tab::Settings => self.settings(cx) } };
        let widest = if self.tab == Tab::Tutorial { 1600.0 } else { 820.0 };
        let update = self.update_strip(cx);
        let engine = self.engine.read(cx);
        let (bad, unsaved, headless) = (engine.config_error.clone(), engine.save_error.clone(), engine.ctl.config.head_cursor_gone);
        let t = cx.theme();
        let (bg, fg, danger, primary) = (t.background, t.foreground, t.danger, t.primary);
        div().size_full().flex().flex_col().bg(bg).text_color(fg)
            .children(bad.map(|e| div().flex().items_center().gap_3().px_4().py_2().bg(danger.opacity(0.15))
                .child(div().flex_1().text_sm().child(format!("The settings file has a mistake, so the defaults are in use and changes are off. {}", e.lines().next().unwrap_or("")))
                    .children(e.lines().last().filter(|_| e.lines().count() > 1).map(|l| div().child(l.to_string()))))
                .child(Button::new("retry").small().outline().label("Try again").on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.reload(cx)))))))
            .when(headless, |d| d.child(div().flex().items_center().gap_3().px_4().py_2().bg(primary.opacity(0.12))
                .child(div().flex_1().min_w_0().text_sm().child("The cursor no longer follows your head. Instead, turn your hand to the right or left while you pinch, as if around a pole standing up through it: the cursor goes that way by as much as you turn."))
                .child(Button::new("head-gone").small().outline().label("Got it").on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.edit(cx, |c| c.head_cursor_gone = false)))))))
            .children(update)
            .children(unsaved.map(|e| div().px_4().py_2().text_sm().bg(danger.opacity(0.15)).child(e)))
            .child(div().flex().flex_1().min_h_0()
                .child(self.sidebar(cx))
                .child(div().flex_1().min_w_0().h_full().child(div().size_full().px_8().py_6().child(div().max_w(px(widest)).child(body)).overflow_y_scrollbar()))
                .child(self.status(cx)))
    }
}

/// The hand view redraws with every frame, so it is separate from the rest of the window.
struct Live { engine: Entity<Engine> }
impl Render for Live {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let e = self.engine.read(cx);
        let seeing = match &e.camera {
            CameraState::Off => "Camera is off".to_string(),
            CameraState::Starting => "Starting the camera...".into(),
            CameraState::Problem(p) => p.clone(),
            CameraState::On => capital(&format!("seeing: {}", seeing(&e.scene))),
        };
        let last = e.last.filter(|(_, at)| Instant::now() - *at < Duration::from_secs(2)).map(|(ev, _)| match ev {
            Event::Do(g) | Event::End(g) => capital(&e.ctl.config.gesture_name(g)),
            Event::Wake => "On".into(), Event::Sleep => "Off".into(), Event::Fist => "Fist".into(), Event::Scroll(_) => "Scrolling".into(),
            Event::Click(1) => "Click".into(), Event::Click(_) => "Double click".into(), Event::RightClick => "Right click".into(),
            Event::Grab | Event::Move(..) | Event::Turn(_) | Event::Release => "Cursor".into(),
            Event::DragStart | Event::DragEnd => "Drag".into(), Event::Zoom(_) => "Zoom".into(),
            Event::NearMiss(g, _) => format!("Almost {}", e.ctl.config.gesture_name(g)),
        });
        let color = state_color(if e.ctl.is_recording() { State::Recording } else if e.ctl.rec.awake { State::Awake } else { State::Asleep });
        div().flex().flex_col().gap_2()
            .child(div().relative().w_full().h(px(178.0)).rounded_lg().overflow_hidden().bg(rgb(INK))
                .child(drawing(&e.scene, color, e.ctl.config.show_face))
                .children(last.map(|t| div().absolute().bottom_2().left_2().px_2().py_0p5().rounded_md().bg(color.opacity(0.3))
                    .text_color(white()).text_sm().child(t))))
            .child(div().text_sm().child(seeing))
    }
}
