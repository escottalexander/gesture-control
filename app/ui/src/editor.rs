//! The settings window: what each gesture does in each app, tuning, and accuracy tests.
use crate::engine::{CameraState, Changed, Engine, Mode, config_path};
use crate::hud::{hand_drawing, state_color};
use gesture_core::config::{Action, AppProfile, Config, GHOSTEX, Gesture, Gestures, Motion, Timing, preset};
use gesture_core::controller::{State, capital, describe};
use gesture_core::keys;
use gesture_core::recognizer::Event;
use gesture_core::trial::{IdleTest, Method, summarize};
use gesture_mac::{actions, camera};
use gpui::{prelude::*, *};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::scroll::ScrollableElement;
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Root, Sizable, Theme};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Tab { Gestures, Tuning, Tests }

/// Whose gestures are being edited: every app, or one app by bundle ID.
#[derive(Clone, PartialEq)]
enum Scope { Everywhere, App(String) }

#[derive(Clone, Copy, PartialEq)]
enum Text { Link, Command, Typing, Steps }
impl Text {
    fn hint(self) -> &'static str {
        match self {
            Text::Link => "https://example.com",
            Text::Command => "A Terminal command",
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

enum Editing { None, Shortcut(Gesture), Text { gesture: Gesture, kind: Text, input: Entity<InputState>, error: Option<String>, _sub: Subscription } }

struct Tuner { label: &'static str, help: &'static str, unit: &'static str, get: fn(&Config) -> f32, state: Entity<SliderState> }

pub struct Editor {
    engine: Entity<Engine>,
    live: Entity<Live>,
    tab: Tab,
    scope: Scope,
    editing: Editing,
    tuners: Vec<Tuner>,
    label: Entity<InputState>,
    _subs: Vec<Subscription>,
}

struct Window1(AnyWindowHandle);
impl Global for Window1 {}

type Change = (&'static str, &'static str, &'static str, f32, f32, f32, fn(&Config) -> f32, fn(&mut Config, f32));
const TUNERS: [Change; 9] = [
    ("Hold palm to wake", "Longer means fewer accidental wake-ups.", "s", 0.2, 1.5, 0.05,
     |c| c.timing.wake_hold as f32, |c, v| c.timing.wake_hold = v as f64),
    ("Stay awake", "Time without a gesture before it goes back to sleep.", "s", 2.0, 30.0, 1.0,
     |c| c.timing.awake_for as f32, |c, v| c.timing.awake_for = v as f64),
    ("Hold fingers", "How long to hold up one to four fingers.", "s", 0.15, 1.5, 0.05,
     |c| c.timing.count_hold as f32, |c, v| c.timing.count_hold = v as f64),
    ("Hold thumbs up", "This sends things, so keep it fairly long.", "s", 0.3, 2.0, 0.05,
     |c| c.timing.thumb_hold as f32, |c, v| c.timing.thumb_hold = v as f64),
    ("Hold fist", "Cancels a recording.", "s", 0.15, 1.5, 0.05,
     |c| c.timing.fist_hold as f32, |c, v| c.timing.fist_hold = v as f64),
    ("Swipe distance", "Raise this if walking sets off swipes.", " palms", 0.5, 2.5, 0.05,
     |c| c.motion.swipe_distance, |c, v| c.motion.swipe_distance = v),
    ("Ignore the return swipe", "Raise this if moving your hand back counts as a swipe.", "s", 0.2, 2.5, 0.1,
     |c| c.motion.swipe_cooldown as f32, |c, v| c.motion.swipe_cooldown = v as f64),
    ("Scroll speed", "", "", 300.0, 4000.0, 100.0, |c| c.motion.scroll_speed, |c, v| c.motion.scroll_speed = v),
    ("Scroll dead zone", "Raise this if walking makes the page drift.", " palms", 0.05, 0.8, 0.05,
     |c| c.motion.scroll_deadzone, |c, v| c.motion.scroll_deadzone = v),
];

fn keystroke_text(k: &Keystroke) -> String {
    let m = &k.modifiers;
    let mut s = String::new();
    for (on, name) in [(m.control, "ctrl+"), (m.alt, "alt+"), (m.shift, "shift+"), (m.platform, "cmd+")] { if on { s += name } }
    s + &k.key
}

impl Editor {
    /// Opens the window, or brings it forward if it is already open.
    pub fn show(engine: Entity<Engine>, cx: &mut App) {
        if let Some(h) = cx.try_global::<Window1>().map(|w| w.0)
            && h.update(cx, |_, window, _| window.activate_window()).is_ok() { cx.activate(true); return }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1040.0), px(700.0)), cx)),
            window_min_size: Some(size(px(860.0), px(520.0))),
            titlebar: Some(TitlebarOptions { title: Some("Gesture Control".into()), ..Default::default() }),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            Theme::sync_system_appearance(Some(window), cx);
            let editor = cx.new(|cx| Editor::new(engine, window, cx));
            cx.new(|cx| Root::new(editor, window, cx))
        });
        cx.spawn(async move |cx| match opened.await {
            Ok(h) => cx.update(|cx| { cx.set_global(Window1(h.into())); cx.activate(true) }),
            Err(e) => eprintln!("Couldn't open the settings window: {e}"),
        }).detach();
    }

    fn new(engine: Entity<Engine>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subs = vec![cx.subscribe(&engine, |_, _, _: &Changed, cx| cx.notify())];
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
        subs.push(cx.observe_window_appearance(window, |_, window, cx| Theme::sync_system_appearance(Some(window), cx)));
        // Runs before any shortcut in this app, so even ⌘Q can be recorded.
        let me = cx.weak_entity();
        subs.push(cx.intercept_keystrokes(move |event, _, cx| {
            let _ = me.update(cx, |me, cx| if let Editing::Shortcut(g) = me.editing {
                cx.stop_propagation();
                me.record_shortcut(g, &event.keystroke, cx);
            });
        }));
        let label = cx.new(|cx| InputState::new(window, cx).default_value("standing"));
        let live = cx.new(|cx| { cx.observe(&engine, |_, _, cx| cx.notify()).detach(); Live { engine: engine.clone() } });
        let scope = match actions::front_app() {
            Some(a) if config.app(&a.bundle_id).is_some() => Scope::App(a.bundle_id),
            _ => Scope::Everywhere,
        };
        let (tab, scope) = match std::env::var("GESTURE_CONTROL_PAGE").as_deref() {
            Ok("tuning") => (Tab::Tuning, scope),
            Ok("tests") => (Tab::Tests, scope),
            Ok(id) => (Tab::Gestures, Scope::App(id.into())),
            Err(_) => (Tab::Gestures, scope),
        };
        Editor { engine, live, tab, scope, editing: Editing::None, tuners, label, _subs: subs }
    }

    // ---- changes ----
    fn record_shortcut(&mut self, g: Gesture, k: &Keystroke, cx: &mut Context<Self>) {
        let plain = !k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift && !k.modifiers.platform;
        if plain && k.key == "escape" { self.editing = Editing::None; cx.notify(); return }
        if let Ok(c) = keys::parse(&keystroke_text(k)) { self.set(g, Some(Action::Keys(c.text())), cx) }
    }

    /// `None` removes the app's own setting, so the one for all apps applies.
    fn set(&mut self, g: Gesture, action: Option<Action>, cx: &mut Context<Self>) {
        let scope = self.scope.clone();
        self.editing = Editing::None;
        self.engine.update(cx, |e, cx| e.edit(cx, |c| {
            let map = match &scope {
                Scope::Everywhere => Some(&mut c.everywhere),
                Scope::App(id) => c.apps.iter_mut().find(|a| a.bundle_id == *id).map(|a| &mut a.gestures),
            };
            if let Some(m) = map { match action { Some(a) => { m.insert(g, a); } None => { m.remove(&g); } } }
        }));
        cx.notify();
    }

    fn edit_text(&mut self, gesture: Gesture, kind: Text, window: &mut Window, cx: &mut Context<Self>) {
        let start = match (self.gestures(cx).get(&gesture), kind) {
            (Some(Action::OpenUrl(t)), Text::Link) | (Some(Action::Run(t)), Text::Command) | (Some(Action::Type(t)), Text::Typing) => t.clone(),
            (Some(a @ Action::Steps(_)), Text::Steps) => a.to_string(),
            _ => String::new(),
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(kind.hint()).default_value(start));
        input.update(cx, |i, cx| i.focus(window, cx));
        let sub = cx.subscribe(&input, |me, _, e: &InputEvent, cx| if matches!(e, InputEvent::PressEnter { .. }) { me.save_text(cx) });
        self.editing = Editing::Text { gesture, kind, input, error: None, _sub: sub };
        cx.notify();
    }
    fn save_text(&mut self, cx: &mut Context<Self>) {
        let Editing::Text { gesture, kind, input, error, .. } = &mut self.editing else { return };
        match kind.action(&input.read(cx).value()) {
            Ok(a) => { let g = *gesture; self.set(g, Some(a), cx) }
            Err(e) => { *error = Some(e); cx.notify() }
        }
    }

    fn pick_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        (self.scope, self.editing) = (scope, Editing::None);
        if matches!(self.engine.read(cx).mode, Mode::TryOut(_)) { self.try_out(true, cx) }
        cx.notify();
    }
    fn try_out(&mut self, on: bool, cx: &mut Context<Self>) {
        let id = match &self.scope { Scope::App(id) => id.clone(), Scope::Everywhere => String::new() };
        self.engine.update(cx, |e, cx| e.set_mode(if on { Mode::TryOut(id) } else { Mode::Normal }, cx));
    }
    fn add_app(&mut self, name: String, bundle_id: String, cx: &mut Context<Self>) {
        let profile = preset(&bundle_id).unwrap_or(AppProfile { name, bundle_id: bundle_id.clone(), gestures: Gestures::new() });
        let id = profile.bundle_id.clone();
        self.engine.update(cx, |e, cx| e.edit(cx, |c| if c.app(&bundle_id).is_none() { c.apps.push(profile) }));
        self.pick_scope(Scope::App(id), cx);
    }
    fn remove_app(&mut self, id: &str, cx: &mut Context<Self>) {
        self.engine.update(cx, |e, cx| e.edit(cx, |c| c.apps.retain(|a| a.bundle_id != id)));
        self.pick_scope(Scope::Everywhere, cx);
    }

    fn gestures(&self, cx: &App) -> Gestures {
        let c = &self.engine.read(cx).ctl.config;
        match &self.scope { Scope::Everywhere => c.everywhere.clone(), Scope::App(id) => c.app(id).map(|a| a.gestures.clone()).unwrap_or_default() }
    }

    // ---- left side ----
    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (border, sidebar_bg, muted) = (t.border, t.sidebar, t.muted_foreground);
        let mut rows = vec![("All apps".to_string(), Scope::Everywhere)];
        rows.extend(self.engine.read(cx).ctl.config.apps.iter().map(|a| (a.name.clone(), Scope::App(a.bundle_id.clone()))));
        let me = cx.entity().downgrade();
        div().flex().flex_col().flex_none().w(px(200.0)).h_full().p_3().gap_1().border_r_1().border_color(border).bg(sidebar_bg)
            .child(div().px_2().pb_1().text_xs().text_color(muted).child("Gestures for"))
            .child(div().id("apps").flex().flex_col().gap_1().min_h_0().overflow_y_scroll()
                .children(rows.into_iter().enumerate().map(|(i, (name, scope))| {
                    let on = self.tab == Tab::Gestures && self.scope == scope;
                    side_item(("app", i), name, on, cx).on_click(cx.listener(move |me, _, _, cx| { me.tab = Tab::Gestures; me.pick_scope(scope.clone(), cx) }))
                })))
            .child(Button::new("add-app").small().outline().label("Add app").dropdown_caret(true).w_full().dropdown_menu(move |menu, _, cx| {
                let have: Vec<String> = me.upgrade().map(|m| m.read(cx).engine.read(cx).ctl.config.apps.iter()
                    .map(|a| a.bundle_id.to_lowercase()).collect()).unwrap_or_default();
                let mut menu = menu.label("Running apps").max_h(px(420.0)).scrollable(true);
                for a in actions::running_apps().into_iter().filter(|a| !have.contains(&a.bundle_id.to_lowercase())) {
                    let me = me.clone();
                    menu = menu.item(PopupMenuItem::new(a.name.clone()).on_click(move |_, _, cx| {
                        let _ = me.update(cx, |me, cx| me.add_app(a.name.clone(), a.bundle_id.clone(), cx));
                    }));
                }
                menu
            }))
            .child(div().flex_1())
            .child(self.tab_button("Tuning", Tab::Tuning, cx))
            .child(self.tab_button("Accuracy tests", Tab::Tests, cx))
            .child(side_item("file", "Show settings file", false, cx).on_click(|_, _, _| {
                let path = config_path();
                let target = if path.exists() { path } else { path.parent().map(Into::into).unwrap_or_default() };
                let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(target).spawn();
            }))
    }
    fn tab_button(&self, name: &'static str, tab: Tab, cx: &mut Context<Self>) -> impl IntoElement {
        side_item(name, name, self.tab == tab, cx).on_click(cx.listener(move |me, _, _, cx| { (me.tab, me.editing) = (tab, Editing::None); cx.notify() }))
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
        div().flex().flex_col().gap_4()
            .child(div().flex().items_start().gap_3()
                .child(div().flex_1().min_w_0().flex().flex_col().gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_sm().text_color(muted).child(help)))
                .children(app.map(|a| Button::new("remove").small().outline().label("Remove app")
                    .on_click(cx.listener(move |me, _, _, cx| me.remove_app(&a.bundle_id, cx))))))
            .child(div().flex().flex_col().border_1().border_color(border).rounded_lg()
                .children(Gesture::ALL.into_iter().enumerate().map(|(i, g)| self.row(i, g, cx))))
            .child(div().text_sm().text_color(muted).child(
                "These work everywhere and can't be changed: open palm wakes, pinch starts and stops recording, fist cancels."))
            .into_any_element()
    }

    fn row(&self, i: usize, g: Gesture, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border, danger, flash) = (t.muted_foreground, t.border, t.danger, state_color(State::Awake).opacity(0.22));
        let engine = self.engine.read(cx);
        let own = self.gestures(cx).get(&g).cloned();
        let inherited = match &self.scope { Scope::App(_) if own.is_none() => engine.ctl.config.everywhere.get(&g).cloned(), _ => None };
        let text = match (&own, &inherited) {
            (Some(a), _) => capital(&describe(a)),
            (None, Some(a)) => format!("{} (All apps)", capital(&describe(a))),
            _ => "Not set".into(),
        };
        let scrolls = own.as_ref().or(inherited.as_ref()) == Some(&Action::Scroll);
        let seen = engine.last.is_some_and(|(e, at)| at.elapsed() < Duration::from_millis(1200) && match e {
            Event::Do(x) => x == g,
            Event::Scroll(_) => scrolls && engine.hand.as_ref().is_some_and(|h| h.pose.label() == g.name()),
            _ => false,
        });
        let control = match &self.editing {
            Editing::Shortcut(x) if *x == g => div().flex().items_center().gap_2()
                .child(div().text_sm().child("Press a shortcut, or Esc to cancel")).into_any_element(),
            Editing::Text { gesture, input, error, .. } if *gesture == g => div().flex().flex_col().gap_1().w(px(360.0))
                .child(div().flex().gap_2().child(div().flex_1().child(Input::new(input)))
                    .child(Button::new("save").primary().label("Save").on_click(cx.listener(|me, _, _, cx| me.save_text(cx))))
                    .child(Button::new("cancel").ghost().label("Cancel").on_click(cx.listener(|me, _, _, cx| { me.editing = Editing::None; cx.notify() }))))
                .children(error.clone().map(|e| div().text_sm().text_color(danger).child(e)))
                .into_any_element(),
            _ => {
                let me = cx.entity().downgrade();
                let in_app = matches!(self.scope, Scope::App(_));
                let ghostex = matches!(&self.scope, Scope::App(id) if id.eq_ignore_ascii_case(GHOSTEX));
                Button::new(("action", i)).outline().label(text).dropdown_caret(true).min_w(px(260.0)).justify_between()
                    .when(own.is_none(), |b| b.text_color(muted))
                    .disabled(engine.config_error.is_some())
                    .dropdown_menu(move |menu, window, cx| action_menu(menu, me.clone(), g, in_app, ghostex, window, cx))
                    .into_any_element()
            }
        };
        div().flex().items_center().justify_between().gap_4().px_4().py_2().min_h(px(52.0))
            .when(i > 0, |d| d.border_t_1().border_color(border)).when(seen, |d| d.bg(flash))
            .child(capital(g.name())).child(control)
            .into_any_element()
    }

    // ---- tuning ----
    fn tuning(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let config = &self.engine.read(cx).ctl.config;
        let same = config.timing == Timing::default() && config.motion == Motion::default();
        div().flex().flex_col().gap_4()
            .child(div().flex().items_start().gap_3()
                .child(div().flex_1().min_w_0().flex().flex_col().gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("Tuning"))
                    .child(div().text_sm().text_color(muted).child("Distances are in palm lengths, so they don't depend on how far away you stand.")))
                .child(Button::new("reset").small().outline().label("Reset to defaults").disabled(same)
                    .on_click(cx.listener(|me, _, window, cx| {
                        me.engine.update(cx, |e, cx| e.edit(cx, |c| (c.timing, c.motion) = (Timing::default(), Motion::default())));
                        let c = me.engine.read(cx).ctl.config.clone();
                        for t in &me.tuners { let v = (t.get)(&c); t.state.update(cx, |s, cx| s.set_value(v, window, cx)) }
                    }))))
            .child(div().flex().flex_col().border_1().border_color(border).rounded_lg()
                .children(self.tuners.iter().enumerate().map(|(i, t)| {
                    let v = t.state.read(cx).value().end();
                    let shown = if v >= 100.0 { format!("{v:.0}{}", t.unit) } else { format!("{v:.2}{}", t.unit) };
                    div().flex().items_center().gap_4().px_4().py_2p5().when(i > 0, |d| d.border_t_1().border_color(border))
                        .child(div().flex_1().min_w_0().flex().flex_col().child(t.label)
                            .when(!t.help.is_empty(), |d| d.child(div().text_sm().text_color(muted).child(t.help))))
                        .child(div().w(px(180.0)).child(Slider::new(&t.state)))
                        .child(div().w(px(80.0)).text_right().text_sm().child(shown))
                })))
            .into_any_element()
    }

    // ---- tests ----
    fn tests(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let engine = self.engine.read(cx);
        let ready = engine.camera == CameraState::On;
        let running = match &engine.mode { Mode::Trial(t) => !t.done, Mode::Idle(t) => !t.done, _ => false };
        let summary = summarize(&engine.results);
        let start = |id: &'static str, label: &'static str, method: Option<Method>, cx: &mut Context<Self>| {
            Button::new(id).outline().label(label).disabled(!ready || running).on_click(cx.listener(move |me, _, _, cx| {
                let label = me.label.read(cx).value().trim().to_string();
                let label = if label.is_empty() { "unlabeled".to_string() } else { label };
                me.engine.update(cx, |e, cx| match method {
                    Some(m) => e.start_trial(&label, m, cx),
                    None => e.set_mode(Mode::Idle(IdleTest::new(&label, 120.0)), cx),
                });
            }))
        };
        let cell = |w: f32| div().w(px(w)).flex_none();
        div().flex().flex_col().gap_4()
            .child(div().flex().flex_col().gap_1()
                .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("Accuracy tests"))
                .child(div().text_sm().text_color(muted).child(
                    "Follow the prompts in the floating panel. Nothing on your Mac is touched. Run each test standing, then walking.")))
            .child(div().flex().items_center().gap_3().child("Label").child(div().w(px(200.0)).child(Input::new(&self.label))))
            .child(div().flex().flex_wrap().gap_2()
                .child(start("t1", "Pick by fingers", Some(Method::Fingers), cx))
                .child(start("t2", "Pick by swiping", Some(Method::Swipes), cx))
                .child(start("t3", "Each gesture", Some(Method::EachGesture), cx))
                .child(start("t4", "False wake-ups (2 min)", None, cx))
                .when(running, |d| d.child(Button::new("stop").danger().label("Stop")
                    .on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.set_mode(Mode::Normal, cx)))))))
            .when(!ready, |d| d.child(div().text_sm().text_color(muted).child("Turn on the camera to run a test.")))
            .child(if summary.is_empty() { div().text_color(muted).child("No results yet.").into_any_element() } else {
                div().flex().flex_col().border_1().border_color(border).rounded_lg()
                    .child(div().flex().gap_3().px_4().py_2().text_sm().text_color(muted)
                        .child(cell(140.0).child("Test")).child(cell(100.0).child("Label")).child(div().flex_1().child("Result")).child(cell(90.0).child("Typical time")))
                    .children(summary.into_iter().map(|s| div().flex().flex_col().px_4().py_2().border_t_1().border_color(border)
                        .child(div().flex().gap_3().child(cell(140.0).child(s.method)).child(cell(100.0).truncate().child(s.label))
                            .child(div().flex_1().min_w_0().child(s.result)).child(cell(90.0).child(s.time)))
                        .children(s.misses.into_iter().map(|m| div().text_sm().text_color(muted).child(m)))))
                    .into_any_element()
            })
            .into_any_element()
    }

    // ---- right side ----
    fn status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let engine = self.engine.read(cx);
        let on = !matches!(engine.camera, CameraState::Off | CameraState::Problem(_));
        let denied = matches!(&engine.camera, CameraState::Problem(p) if p == "No camera access");
        let (practice, trying) = (engine.ctl.config.practice, matches!(engine.mode, Mode::TryOut(_)));
        let locked = engine.config_error.is_some();
        let chosen = engine.ctl.config.camera.clone();
        let me = cx.entity().downgrade();
        let setting = |title: &'static str, help: &'static str, switch: Switch| div().flex().items_start().gap_3()
            .child(div().flex_1().min_w_0().flex().flex_col().child(title).child(div().text_sm().text_color(muted).child(help))).child(switch);
        div().id("status").flex().flex_col().flex_none().w(px(270.0)).h_full().p_4().gap_4().border_l_1().border_color(border).overflow_y_scroll()
            .child(self.live.clone())
            .child(setting("Camera", "Pictures stay on this Mac and are never saved.", Switch::new("camera").checked(on)
                .on_click(cx.listener(|me, on: &bool, _, cx| { let on = *on; me.engine.update(cx, |e, cx| if on { e.start_camera(cx) } else { e.stop_camera(cx) }) }))))
            .when(denied, |d| d.child(Button::new("allow-camera").small().outline().label("Open camera settings")
                .on_click(|_, _, cx| cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Camera"))))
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
            .child(setting("Practice mode", "Shows what it would send, type or run. Turn off to do it for real.", Switch::new("practice")
                .checked(practice).disabled(locked)
                .on_click(cx.listener(|me, on: &bool, _, cx| { let on = *on; me.engine.update(cx, |e, cx| e.edit(cx, |c| c.practice = on)) }))))
            .when(!actions::can_press_keys(), |d| d.child(div().flex().flex_col().gap_2().p_3().rounded_lg().border_1().border_color(border)
                .child(div().text_sm().child("Shortcuts and scrolling need Accessibility access."))
                .child(Button::new("allow-keys").small().primary().label("Allow").on_click(|_, _, _| actions::ask_for_keys()))))
    }
}

fn side_item(id: impl Into<ElementId>, name: impl Into<SharedString>, on: bool, cx: &App) -> Stateful<Div> {
    let (active, hover) = (cx.theme().secondary_active, cx.theme().secondary);
    div().id(id).w_full().flex_none().px_2().py_1p5().rounded_md().truncate().cursor_pointer()
        .map(|d| if on { d.bg(active).font_weight(FontWeight::MEDIUM) } else { d.hover(|d| d.bg(hover)) }).child(name.into())
}

/// Everything a gesture can be set to.
fn action_menu(menu: PopupMenu, me: WeakEntity<Editor>, g: Gesture, in_app: bool, ghostex: bool,
               window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let set = { let me = me.clone(); move |name: &str, action: Option<Action>| {
        let me = me.clone();
        PopupMenuItem::new(name.to_string()).on_click(move |_, _, cx| { let _ = me.update(cx, |me, cx| me.set(g, action.clone(), cx)); })
    }};
    let text = { let me = me.clone(); move |name: &'static str, kind: Text| {
        let me = me.clone();
        PopupMenuItem::new(name).on_click(move |_, window, cx| { let _ = me.update(cx, |me, cx| me.edit_text(g, kind, window, cx)); })
    }};
    let shortcut = me.clone();
    let mut menu = menu.max_h(px(460.0)).item(PopupMenuItem::new("Keyboard shortcut...").on_click(move |_, window, cx| {
        let _ = shortcut.update(cx, |me, cx| { me.editing = Editing::Shortcut(g); cx.notify() });
        window.blur(cx);
    }));
    if g.can_scroll() { menu = menu.item(set("Scroll", Some(Action::Scroll))) }
    menu = menu.item(set("Send, or press Return", Some(Action::Confirm)));
    if ghostex {
        let set = set.clone();
        menu = menu.submenu("Ghostex session", window, cx, move |m, _, _| {
            let m = m.item(set("Next session", Some(Action::NextSession))).item(set("Previous session", Some(Action::PreviousSession)));
            (1..=4).fold(m, |m, n| m.item(set(&format!("Session {n}"), Some(Action::Session(n)))))
        });
    }
    let open = set.clone();
    menu = menu.submenu("Open app", window, cx, move |m, _, _| {
        actions::running_apps().into_iter().fold(m.max_h(px(420.0)).scrollable(true), |m, a| m.item(open(&a.name, Some(Action::OpenApp(a.bundle_id)))))
    });
    menu = menu.item(text("Open link...", Text::Link)).item(text("Type text...", Text::Typing))
        .item(text("Run command...", Text::Command)).item(text("Several steps...", Text::Steps)).separator()
        .item(set("Do nothing", Some(Action::Nothing)));
    if in_app { menu.item(set("Use the All apps setting", None)) } else { menu.item(set("Not set", None)) }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.tab { Tab::Gestures => self.gesture_list(cx), Tab::Tuning => self.tuning(cx), Tab::Tests => self.tests(cx) };
        let engine = self.engine.read(cx);
        let (bad, unsaved) = (engine.config_error.clone(), engine.save_error.clone());
        let t = cx.theme();
        let (bg, fg, danger) = (t.background, t.foreground, t.danger);
        div().size_full().flex().flex_col().bg(bg).text_color(fg)
            .children(bad.map(|e| div().flex().items_center().gap_3().px_4().py_2().bg(danger.opacity(0.15))
                .child(div().flex_1().text_sm().child(format!("The settings file has a mistake, so the defaults are in use and changes are off. {}", e.lines().next().unwrap_or("")))
                    .children(e.lines().last().filter(|_| e.lines().count() > 1).map(|l| div().child(l.to_string()))))
                .child(Button::new("retry").small().outline().label("Try again").on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.reload(cx)))))))
            .children(unsaved.map(|e| div().px_4().py_2().text_sm().bg(danger.opacity(0.15)).child(e)))
            .child(div().flex().flex_1().min_h_0()
                .child(self.sidebar(cx))
                .child(div().flex_1().min_w_0().h_full().child(div().size_full().p_5().child(body).overflow_y_scrollbar()))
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
            CameraState::On => e.hand.as_ref().map_or("No hand in view".into(), |h| format!("Seeing: {}", h.pose.label())),
        };
        let last = e.last.filter(|(_, at)| Instant::now() - *at < Duration::from_secs(2)).map(|(ev, _)| match ev {
            Event::Do(g) => capital(g.name()), Event::Wake => "Woke up".into(), Event::Sleep => "Went to sleep".into(),
            Event::Pinch => "Pinch".into(), Event::Fist => "Fist".into(), Event::Scroll(_) => "Scrolling".into(),
        });
        let color = state_color(if e.ctl.is_recording() { State::Recording } else if e.ctl.rec.awake { State::Awake } else { State::Asleep });
        div().flex().flex_col().gap_2()
            .child(div().relative().w_full().h(px(178.0)).rounded_lg().overflow_hidden().bg(rgb(0x16161c))
                .child(hand_drawing(e.hand.clone(), color))
                .children(last.map(|t| div().absolute().bottom_2().left_2().px_2().py_0p5().rounded_md().bg(color.opacity(0.3))
                    .text_color(white()).text_sm().child(t))))
            .child(div().text_sm().child(seeing))
    }
}
