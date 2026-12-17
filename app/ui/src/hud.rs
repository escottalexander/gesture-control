//! The floating panel above every app, and the drawing of your hands and face.
use crate::engine::Engine;
use gesture_core::controller::State;
use gesture_core::poses::{BONES, FACE_LINES, Hand, Point, Scene};
use gpui::{prelude::*, *};
use objc2_app_kit::{NSView, NSWindowCollectionBehavior};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub const WIDTH: f32 = 460.0;
const HEIGHT: f32 = 680.0;

pub fn state_color(state: State) -> Hsla {
    rgb(match state { State::Asleep => 0x8c8c99, State::Awake => 0x4dd980, State::Recording => 0xff4d4d, State::Busy => 0xffbf40 }).into()
}

/// Line drawings, so you can see what is in view. Never a camera picture.
pub fn drawing(scene: &Scene, color: Hsla) -> impl IntoElement {
    let line = |pts: &[Point], aspect: f32, ids: &[usize]| ids.iter().filter_map(|&i| pts.get(i)).map(|p| (p.0 / aspect, p.1)).collect::<Vec<_>>();
    let hand = |h: &Hand| BONES.iter().map(|(a, b)| line(&h.pts, h.aspect, &[*a, *b])).collect::<Vec<_>>();
    let mut shapes = vec![];
    if let Some(f) = &scene.face { shapes.push((FACE_LINES.iter().map(|ids| line(&f.pts, f.aspect, ids)).collect(), hsla(0.0, 0.0, 1.0, 0.35), 1.0)) }
    if let Some(h) = &scene.other { shapes.push((hand(h), color.opacity(0.6), 2.0)) }
    if let Some(h) = &scene.hand { shapes.push((hand(h), color, 2.0)) }
    canvas(|_, _, _| (), move |b, _, window, _| {
        let at = |p: &Point| point(b.origin.x + b.size.width * p.0.clamp(0.0, 1.0), b.origin.y + b.size.height * p.1.clamp(0.0, 1.0));
        for (lines, color, width) in shapes {
            let mut path = PathBuilder::stroke(px(width));
            for l in lines.iter().filter(|l: &&Vec<Point>| l.len() > 1) {
                path.move_to(at(&l[0]));
                for p in &l[1..] { path.line_to(at(p)) }
            }
            if let Ok(p) = path.build() { window.paint_path(p, color) }
        }
    }).size_full()
}

/// What is in view, in words.
pub fn seeing(scene: &Scene) -> String {
    match (&scene.hand, &scene.other, &scene.face) {
        (Some(a), Some(b), _) => format!("{} and {}", a.pose.label(), b.pose.label()),
        (Some(h), None, _) | (None, Some(h), _) => h.pose.label().into(),
        (None, None, Some(_)) => "face".into(),
        _ => "nothing in view".into(),
    }
}

pub struct Hud { engine: Entity<Engine> }

impl Hud {
    pub fn open(engine: Entity<Engine>, cx: &mut App) {
        let Some(display) = cx.primary_display() else { return };
        let screen = display.bounds();
        let bounds = Bounds {
            origin: point(screen.origin.x + screen.size.width - px(WIDTH + 16.0), screen.origin.y + px(44.0)),
            size: size(px(WIDTH), px(HEIGHT)),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)), titlebar: None, focus: false, show: true, kind: WindowKind::PopUp,
            is_movable: false, is_resizable: false, is_minimizable: false, inactive_frame_interval: None,
            window_background: WindowBackgroundAppearance::Transparent, ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            let_clicks_through(window);
            cx.new(|cx| {
                cx.observe(&engine, |_, _, cx| cx.notify()).detach();
                Hud { engine }
            })
        });
        cx.spawn(async move |_| if let Err(e) = opened.await { eprintln!("Couldn't open the floating panel: {e}") }).detach();
    }
}

fn let_clicks_through(window: &Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::AppKit(h) = handle.as_raw() else { return };
    // SAFETY: GPUI gives a live NSView, and this runs on the main thread.
    let view: &NSView = unsafe { h.ns_view.cast().as_ref() };
    if let Some(w) = view.window() {
        w.setIgnoresMouseEvents(true);
        w.setHasShadow(false);
        w.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::Stationary);
    }
}

impl Render for Hud {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let engine = self.engine.read(cx);
        let Some(v) = engine.view() else { return div() };
        let color = state_color(v.state);
        let pose = seeing(&engine.scene);
        let line_size = px(if v.lines.len() > 6 { 13.0 } else { 15.0 });
        let panel = div().flex().gap_3().p_3p5().w_full().rounded(px(16.0)).bg(rgba(0x121217f0)).text_color(white())
            .child(
                div().relative().flex_none().w(px(120.0)).h(px(90.0)).rounded_md().overflow_hidden().bg(rgba(0xffffff12))
                    .child(drawing(&engine.scene, color))
                    .child(div().absolute().bottom_1().left_1p5().text_size(px(11.0)).text_color(rgb(0xd9d9e6)).child(pose)),
            )
            .child(
                div().flex().flex_col().flex_1().min_w_0().gap_1()
                    .child(div().flex().items_center().gap_2()
                        .child(div().flex_none().size(px(11.0)).rounded_full().bg(color))
                        .child(div().flex_1().min_w_0().truncate().text_size(px(19.0)).font_weight(FontWeight::SEMIBOLD).child(v.title))
                        .when(engine.ctl.config.practice && matches!(engine.mode, crate::engine::Mode::Normal), |d| d
                            .child(div().flex_none().px_1p5().rounded_sm().bg(rgba(0xffffff1f)).text_size(px(11.0)).child("Practice"))))
                    .children(v.lines.into_iter().map(|(text, on)| div().px_1p5().py_0p5().rounded_md().truncate().text_size(line_size)
                        .when(on, |d| d.bg(color.opacity(0.28)).font_weight(FontWeight::MEDIUM)).child(text)))
                    .children(v.transcript.map(|t| div().text_size(px(15.0)).line_clamp(4).child(format!("“{t}”"))))
                    .child(div().text_size(px(13.0)).text_color(rgb(0xc7c7d4)).line_clamp(2).child(v.message)),
            );
        // The window is a fixed size and see-through, so the panel can be only as tall as it needs.
        div().size_full().flex().flex_col().items_start().child(panel)
    }
}
