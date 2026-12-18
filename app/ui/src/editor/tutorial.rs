//! The tutorial page: one gesture at a time, moving on once it's seen.
use super::{Editor, Editing, Scope, Slot, Tab};
use crate::engine::{CameraState, Mode};
use crate::hud::demonstration;
use crate::style::page_head;
use gesture_core::config::{ClickFinger, ScrollWith};
use gesture_core::tutorial::{self, Step};
use gpui::{prelude::*, *};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Sizable};
use std::time::{Duration, Instant};

/// Where you are in the tutorial.
pub struct Lesson { step: usize, since: Instant, done: Option<Instant>, finished: bool }
impl Default for Lesson {
    fn default() -> Self { Lesson { step: 0, since: Instant::now(), done: None, finished: false } }
}

/// How long "Got it" shows before the next step.
const PAUSE: Duration = Duration::from_millis(1300);

impl Editor {
    pub(super) fn open_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == Tab::Tutorial && tab != Tab::Tutorial {
            self.engine.update(cx, |e, cx| e.set_mode(Mode::Normal, cx));
        }
        (self.tab, self.editing) = (tab, Editing::None);
        if tab == Tab::Tutorial { self.start_lesson(0, cx) }
        cx.notify();
    }

    fn start_lesson(&mut self, step: usize, cx: &mut Context<Self>) {
        // Gestures are taught for all apps, and nothing they do happens meanwhile.
        (self.scope, self.modified, self.details) = (Scope::Everywhere, false, None);
        if !matches!(self.engine.read(cx).mode, Mode::TryOut(ref id) if id.is_empty()) {
            self.engine.update(cx, |e, cx| e.set_mode(Mode::TryOut(String::new()), cx));
        }
        let steps = tutorial::steps(&self.engine.read(cx).ctl.config);
        self.lesson = Lesson { step, since: Instant::now(), done: None, finished: step >= steps.len() };
        let awake = steps.get(step).is_none_or(|s| s.starts_awake());
        self.engine.update(cx, |e, cx| e.set_awake(awake, cx));
        cx.notify();
    }

    /// Called whenever the engine sees something.
    pub(super) fn check_lesson(&mut self, cx: &mut Context<Self>) {
        if self.tab != Tab::Tutorial || self.lesson.done.is_some() || self.lesson.finished { return }
        let engine = self.engine.read(cx);
        let Some(step) = tutorial::steps(&engine.ctl.config).get(self.lesson.step).copied() else { return };
        let seen = engine.last.is_some_and(|(e, at)| at >= self.lesson.since && step.done_by(&e));
        if !seen { return }
        self.lesson.done = Some(Instant::now());
        let at = self.lesson.step;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |me, cx| if me.tab == Tab::Tutorial && me.lesson.step == at && me.lesson.done.is_some() {
                me.start_lesson(at + 1, cx)
            });
        }).detach();
    }

    pub(super) fn tutorial(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border, accent) = (t.muted_foreground, t.border, t.primary);
        let engine = self.engine.read(cx);
        let config = engine.ctl.config.clone();
        let camera_on = engine.camera == CameraState::On;
        let locked = engine.config_error.is_some();
        let steps = tutorial::steps(&config);
        let head = page_head("Tutorial", "Each step shows a gesture. Do it in front of the camera and the tutorial moves on. \
            Nothing happens on your Mac meanwhile, and you can change what each gesture does as you go.", muted);
        let page = div().flex().flex_col().gap_6().max_w(px(640.0)).child(head);
        let card = || div().flex().flex_col().gap_4().p_5().border_1().border_color(border).rounded_lg();

        if self.lesson.finished || self.lesson.step >= steps.len() {
            return page.child(card()
                .child(div().text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD).child("That's all of them"))
                .child(div().text_sm().text_color(muted).child("Your gestures are on whenever you raise your hand. Everything here can be changed per app under Gestures in."))
                .child(div().flex().gap_2()
                    .child(Button::new("lesson-done").primary().label("See every gesture").on_click(cx.listener(|me, _, _, cx| me.open_tab(Tab::Gestures, cx))))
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
        let status = if done {
            div().text_color(accent).font_weight(FontWeight::MEDIUM).child("✓  Got it")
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

        page.child(card()
            .child(progress)
            .child(div().text_size(px(20.0)).font_weight(FontWeight::SEMIBOLD).child(step.title(&config)))
            .child(demonstration(move |t| step.demo(&demo_config, t), accent, 168.0))
            .child(status)
            .child(what)
            .child(div().flex().gap_2().pt_2()
                .child(Button::new("lesson-back").outline().label("Back").disabled(i == 0).on_click(cx.listener(move |me, _, _, cx| me.start_lesson(i.saturating_sub(1), cx))))
                .child(Button::new("lesson-next").label(if done { "Next" } else { "Skip" }).map(|b| if done { b.primary() } else { b.ghost() })
                    .on_click(cx.listener(move |me, _, _, cx| me.start_lesson(i + 1, cx))))))
            .into_any_element()
    }
}
