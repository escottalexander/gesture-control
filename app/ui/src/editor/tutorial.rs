//! The tutorial page: one gesture at a time, moving on once it's seen.
use super::{Editor, Editing, Scope, Slot, Tab};
use crate::engine::{CameraState, Engine, Mode};
use crate::hud::demonstration;
use crate::style::page_head;
use gesture_core::config::{ClickFinger, ScrollWith};
use gesture_core::practice::{self as p, Scene, Task};
use gesture_core::tutorial::{self, Step};
use gpui::{prelude::*, *};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Sizable};
use std::time::{Duration, Instant};

/// Where you are in the tutorial.
pub struct Lesson { step: usize, since: Instant, done: Option<Instant>, finished: bool }
impl Default for Lesson {
    fn default() -> Self { Lesson { step: 0, since: Instant::now(), done: None, finished: false } }
}

/// How long "Complete" shows before the next step: long enough to read what just happened.
const PAUSE: Duration = Duration::from_millis(2600);
/// Roughly how tall everything above the practice screen is, page heading included.
const ABOVE: f32 = 540.0;

impl Editor {
    pub(super) fn open_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == Tab::Tutorial && tab != Tab::Tutorial {
            self.engine.update(cx, |e, cx| e.set_mode(Mode::Normal, cx));
        }
        // Nothing recorded there outlives the page.
        if self.fitting { self.engine.update(cx, |e, cx| e.drop_fit(cx)) }
        (self.tab, self.editing, self.fitting) = (tab, Editing::None, false);
        if tab == Tab::Tutorial { self.start_lesson(0, cx) }
        cx.notify();
    }

    pub(super) fn start_lesson(&mut self, step: usize, cx: &mut Context<Self>) {
        // Gestures are taught for all apps, and nothing they do happens meanwhile.
        (self.scope, self.modified, self.details) = (Scope::Everywhere, false, None);
        if !matches!(self.engine.read(cx).mode, Mode::TryOut(ref id) if id.is_empty()) {
            self.engine.update(cx, |e, cx| e.set_mode(Mode::TryOut(String::new()), cx));
        }
        let steps = tutorial::steps(&self.engine.read(cx).ctl.config);
        self.lesson = Lesson { step, since: Instant::now(), done: None, finished: step >= steps.len() };
        let awake = steps.get(step).is_none_or(|s| s.starts_awake());
        let config = &self.engine.read(cx).ctl.config;
        let practice = steps.get(step).map(|s| p::Practice::new(s.task()).for_gesture(if let Step::Gesture(g) = s { Some(*g) } else { None }, config));
        self.engine.update(cx, |e, cx| { e.set_practice(practice, cx); e.set_awake(awake, cx) });
        cx.notify();
    }

    /// Called whenever the engine sees something.
    pub(super) fn check_lesson(&mut self, cx: &mut Context<Self>) {
        if self.tab != Tab::Tutorial || self.fitting || self.lesson.done.is_some() || self.lesson.finished { return }
        let engine = self.engine.read(cx);
        let Some(step) = tutorial::steps(&engine.ctl.config).get(self.lesson.step).copied() else { return };
        let seen = if step.practised() { engine.practice.as_ref().is_some_and(|p| p.finished) }
            else { engine.last.is_some_and(|(e, at)| at >= self.lesson.since && step.done_by(&e)) };
        if !seen { return }
        self.lesson.done = Some(Instant::now());
        let at = self.lesson.step;
        let summary = step.complete(&engine.ctl.config);
        // A gesture's result (a desktop sliding by, say) shows for a moment before the card covers it.
        let show_first = if step.task() == Task::Act { Duration::from_millis(1100) } else { Duration::ZERO };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(show_first).await;
            // Still pinching is fine: the next step carries on with the same hold.
            let _ = this.update(cx, |me, cx| if me.lesson.step == at {
                me.engine.update(cx, |e, cx| { if let Some(p) = e.practice.as_mut() { p.complete = Some(summary) } cx.notify() })
            });
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |me, cx| if me.tab == Tab::Tutorial && me.lesson.step == at && me.lesson.done.is_some() {
                me.start_lesson(at + 1, cx)
            });
        }).detach();
    }

    /// `room` is the width and height the page has. In a big window the steps sit beside a larger practice screen.
    pub(super) fn tutorial(&self, room: (f32, f32), cx: &mut Context<Self>) -> AnyElement {
        if self.fitting { return self.fitting_page(cx) }
        let (width, height) = room;
        // The practice screen grows to fill the card's width, short enough that the steps above it still fit.
        let scale = ((width - 42.0) / p::W).min((height - ABOVE) / p::H).clamp(1.0, 3.0);
        if self.stage.read(cx).scale != scale { self.stage.update(cx, |s, cx| { s.scale = scale; cx.notify() }) }
        let t = cx.theme();
        let (muted, border, accent) = (t.muted_foreground, t.border, t.primary);
        let engine = self.engine.read(cx);
        let config = engine.ctl.config.clone();
        let camera_on = engine.camera == CameraState::On;
        let locked = engine.config_error.is_some();
        let steps = tutorial::steps(&config);
        let head = page_head("Tutorial", "Each step shows a gesture, then lets you try it on a practice screen that only your hands can move. \
            Nothing happens on the rest of your computer meanwhile, and you can change what each gesture does as you go.", muted);
        let page = div().flex().flex_col().gap_6().max_w(px((p::W * scale + 42.0).max(640.0))).child(head);
        let card = || div().flex().flex_col().gap_4().p_5().border_1().border_color(border).rounded_lg();

        if self.lesson.finished || self.lesson.step >= steps.len() {
            return page.child(card()
                .child(div().text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD).child("That's all of them"))
                .child(div().text_sm().text_color(muted).child("Your gestures are on whenever you raise your hand. Everything here can be changed per app under Gestures in."))
                .child(div().text_sm().text_color(muted).child("If a gesture is hard to do, or ordinary movements set one off, fit them to you: about two minutes."))
                .child(div().flex().gap_2()
                    .child(Button::new("lesson-fit").primary().label("Fit gestures to me").on_click(cx.listener(|me, _, _, cx| me.open_fitting(cx))))
                    .child(Button::new("lesson-done").outline().label("See every gesture").on_click(cx.listener(|me, _, _, cx| me.open_tab(Tab::Gestures, cx))))
                    .child(Button::new("lesson-again").outline().label("Start again").on_click(cx.listener(|me, _, _, cx| me.start_lesson(0, cx))))))
                .into_any_element();
        }

        let i = self.lesson.step;
        let step = steps[i];
        let done = self.lesson.done.is_some();
        let demo_config = config.clone();
        let progress = div().flex().items_center().gap_3()
            .child(div().text_sm().text_color(muted).child(format!("Step {} of {}", i + 1, steps.len())))
            .child(div().flex().gap_1().children((0..steps.len()).map(|k| div().w(px(16.0)).h(px(4.0)).rounded_full()
                .bg(if k < i || (k == i && done) { accent } else if k == i { accent.opacity(0.45) } else { border }))));
        let practice = engine.practice.as_ref().map(|p| p.instruction()).filter(|s| !s.is_empty());
        let status = if done {
            div().text_color(accent).font_weight(FontWeight::MEDIUM).child("✓  Complete. On to the next one...")
        } else if camera_on && let Some(how) = practice {
            div().text_color(muted).child(how)
        } else if !camera_on {
            div().text_color(muted).child("Turn the camera on to start (on the right).")
        } else {
            let note = if step == Step::TurnOn { "Waiting for you. Gestures are off for this step." } else { "Waiting for you to do it." };
            div().text_color(muted).child(note)
        };

        let what = match step {
            Step::Gesture(g) => {
                let own = config.everywhere.get(&g).cloned();
                Some(("What it does in all apps", self.action_control(Slot::Gesture(g), own, None, config.can_hold(g), cx)))
            }
            Step::Click => Some(("Click by", div().flex().flex_wrap().gap_1().children(ClickFinger::ALL.into_iter().filter(|f| *f != ClickFinger::Off).enumerate()
                .map(|(k, f)| Button::new(("lesson-finger", k)).small().label(f.name())
                    .map(|b| if f == config.click_finger { b.primary() } else { b.outline() }).disabled(locked)
                    .on_click(cx.listener(move |me, _, _, cx| me.engine.update(cx, |e, cx| e.edit(cx, |c| c.click_finger = f))))))
                .into_any_element())),
            Step::RightClick => Some(("Right click with the middle finger", Switch::new("lesson-right").checked(config.controls.right_click).disabled(locked)
                .on_click(cx.listener(|me, on: &bool, _, cx| { let on = *on; me.change_controls(cx, |c| c.right_click = on) })).into_any_element())),
            Step::Scroll => Some(("Scroll by", div().flex().flex_wrap().gap_1().children(ScrollWith::ALL.into_iter().filter(|s| *s != ScrollWith::Off).enumerate()
                .map(|(k, s)| Button::new(("lesson-scroll", k)).small().label(s.name())
                    .map(|b| if s == config.controls.scroll_with { b.primary() } else { b.outline() }).disabled(locked)
                    .on_click(cx.listener(move |me, _, _, cx| me.change_controls(cx, |c| c.scroll_with = s)))))
                .into_any_element())),
            Step::TurnOn | Step::Cursor | Step::TurnOff => None,
        };
        let what = match what {
            Some((label, control)) => div().flex().flex_col().items_start().gap_2().pt_4().border_t_1().border_color(border)
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(label)).child(control),
            None => div().pt_4().border_t_1().border_color(border).text_sm().text_color(muted).child("A different gesture can do this: see Controls."),
        };

        let big = scale >= 1.5;
        let title = div().text_size(px(if big { 24.0 } else { 20.0 })).font_weight(FontWeight::SEMIBOLD).child(step.title(&config));
        let demo = demonstration(move |t| step.demo(&demo_config, t), accent, if big { 160.0 } else { 132.0 });
        // Up by the progress, so they're in reach however big the practice screen is.
        let buttons = div().flex().gap_2()
            .child(Button::new("lesson-back").outline().label("Back").disabled(i == 0).on_click(cx.listener(move |me, _, _, cx| me.start_lesson(i.saturating_sub(1), cx))))
            .child(Button::new("lesson-next").label(if done { "Next" } else { "Skip" }).map(|b| if done { b.primary() } else { b.ghost() })
                .on_click(cx.listener(move |me, _, _, cx| me.start_lesson(i + 1, cx))));
        let top = div().flex().items_center().justify_between().child(progress).child(buttons);
        page.child(card().child(top).child(title).child(demo).child(status).child(self.stage.clone()).child(what))
            .into_any_element()
    }
}

/// The practice screen: a pretend cursor, buttons and page that only gestures move.
pub struct Stage {
    engine: Entity<Engine>,
    /// How much bigger than its usual size the practice screen is drawn, to fill a big window.
    pub scale: f32,
    /// A real text box, for set-up dictation to paste into.
    input: Entity<InputState>,
    _sub: Subscription,
}
impl Stage {
    pub fn new(engine: Entity<Engine>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&engine, |_, _, cx| cx.notify()).detach();
        let input = cx.new(|cx| InputState::new(window, cx));
        let _sub = cx.subscribe(&input, |me: &mut Stage, input, e: &InputEvent, cx| if matches!(e, InputEvent::Change) {
            let text = input.read(cx).value().to_string();
            me.engine.update(cx, |e, cx| { let now = e.now; if let Some(p) = e.practice.as_mut() { p.typed(text, now) } cx.notify() });
        });
        Stage { engine, scale: 1.0, input, _sub }
    }
}

impl Render for Stage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let k = self.scale;
        let at = |x: f32, y: f32, w: f32, h: f32| div().absolute().left(px(k * (x - w / 2.0))).top(px(k * (y - h / 2.0))).w(px(k * w)).h(px(k * h));
        // Keep the real text box showing the same text as the practice screen, which gestures also edit.
        let shown = self.engine.read(cx).practice.as_ref().filter(|p| p.real_dictation).map(|p| (p.text.clone(), p.listening));
        if let Some((text, listening)) = shown {
            if self.input.read(cx).value().as_ref() != text { self.input.update(cx, |i, cx| i.set_value(text, window, cx)) }
            if listening && !self.input.read(cx).focus_handle(cx).is_focused(window) { self.input.update(cx, |i, cx| i.focus(window, cx)) }
        }
        let t = cx.theme();
        let (muted, border, accent, fg, bg, danger) = (t.muted_foreground, t.border, t.primary, t.foreground, t.secondary, t.danger);
        let engine = self.engine.read(cx);
        let Some(pr) = engine.practice.as_ref() else { return div().into_any_element() };
        let awake = engine.ctl.rec.awake;
        let now = pr.now;
        let mut area = div().relative().w(px(k * p::W)).h(px(k * p::H)).flex_none().rounded_lg().overflow_hidden().bg(bg).border_1().border_color(border);
        let (cx_, cy_) = pr.cursor;
        let mut cursor = true;
        match pr.task {
            Task::Light => {
                cursor = false;
                area = area.child(div().size_full().flex().flex_col().items_center().justify_center().gap_3()
                    .child(div().size(px(k * 72.0)).rounded_full().border_2().border_color(if awake { accent } else { border })
                        .bg(if awake { accent } else { muted.opacity(0.15) }))
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(if awake { fg } else { muted })
                        .child(if awake { "Gestures are on" } else { "Gestures are off" })));
            }
            Task::Reach => {
                if pr.letting_go() {
                    area = area.child(div().absolute().inset_0().flex().items_center().justify_center()
                        .child(div().px_4().py_2().rounded_lg().bg(t.popover.opacity(0.9)).border_1().border_color(accent)
                            .text_color(accent).text_lg().font_weight(FontWeight::SEMIBOLD).child("Now unpinch")));
                } else if !pr.finished {
                    let (x, y) = pr.spot();
                    let held = pr.over_since.map_or(0.0, |s| ((now - s) / 0.3).min(1.0) as f32);
                    let r = p::TARGET_R * 2.0;
                    area = area.child(at(x, y, r, r).rounded_full().border_2().border_color(accent).bg(accent.opacity(0.15 + 0.6 * held)));
                }
            }
            Task::Press => {
                if !pr.finished {
                    let (x, y) = pr.spot();
                    let over = pr.on_button();
                    area = area.child(at(x, y, p::BUTTON.0, p::BUTTON.1).rounded_md().flex().items_center().justify_center()
                        .text_sm().font_weight(FontWeight::MEDIUM).border_1().border_color(accent)
                        .bg(if over { accent } else { accent.opacity(0.12) }).text_color(if over { t.primary_foreground } else { fg })
                        .child("Click me"));
                }
            }
            Task::Menu => {
                let over = pr.on_file();
                area = area.child(at(p::FILE.0, p::FILE.1, p::FILE_SIZE.0, p::FILE_SIZE.1).rounded_md().flex().flex_col().items_center().justify_center().gap_1()
                    .bg(if over { accent.opacity(0.18) } else { gpui::transparent_black() })
                    .child(div().w(px(k * 36.0)).h(px(k * 44.0)).rounded_sm().bg(fg.opacity(0.85)))
                    .child(div().text_xs().child("Notes.txt")));
                if let Some((mx, my)) = pr.menu {
                    let item = |s: &'static str| div().px_3().py_1().text_sm().child(s);
                    area = area.child(div().absolute().left(px(k * mx.min(p::W - 150.0))).top(px(k * my.min(p::H - 100.0))).w(px(140.0)).py_1()
                        .rounded_md().bg(t.popover).border_1().border_color(border).shadow_md()
                        .child(item("Open")).child(item("Rename")).child(item("Move to Trash")));
                }
            }
            Task::Scroll => {
                cursor = false;
                let line = |w: f32| div().h(px(8.0)).w(relative(w)).rounded_full().bg(muted.opacity(0.35));
                let mut page = div().absolute().left_0().top(px(-k * pr.scroll)).w_full().h(px(k * p::PAGE)).flex().flex_col().gap_3().p_6()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("A long page"))
                    .child(div().text_sm().text_color(muted).child("Point up or down to scroll. The farther you point, the faster it goes."));
                for k in 0..40 { page = page.child(line([0.92, 0.85, 0.97, 0.6][k % 4])) }
                page = page.child(div().mt_auto().py_4().flex().justify_center().text_color(accent).font_weight(FontWeight::SEMIBOLD).child("You made it to the bottom. Now scroll up."));
                let share = pr.scroll / pr.bottom();
                area = area.child(page)
                    .when(pr.at_bottom && !pr.finished, |a| a.child(div().absolute().top_3().left_0().right_0().flex().justify_center()
                        .child(div().px_4().py_2().rounded_lg().bg(t.popover.opacity(0.92)).border_1().border_color(accent)
                            .text_color(accent).text_lg().font_weight(FontWeight::SEMIBOLD).child("Now scroll up ↑"))))
                    .child(div().absolute().right_1().top(px(k * (4.0 + share * (p::H - 48.0)))).w(px(4.0)).h(px(40.0)).rounded_full().bg(muted.opacity(0.6)));
            }
            Task::Act if pr.scene(&engine.ctl.config) != Scene::Text => {
                cursor = false;
                let last = pr.did.last().filter(|(_, when)| now - when < 2.5);
                match pr.scene(&engine.ctl.config) {
                    Scene::Desktops => {
                        let pos = pr.desktop_at();
                        const HUES: [f32; 3] = [0.58, 0.76, 0.07];
                        for n in 0..p::DESKTOPS {
                            let window = |x: f32, y: f32, w: f32, h: f32| div().absolute().left(px(k * x)).top(px(k * y)).w(px(k * w)).h(px(k * h)).rounded_md()
                                .bg(hsla(0.0, 0.0, 0.96, 0.92)).shadow_md().child(div().h(px(14.0)).rounded_t_md().bg(hsla(0.0, 0.0, 0.82, 1.0)));
                            area = area.child(div().absolute().top_0().left(px(k * (n as f32 - pos) * p::W)).w(px(k * p::W)).h(px(k * p::H))
                                .bg(hsla(HUES[n], 0.45, 0.32, 1.0))
                                .child(window(36.0 + 30.0 * n as f32, 46.0, 150.0, 100.0))
                                .child(window(250.0 - 40.0 * n as f32, 90.0, 140.0, 90.0))
                                .child(div().absolute().inset_0().flex().items_center().justify_center()
                                    .child(div().px_4().py_1().rounded_lg().bg(hsla(0.0, 0.0, 0.0, 0.45)).text_color(gpui::white())
                                        .text_size(px(k * 26.0)).font_weight(FontWeight::BOLD).child(format!("Desktop {}", n + 1)))));
                        }
                        // Which desktop, as dots along the top.
                        area = area.child(div().absolute().top_2().left_0().right_0().flex().justify_center().gap_1p5()
                            .children((0..p::DESKTOPS).map(|n| div().size(px(7.0)).rounded_full()
                                .bg(if n == pr.desktop { gpui::white() } else { hsla(0.0, 0.0, 1.0, 0.4) }))));
                    }
                    Scene::Tabs => {
                        let tabs = div().flex().gap_1().px_2().pt_2().bg(t.muted.opacity(0.6)).children(p::TABS.iter().enumerate().map(|(k, name)| {
                            let on = k == pr.tab;
                            div().px_3().py_1().rounded_t_md().text_xs().bg(if on { t.background } else { gpui::transparent_black() })
                                .text_color(if on { fg } else { muted }).font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).child(*name)
                        }));
                        let line = |w: f32| div().h(px(8.0)).w(relative(w)).rounded_full().bg(muted.opacity(0.3));
                        area = area.child(div().absolute().inset_0().flex().flex_col().child(tabs)
                            .child(div().flex_1().bg(t.background).p_5().flex().flex_col().gap_3()
                                .child(div().text_size(px(k * 24.0)).font_weight(FontWeight::BOLD).child(p::TABS[pr.tab]))
                                .child(line(0.9)).child(line(0.75)).child(line(0.82))));
                    }
                    _ => {
                        // What the gesture did, large, as it happens.
                        let inner = match last {
                            Some((what, _)) => div().px_6().py_4().rounded_xl().bg(t.popover).border_1().border_color(accent).shadow_lg()
                                .text_size(px(k * 22.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(what.clone()),
                            None => div().text_sm().text_color(muted).child("Do the gesture to see what it does."),
                        };
                        area = area.child(div().absolute().inset_0().flex().items_center().justify_center().child(inner));
                    }
                }
                if let Some((what, _)) = last.filter(|_| pr.scene(&engine.ctl.config) != Scene::Other) {
                    area = area.child(div().absolute().bottom_3().left_0().right_0().flex().justify_center()
                        .child(div().px_3().py_1().rounded_md().text_sm().bg(hsla(0.0, 0.0, 0.0, 0.6)).text_color(gpui::white()).child(what.clone())));
                }
            }
            Task::Act => {
                cursor = false;
                let text = if pr.text.is_empty() { div().text_color(muted).child("(empty)") }
                    else { div().px_0p5().rounded_sm().when(pr.selected, |d| d.bg(accent.opacity(0.35))).child(pr.text.clone()) };
                let mut chat = div().absolute().left_4().top_4().right_4().flex().flex_col().gap_2();
                for s in &pr.sent {
                    chat = chat.child(div().flex().justify_end().child(div().px_3().py_1().rounded_lg().bg(accent).text_color(t.primary_foreground).text_sm().child(s.clone())));
                }
                let listening = div().text_xs().text_color(accent).font_weight(FontWeight::MEDIUM).child("● Listening");
                chat = if pr.real_dictation {
                    // Real dictation pastes here, into a real text box.
                    chat.child(div().flex().items_center().gap_2().p_0p5().rounded_md().when(pr.selected, |d| d.bg(accent.opacity(0.35)))
                        .child(div().flex_1().min_w_0().child(Input::new(&self.input)))
                        .when(pr.listening, |d| d.child(listening)))
                } else {
                    chat.child(div().flex().items_center().gap_2().px_3().py_2().rounded_md().border_1().border_color(if pr.listening { accent } else { border }).bg(t.background)
                        .child(div().flex_1().min_w_0().flex().text_sm().child(text).child(div().w(px(1.5)).h(px(16.0)).bg(fg)))
                        .when(pr.listening, |d| d.child(listening)))
                };
                let mut chips = div().absolute().left_4().bottom_3().right_4().flex().flex_wrap().gap_2();
                for (k, (what, when)) in pr.did.iter().enumerate() {
                    let fresh = k + 1 == pr.did.len() && now - when < 2.0;
                    chips = chips.child(div().px_2().py_0p5().rounded_md().text_xs().border_1()
                        .border_color(if fresh { accent } else { border }).bg(if fresh { accent.opacity(0.2) } else { gpui::transparent_black() })
                        .text_color(if fresh { fg } else { muted }).child(what.clone()));
                }
                if pr.did.is_empty() { chips = chips.child(div().text_xs().text_color(muted).child("What your gestures do shows up here.")) }
                area = area.child(chat).child(chips);
            }
        }
        for r in &pr.ripples {
            let age = ((now - r.at) / 0.8) as f32;
            let d = 14.0 + 46.0 * age;
            let c = if r.hit { accent } else if r.right { muted } else { danger };
            area = area.child(at(r.x, r.y, d, d).rounded_full().border_2().border_color(c.opacity(1.0 - age)));
        }
        if cursor && pr.complete.is_none() {
            let c = 16.0 / k.sqrt(); // grows more slowly than the screen
            area = area.child(at(cx_, cy_, c, c).rounded_full().border_2().border_color(gpui::white()).bg(accent).shadow_md());
        }
        if let Some(what) = &pr.complete {
            // What just happened, over a dimmed screen so what changed still shows through.
            area = area.child(div().absolute().inset_0().bg(t.background.opacity(0.6)).flex().items_center().justify_center()
                .child(div().max_w(px(k * p::W - 64.0)).flex().flex_col().items_center().gap_2().px_6().py_4().rounded_lg()
                    .bg(t.popover).border_1().border_color(accent).shadow_lg()
                    .child(div().flex().items_center().gap_2().text_color(accent).text_lg().font_weight(FontWeight::SEMIBOLD)
                        .child(div().size(px(26.0)).rounded_full().bg(accent).text_color(t.primary_foreground).flex().items_center().justify_center().text_sm().child("✓"))
                        .child("Complete"))
                    .child(div().text_sm().text_center().child(what.clone()))));
        }
        div().flex().flex_col().gap_1()
            .child(area)
            .child(div().text_xs().text_color(muted).child(match pr.real_dictation {
                true if pr.task == Task::Act => "Practice screen: only your hands move things here. Dictation is real, so what you say lands in the text box.",
                _ => "Practice screen: only your hands move things here, not the mouse or trackpad.",
            }))
            .into_any_element()
    }
}
