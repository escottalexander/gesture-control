//! The floating panel above every app, and the drawing of your hands and face.
use crate::engine::Engine;
use gesture_core::controller::State;
use gesture_core::demo::Demo;
use gesture_core::hand3d::{Mark, Solid};
use gesture_core::poses::{BONES, Face, Hand, Point, Scene};
use gpui::{prelude::*, *};

pub const WIDTH: f32 = 460.0;
const HEIGHT: f32 = 680.0;

pub fn state_color(state: State) -> Hsla {
    rgb(match state { State::Asleep => 0x8a9693, State::Awake => crate::style::TEAL, State::Recording => 0xff5a52, State::Busy => 0xf2b544 }).into()
}

/// Line drawings, so you can see what is in view. Never a camera picture.
pub fn drawing(scene: &Scene, color: Hsla, face: bool) -> impl IntoElement { paint(scene_shapes(scene, color, face)) }

fn scene_shapes(scene: &Scene, color: Hsla, face: bool) -> Shapes {
    let line = |pts: &[Point], aspect: f32, ids: &[usize]| ids.iter().filter_map(|&i| pts.get(i)).map(|p| (p.0 / aspect, p.1)).collect::<Vec<_>>();
    let hand = |h: &Hand| BONES.iter().map(|(a, b)| line(&h.pts, h.aspect, &[*a, *b])).collect::<Vec<_>>();
    let mut shapes = vec![];
    if let Some(f) = scene.face.as_ref().filter(|_| face) { shapes.extend(face_shapes(f, color, |ids| line(&f.pts, f.aspect, ids), 1.0)) }
    if let Some(h) = &scene.other { shapes.push((hand(h), color.opacity(0.6), 2.0)) }
    if let Some(h) = &scene.hand { shapes.push((hand(h), color, 2.0)) }
    shapes
}

/// Plays back a recorded try over and over. The part that was kept is bright; the cut parts are dim.
pub fn replay(clip: std::rc::Rc<Vec<Scene>>, kept: (usize, usize), color: Hsla) -> impl IntoElement {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    canvas(|_, _, _| (), move |b, _, window, _| {
        if clip.is_empty() { return }
        let t = START.get_or_init(std::time::Instant::now).elapsed().as_secs_f32();
        let i = ((t * 30.0) as usize) % (clip.len() + 15); // a short pause before it repeats
        let i = i.min(clip.len() - 1);
        let inside = (kept.0..=kept.1).contains(&i);
        stroke(window, b, &scene_shapes(&clip[i], if inside { color } else { color.opacity(0.3) }, true));
        window.request_animation_frame();
    }).size_full()
}

pub type Shapes = Vec<(Vec<Vec<Point>>, Hsla, f32)>;
fn face_shapes(face: &Face, color: Hsla, place: impl Fn(&[usize]) -> Vec<Point>, width: f32) -> Shapes {
    let (mut calm, mut moving) = (vec![], vec![]);
    for (ids, active) in face.outlines() { if active { moving.push(place(ids)) } else { calm.push(place(ids)) } }
    vec![(calm, hsla(0.0, 0.0, 1.0, 0.55), width), (moving, color, width * 2.0)]
}

/// Draws the lines into the box: coordinates run from 0 to 1 across it.
pub fn paint(shapes: Shapes) -> impl IntoElement {
    canvas(|_, _, _| (), move |b, _, window, _| stroke(window, b, &shapes)).size_full()
}
fn stroke(window: &mut Window, b: Bounds<Pixels>, shapes: &Shapes) {
    let at = |p: &Point| point(b.origin.x + b.size.width * p.0.clamp(0.0, 1.0), b.origin.y + b.size.height * p.1.clamp(0.0, 1.0));
    for (lines, color, width) in shapes {
        let mut path = PathBuilder::stroke(px(*width));
        for l in lines.iter().filter(|l: &&Vec<Point>| l.len() > 1) {
            path.move_to(at(&l[0]));
            for p in &l[1..] { path.line_to(at(p)) }
        }
        if let Ok(p) = path.build() { window.paint_path(p, *color) }
    }
}

/// A hand drawn as a shape: a filled palm, and each finger a thick rounded line with a dark edge,
/// nearer parts over farther ones.
fn solid(window: &mut Window, b: Bounds<Pixels>, hand: &Solid, color: Hsla) {
    let at = |p: &Point| point(b.origin.x + b.size.width * p.0, b.origin.y + b.size.height * p.1);
    let edge: Hsla = rgb(crate::style::INK).into();
    let palm_fill = hsla(color.h, color.s * 0.45, 0.22, 1.0);
    let dot = |window: &mut Window, c: &Point, r: Pixels, fill: Hsla| {
        let mut path = PathBuilder::fill();
        let centre = at(c);
        for k in 0..=16 {
            let a = std::f32::consts::TAU * k as f32 / 16.0;
            let q = point(centre.x + r * a.cos(), centre.y + r * a.sin());
            if k == 0 { path.move_to(q) } else { path.line_to(q) }
        }
        if let Ok(p) = path.build() { window.paint_path(p, fill) }
    };
    let line = |window: &mut Window, pts: &[Point], w: Pixels, fill: Hsla| {
        let mut path = PathBuilder::stroke(w);
        path.move_to(at(&pts[0]));
        for p in &pts[1..] { path.line_to(at(p)) }
        if let Ok(p) = path.build() { window.paint_path(p, fill) }
        // Rounded ends and joints.
        for p in pts { dot(window, p, w / 2.0, fill) }
    };
    let width = b.size.width.min(b.size.height);
    for mark in hand.marks() {
        match mark {
            Mark::Palm(pts) => {
                let mut path = PathBuilder::fill();
                path.move_to(at(&pts[0]));
                for p in &pts[1..] { path.line_to(at(p)) }
                path.close();
                if let Ok(p) = path.build() { window.paint_path(p, palm_fill) }
                let mut outline = pts.clone();
                outline.push(pts[0]);
                let mut path = PathBuilder::stroke(px(1.5));
                path.move_to(at(&outline[0]));
                for p in &outline[1..] { path.line_to(at(p)) }
                if let Ok(p) = path.build() { window.paint_path(p, color) }
            }
            Mark::Finger(pts, w, near) => {
                let w = width * w;
                line(window, &pts, w + px(3.0), edge);
                line(window, &pts, w, if near > 0.5 { color } else { hsla(color.h, color.s, color.l * 0.82, 1.0) });
            }
        }
    }
}

/// A looping line-drawing of how to do something, in a square, with its sentence underneath.
pub fn demonstration(make: impl Fn(f32) -> Demo + 'static, color: Hsla, side: f32) -> impl IntoElement {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let caption = make(0.0).caption;
    div().flex().items_center().gap_3()
        .child(div().flex_none().w(px(side)).h(px(side)).rounded_md().overflow_hidden().bg(rgb(crate::style::INK))
            .child(canvas(|_, _, _| (), move |b, _, window, _| {
                let t = START.get_or_init(std::time::Instant::now).elapsed().as_secs_f32();
                let d = make(t);
                // A square in the middle of the box, so hands keep their shape.
                let side = b.size.width.min(b.size.height);
                let square = Bounds { origin: point(b.origin.x + (b.size.width - side) / 2.0, b.origin.y + (b.size.height - side) / 2.0), size: size(side, side) };
                stroke(window, square, &vec![(d.faint, hsla(0.0, 0.0, 1.0, 0.35), 1.5)]);
                for h in &d.hands { solid(window, square, h, color) }
                window.request_animation_frame();
            }).size_full()))
        .child(div().flex_1().min_w_0().text_sm().child(caption))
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

/// The panel shows on every desktop and lets clicks through to what's under it.
#[cfg(target_os = "macos")]
fn let_clicks_through(window: &Window) {
    use objc2_app_kit::{NSView, NSWindowCollectionBehavior};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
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
#[cfg(target_os = "windows")]
fn let_clicks_through(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
    let hwnd = h.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    // SAFETY: GPUI gives a live window handle, and this runs on its thread.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | (WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST) as isize);
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}
/// Linux window managers decide for themselves; the panel is a pop-up, which most keep on top.
#[cfg(target_os = "linux")]
fn let_clicks_through(_window: &Window) {}

impl Render for Hud {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let engine = self.engine.read(cx);
        if !engine.ctl.config.show_panel && !engine.ctl.showing_help() { return div() }
        let Some(v) = engine.view() else { return div() };
        let color = state_color(v.state);
        let pose = seeing(&engine.scene);
        let line_size = px(if v.lines.len() > 6 { 13.0 } else { 15.0 });
        let panel = div().flex().gap_3().p_3p5().w_full().rounded(px(16.0)).bg(rgba(0x111917f0)).text_color(white())
            .child(
                div().relative().flex_none().w(px(120.0)).h(px(90.0)).rounded_md().overflow_hidden().bg(rgba(0xffffff12))
                    .child(drawing(&engine.scene, color, engine.ctl.config.show_face))
                    .child(div().absolute().bottom_1().left_1p5().text_size(px(11.0)).text_color(rgb(0xd5e2de)).child(pose)),
            )
            .child(
                div().flex().flex_col().flex_1().min_w_0().gap_1()
                    .child(div().flex().items_center().gap_2()
                        .child(div().flex_none().size(px(11.0)).rounded_full().bg(color))
                        .child(div().flex_1().min_w_0().truncate().text_size(px(19.0)).font_weight(FontWeight::SEMIBOLD).child(v.title)))
                    .children(v.lines.into_iter().map(|(text, on)| div().px_1p5().py_0p5().rounded_md().truncate().text_size(line_size)
                        .when(on, |d| d.bg(color.opacity(0.28)).font_weight(FontWeight::MEDIUM)).child(text)))
                    .child(div().text_size(px(13.0)).text_color(rgb(0xc2d0cc)).line_clamp(2).child(v.message)),
            );
        // The window is a fixed size and see-through, so the panel can be only as tall as it needs.
        div().size_full().flex().flex_col().items_start().child(panel)
    }
}
