//! Fitting gestures to you, on the Tutorial page: do each one a few times and a few everyday movements,
//! look over what came of it, and keep it or not.
use super::{Editor, Editing, Tab};
use crate::engine::{CameraState, Mode};
use crate::hud::demonstration;
use crate::style::{group, page_head};
use gesture_core::fit::{self, Ask, Fit};
use gesture_core::recognizer::Event;
use gpui::{prelude::*, *};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Disableable, Sizable};

impl Editor {
    /// Shows the page, without starting.
    pub(super) fn open_fitting(&mut self, cx: &mut Context<Self>) {
        self.open_tab(Tab::Tutorial, cx);
        self.fitting = true;
        self.editing = Editing::None;
        self.engine.update(cx, |e, cx| e.set_mode(Mode::Normal, cx));
        cx.notify();
    }
    fn close_fitting(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.engine.update(cx, |e, cx| e.drop_fit(cx));
        self.open_tab(tab, cx);
    }

    pub(super) fn fitting_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border, accent, warn) = (t.muted_foreground, t.border, t.primary, t.warning);
        let engine = self.engine.read(cx);
        let config = engine.ctl.config.clone();
        let ready = engine.camera == CameraState::On && engine.config_error.is_none();
        let card = || div().flex().flex_col().gap_4().p_5().border_1().border_color(border).rounded_lg();
        let big = |s: String| div().text_size(px(20.0)).font_weight(FontWeight::SEMIBOLD).child(s);
        let page = div().flex().flex_col().gap_6().max_w(px(700.0))
            .child(div().flex().child(Button::new("fit-back").small().ghost().label("‹ Tuning").on_click(cx.listener(|me, _, _, cx| me.close_fitting(Tab::Tuning, cx)))))
            .child(page_head("Fit gestures to you", "Do each gesture a few times, your own way, and a few everyday movements that shouldn't count. \
                The app then fits its limits to your hand, your speed and where you sit.", muted));

        if let Mode::Fit(f) = &engine.mode && let Some(ask) = f.ask() {
            let steps = f.steps().len();
            let i = f.step();
            let progress = div().flex().items_center().gap_3()
                .child(div().text_sm().text_color(muted).child(format!("Step {} of {steps}", i + 1)))
                .child(div().flex().gap_1().children((0..steps).map(|k| div().w(px(16.0)).h(px(4.0)).rounded_full()
                    .bg(if k < i { accent } else if k == i { accent.opacity(0.45) } else { border }))));
            let buttons = div().flex().gap_2()
                .child(Button::new("fit-skip").ghost().label("Skip").on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.change_fitting(cx, |f| f.skip())))))
                .child(Button::new("fit-enough").outline().label("Finish here").on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.change_fitting(cx, |f| f.stop_here())))))
                .child(Button::new("fit-cancel").ghost().label("Cancel").on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.drop_fit(cx)))));
            let demo_config = config.clone();
            let shows = ask.demo(&config, 0.0).is_some();
            let body = if shows {
                demonstration(move |t| ask.demo(&demo_config, t).unwrap_or_else(|| gesture_core::demo::basic(gesture_core::demo::Basic::Cursor, t)), accent, 160.0).into_any_element()
            } else {
                div().flex().flex_col().gap_2().child(div().child(ask.how()))
                    .child(div().text_sm().text_color(muted).child("Not a gesture: do it the way you always do. You have 5 seconds after the high beep.")).into_any_element()
            };
            let (done, need) = (f.count(), ask.tries());
            let capturing = f.capturing();
            let tries = div().flex().items_center().gap_2()
                .children((0..need).map(|k| div().size(px(22.0)).rounded_full().flex().items_center().justify_center().text_xs().border_1()
                    .border_color(if k < done { accent } else { border })
                    .when(k < done, |d| d.bg(accent).text_color(t.primary_foreground).child("✓"))
                    .when(k >= done, |d| d.text_color(muted).child(format!("{}", k + 1)))))
                .child(div().font_weight(FontWeight::MEDIUM).text_color(if capturing { t.danger } else { muted })
                    .child(if capturing { "●  Now" } else if f.first() { "Get ready: two beeps, then a high one" } else { "Again at the next high beep" }));
            return page.child(card()
                .child(div().flex().items_center().justify_between().child(progress).child(buttons))
                .children(f.gave_up().map(|a| div().text_sm().text_color(warn).child(format!("{} didn't come through, so it stays as it was. You can do it over at the end.", a.title()))))
                .child(big(ask.title())).child(body).child(tries)
                .children(f.problem().map(|p| div().text_color(warn).font_weight(FontWeight::MEDIUM).child(format!("{p}. Let's do that one again.")))))
                .into_any_element();
        }

        if let Some((f, o)) = &engine.fitted {
            let nothing = o.fit == config.fit;
            let (s, n) = (o.standard, o.fitted);
            let score = |label: &'static str, was: usize, is: usize, of: usize| (of > 0).then(|| div().flex().items_center().gap_4().px_4().py_2p5()
                .child(div().flex_1().child(label))
                .child(div().w(px(130.0)).text_sm().text_color(muted).child(format!("Standard: {was} of {of}")))
                .child(div().w(px(110.0)).text_sm().font_weight(FontWeight::MEDIUM).child(format!("Yours: {is} of {of}"))).into_any_element());
            let scores: Vec<AnyElement> = [score("Your swipes that counted", s.caught, n.caught, s.swipes),
                score("Everyday movements taken for a gesture", s.fooled, n.fooled, s.everyday)].into_iter().flatten().collect();
            let last = engine.last.and_then(|(e, at)| match e { Event::Do(g) if at.elapsed().as_secs() < 4 => Some(config.gesture_name(g)), _ => None });
            let again = div().flex().flex_wrap().gap_1().children(f.steps().iter().enumerate().map(|(i, a)| {
                let recorded = f.count_of(*a) > 0;
                Button::new(("fit-redo", i)).xsmall().outline().label(format!("{}{}", a.title(), if recorded { "" } else { " (skipped)" })).disabled(!ready)
                    .on_click(cx.listener(move |me, _, _, cx| me.engine.update(cx, |e, cx| e.redo_fit(i, cx))))
            }));
            let keep = o.fit.clone();
            return page.child(card()
                .child(big(if nothing { "The limits you have already suit you".into() } else { "Here's what fits you".into() }))
                .children((!scores.is_empty()).then(|| group("On what you just recorded", None, scores, border, muted)))
                .children((!o.lines.is_empty()).then(|| limits_table(&o.lines, border, muted)))
                .child(div().flex().flex_col().gap_1()
                    .child(div().font_weight(FontWeight::MEDIUM).child("Try it now"))
                    .child(div().text_sm().text_color(muted).child("Swipe, then scratch your face. These limits are on, and nothing happens on your computer yet."))
                    .child(div().text_color(if last.is_some() { accent } else { muted }).child(last.map_or("Nothing seen".to_string(), |l| format!("Seen: {l}")))))
                .child(div().flex().flex_col().gap_2().child(div().font_weight(FontWeight::MEDIUM).child("Do one over")).child(again))
                .child(div().text_sm().text_color(muted).child("Keeping it saves only these numbers. The recorded hand positions are forgotten as soon as you leave this page."))
                .child(div().flex().gap_2()
                    .child(Button::new("fit-keep").primary().label("Keep it").disabled(nothing).on_click(cx.listener(move |me, _, _, cx| {
                        let fit = keep.clone();
                        me.engine.update(cx, |e, cx| e.keep_fit(fit, cx));
                        me.close_fitting(Tab::Tuning, cx);
                    })))
                    .child(Button::new("fit-again").outline().label("Record all again").disabled(!ready).on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.start_fitting(cx)))))
                    .child(Button::new("fit-drop").ghost().label("Discard").on_click(cx.listener(|me, _, _, cx| me.close_fitting(Tab::Tuning, cx))))))
                .into_any_element();
        }

        let steps = fit::steps(&config);
        let named = |yes: bool| steps.iter().filter(|a| matches!(a, Ask::Everyday(_)) == yes).map(|a| a.title()).collect::<Vec<_>>().join(", ");
        let line = |title: &'static str, text: String| div().flex().flex_col().gap_0p5().child(div().font_weight(FontWeight::MEDIUM).child(title)).child(div().text_sm().text_color(muted).child(text));
        page.child(card()
            .child(line("Your gestures", format!("{}. Swipes three times each, the rest twice.", named(false))))
            .child(line("Not gestures", format!("{}. These teach it what to leave alone.", named(true))))
            .child(line("What is kept", "A few numbers, such as how far and how fast you swipe, in this app's settings on this computer. No pictures, and not the recorded movements either. You can redo or reset it any time under Tuning.".into()))
            .when(steps.contains(&fit::REST) || steps.contains(&Ask::Turn), |d| d.child(line("Only one thing to add?", "Record just how far your hand turns comfortably to move the cursor, or resting your chin on your hand if that sets something off. Each takes about 20 seconds, and everything you fitted before stays.".into())))
            .child(line("How it goes", "It takes about two minutes. Beeps tell you when, so you can look at your hands. If one goes wrong, it says why and asks for that one again. While it runs, gestures do nothing.".into()))
            .child(div().flex().flex_wrap().items_center().gap_3()
                .child(Button::new("fit-start").primary().label("Start").disabled(!ready || steps.is_empty()).on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.start_fitting(cx)))))
                .when(steps.contains(&Ask::Turn), |d| d.child(Button::new("fit-turn").outline().label("Only turn your hand").disabled(!ready)
                    .on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.start_fitting_just(Ask::Turn, cx))))))
                .when(steps.contains(&fit::REST), |d| d.child(Button::new("fit-rest").outline().label("Only rest your chin").disabled(!ready)
                    .on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.start_fitting_just(fit::REST, cx))))))
                .when(!ready, |d| d.child(div().text_sm().text_color(muted).child("Turn on the camera first (on the right).")))))
            .into_any_element()
    }

    /// The box on the Tuning page: start it, see what's stored, redo or reset it.
    pub(super) fn fitted_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let engine = self.engine.read(cx);
        let locked = engine.config_error.is_some();
        let config = &engine.ctl.config;
        let on = !config.fit.is_empty();
        let lines = fit::describe(config, &config.fit);
        let top = div().flex().items_center().gap_2().px_4().py_3()
            .child(div().flex_1().min_w_0().child(if on { "Fitted to you" } else { "Standard limits, the same for everyone" }))
            .child(Button::new("fit-open").map(|b| if on { b.outline() } else { b.primary() }).label(if on { "Record again" } else { "Fit gestures to me" }).disabled(locked)
                .on_click(cx.listener(|me, _, _, cx| me.open_fitting(cx))))
            .when(on, |d| d.child(Button::new("fit-reset").ghost().label("Reset").disabled(locked)
                .on_click(cx.listener(|me, _, _, cx| me.engine.update(cx, |e, cx| e.keep_fit(Fit::default(), cx))))));
        let mut rows = vec![top.into_any_element()];
        rows.extend(lines.iter().map(|l| limit_row(l, muted)));
        group("Fitted to you", Some("Do your gestures and a few everyday movements, and the limits move to suit you. Only the numbers shown here are stored, on this computer."), rows, border, muted).into_any_element()
    }
}

fn limit_row((what, standard, yours): &(String, String, String), muted: Hsla) -> AnyElement {
    div().flex().items_center().gap_4().px_4().py_1p5().text_sm()
        .child(div().flex_1().min_w_0().child(what.clone()))
        .child(div().w(px(170.0)).text_color(muted).child(format!("Standard {standard}")))
        .child(div().w(px(120.0)).font_weight(FontWeight::MEDIUM).child(yours.clone())).into_any_element()
}
fn limits_table(lines: &[(String, String, String)], border: Hsla, muted: Hsla) -> Div {
    group("Limits that change", None, lines.iter().map(|l| limit_row(l, muted)).collect(), border, muted)
}
