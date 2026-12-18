//! Little line-drawing animations of how to do each gesture, with a sentence saying what matters.
//! Drawn in a square box: (0, 0) top left, (1, 1) bottom right, as you see yourself in the preview.
use crate::config::{ClickFinger, Gesture};
use crate::custom::{Custom, Kind, Parts};
use crate::poses::{BONES, Point};

/// One moment of a demonstration.
pub struct Demo {
    /// The hands, drawn bright.
    pub lines: Vec<Vec<Point>>,
    /// A face, and arrows showing the way to move, drawn faint.
    pub faint: Vec<Vec<Point>>,
    pub caption: String,
}

/// The things on the Basics page worth showing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Basic { TurnOn, TurnOff, Cursor, Click(ClickFinger), RightClick, TwoHands }

/// Each demonstration repeats this often, in seconds.
pub const LOOP: f32 = 2.6;

type Shape = [Point; 21];

/// An upright hand, palm towards the camera, in palm lengths around its middle.
/// `fingers` lists those raised: t(humb), i(ndex), m(iddle), r(ing), p(inky).
fn shape(fingers: &str) -> Shape {
    let mut p = [(0.0f32, 0.55f32); 21];
    let knuckles = [(-0.36, -0.4), (-0.12, -0.46), (0.12, -0.44), (0.34, -0.36)];
    let lengths = [0.95, 1.05, 0.98, 0.78];
    let fan = [-0.12, -0.03, 0.05, 0.14];
    for (n, letter) in "imrp".chars().enumerate() {
        let (k, len, lean) = (knuckles[n], lengths[n], fan[n]);
        let joints: [Point; 4] = if fingers.contains(letter) {
            std::array::from_fn(|j| { let f = len * j as f32 / 3.0; (k.0 + lean * f, k.1 - f) })
        } else {
            // Curled: up a little, then folded down over the palm.
            [k, (k.0, k.1 - 0.22), (k.0 + 0.02, k.1 - 0.05), (k.0 + 0.02, k.1 + 0.08)]
        };
        p[5 + 4 * n..9 + 4 * n].copy_from_slice(&joints);
    }
    let thumb = if fingers.contains('t') { [(-0.3, 0.32), (-0.55, 0.12), (-0.75, -0.08), (-0.9, -0.26)] }
        else { [(-0.3, 0.32), (-0.45, 0.1), (-0.32, -0.12), (-0.12, -0.2)] };
    p[1..5].copy_from_slice(&thumb);
    p
}
fn thumb_up() -> Shape {
    let mut p = shape("");
    p[1..5].copy_from_slice(&[(-0.3, 0.2), (-0.45, -0.2), (-0.48, -0.6), (-0.48, -0.95)]);
    p
}
fn upside_down(mut p: Shape) -> Shape { for q in &mut p { q.1 = -q.1 } p }
fn pinch(touch: f32) -> Shape {
    let mut p = shape("mrp");
    // Index bends over to meet the thumb tip.
    (p[6], p[7], p[8]) = ((-0.5, -0.72), (-0.62, -0.78), (-0.66, -0.66));
    (p[3], p[4]) = ((-0.6, -0.3), (-0.66, -0.6));
    // The little finger folds over to where thumb and index meet.
    let folded = [(0.2, -0.62), (-0.1, -0.7), (-0.52, -0.66)];
    for (k, f) in folded.iter().enumerate() { p[18 + k] = lerp(p[18 + k], *f, touch.clamp(0.0, 1.0)) }
    p
}
fn blend(a: &Shape, b: &Shape, f: f32) -> Shape { std::array::from_fn(|i| lerp(a[i], b[i], f)) }
fn lerp(a: Point, b: Point, f: f32) -> Point { (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f) }

/// 0 before `from`, 1 after `to`, smoothly in between.
fn ramp(u: f32, from: f32, to: f32) -> f32 {
    let x = ((u - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn bones(p: &Shape, at: Point, size: f32) -> Vec<Vec<Point>> {
    BONES.iter().map(|&(a, b)| vec![(at.0 + p[a].0 * size, at.1 + p[a].1 * size), (at.0 + p[b].0 * size, at.1 + p[b].1 * size)]).collect()
}
fn arrow(from: Point, to: Point) -> Vec<Vec<Point>> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = dx.hypot(dy).max(1e-4);
    let (ux, uy) = (dx / len, dy / len);
    let head = |turn: f32| (to.0 - 0.06 * (ux * turn.cos() - uy * turn.sin()), to.1 - 0.06 * (uy * turn.cos() + ux * turn.sin()));
    vec![vec![from, to], vec![head(0.5), to, head(-0.5)]]
}
fn simple_face() -> Vec<Vec<Point>> {
    let ring = |c: Point, r: Point, n: usize| (0..=n).map(|k| { let a = std::f32::consts::TAU * k as f32 / n as f32; (c.0 + r.0 * a.cos(), c.1 + r.1 * a.sin()) }).collect();
    vec![ring((0.5, 0.36), (0.17, 0.23), 40), ring((0.43, 0.31), (0.035, 0.018), 16), ring((0.57, 0.31), (0.035, 0.018), 16),
         vec![(0.44, 0.47), (0.5, 0.49), (0.56, 0.47)]]
}
const CHIN: Point = (0.5, 0.59);
const SIZE: f32 = 0.24;

fn swipe(g: Gesture, u: f32) -> Demo {
    let way = match g { Gesture::SwipeLeft => (-1.0, 0.0), Gesture::SwipeRight => (1.0, 0.0), Gesture::SwipeUp => (0.0, -1.0), _ => (0.0, 1.0) };
    let reach = 0.34;
    let start = (0.5 - way.0 * reach / 2.0, 0.6 - way.1 * reach / 2.0);
    let end = (start.0 + way.0 * reach, start.1 + way.1 * reach);
    let at = lerp(start, end, ramp(u, 0.35, 0.52));
    let shown = u < 0.82; // then gone, so it doesn't look like swiping back
    let side = match g { Gesture::SwipeLeft => "left", Gesture::SwipeRight => "right", Gesture::SwipeUp => "up", _ => "down" };
    let stop = if way.1 != 0.0 { ", stopping with your hand still in view" } else { "" };
    Demo {
        lines: if shown { bones(&shape("timrp"), at, SIZE * 0.8) } else { vec![] },
        faint: arrow((start.0, start.1 - 0.25), (end.0, end.1 - 0.25)),
        caption: format!("Sweep your open hand about one and a half hand lengths {side}{stop}. Bring it back curled or out of view."),
    }
}

fn held(p: Shape, u: f32, caption: &str) -> Demo {
    let rise = ramp(u, 0.0, 0.18);
    let at = (0.5, 0.62 + 0.12 * (1.0 - rise));
    Demo { lines: if u < 0.9 { bones(&p, at, SIZE) } else { vec![] }, faint: vec![], caption: caption.into() }
}

/// How to do a gesture. `mine` is your recorded version of it, or the gesture itself if it's yours.
pub fn gesture(g: Gesture, mine: Option<&Custom>, t: f32) -> Demo {
    let u = (t % LOOP) / LOOP;
    if let Some(c) = mine { return custom(c, u) }
    match g {
        Gesture::SwipeLeft | Gesture::SwipeRight | Gesture::SwipeUp | Gesture::SwipeDown => swipe(g, u),
        Gesture::One => held(shape("i"), u, "Raise one finger with your hand upright, flat to the camera and still, for half a second."),
        Gesture::Two => held(shape("im"), u, "Raise two fingers with your hand upright, flat to the camera and still, for half a second."),
        Gesture::ThumbsUp => held(thumb_up(), u, "A thumbs up, held still for a moment."),
        Gesture::ThumbsDown => held(upside_down(thumb_up()), u, "A thumbs down, held still for a moment."),
        Gesture::BothPalms => {
            let rise = 0.12 * (1.0 - ramp(u, 0.0, 0.18));
            let mut lines = bones(&shape("timrp"), (0.28, 0.62 + rise), SIZE * 0.8);
            lines.extend(bones(&shape("timrp"), (0.72, 0.62 + rise), SIZE * 0.8));
            Demo { lines: if u < 0.9 { lines } else { vec![] }, faint: vec![], caption: "Both open hands up together for a moment.".into() }
        }
        Gesture::Chin => {
            let p = shape("i");
            let size = SIZE * 0.6;
            let resting = (CHIN.0 - p[8].0 * size, CHIN.1 - p[8].1 * size);
            let at = lerp((resting.0 + 0.15, resting.1 + 0.08), resting, ramp(u, 0.05, 0.25));
            let at = lerp(at, (resting.0 + 0.15, resting.1 + 0.08), ramp(u, 0.8, 0.95));
            Demo { lines: bones(&p, at, size), faint: simple_face(),
                   caption: "Touch one finger to your chin and talk. Take it away when you're done.".into() }
        }
        Gesture::Custom(_) => Demo { lines: vec![], faint: vec![], caption: "Your own gesture.".into() },
    }
}

/// How to do the things on the Basics page.
pub fn basic(b: Basic, t: f32) -> Demo {
    let u = (t % LOOP) / LOOP;
    let at = (0.5, 0.62);
    match b {
        Basic::TurnOn => held(shape("timrp"), u, "Raise your hand, fingers up, thumb out or alongside, and hold it still for half a second."),
        Basic::TurnOff => {
            let p = blend(&shape("timrp"), &shape(""), ramp(u, 0.35, 0.55));
            Demo { lines: if u < 0.9 { bones(&p, at, SIZE) } else { vec![] }, faint: vec![], caption: "Show an open hand, then curl it into a fist.".into() }
        }
        Basic::Cursor => {
            let a = std::f32::consts::TAU * ramp(u, 0.15, 0.85);
            let here = (at.0 + 0.12 * a.sin(), at.1 - 0.06 * (1.0 - a.cos()));
            Demo { lines: bones(&pinch(0.0), here, SIZE), faint: vec![],
                   caption: "Pinch thumb and index together and move your hand. Let go to stop.".into() }
        }
        Basic::Click(f) => {
            let (p, caption) = match f {
                ClickFinger::Touch => (pinch(ramp(u, 0.35, 0.45) - ramp(u, 0.6, 0.7)),
                                       "While pinching, touch your little finger to the pinch.".to_string()),
                ClickFinger::Off => (pinch(0.0), "Clicking while pinching is off.".to_string()),
                f => {
                    let finger = match f { ClickFinger::Middle => 1, ClickFinger::Ring => 2, _ => 3 };
                    let (up, down) = (pinch(0.0), shape(""));
                    let bend = ramp(u, 0.35, 0.42) - ramp(u, 0.48, 0.55);
                    let mut p = up;
                    for k in 0..4 { let i = 5 + 4 * finger + k; p[i] = lerp(up[i], down[i], bend) }
                    (p, format!("While pinching, flick your {} finger down and back up, quickly.", f.name().trim_start_matches("Flick ").to_lowercase()))
                }
            };
            Demo { lines: bones(&p, at, SIZE), faint: vec![], caption }
        }
        Basic::RightClick => {
            let mut p = pinch(0.0);
            // The middle finger bends down onto where thumb and index meet.
            let bend = ramp(u, 0.35, 0.45) - ramp(u, 0.6, 0.7);
            let onto = [(-0.12, -0.46), (-0.3, -0.75), (-0.5, -0.78), (-0.62, -0.7)];
            for k in 0..4 { p[9 + k] = lerp(p[9 + k], onto[k], bend) }
            Demo { lines: bones(&p, at, SIZE), faint: vec![], caption: "While pinching, touch your middle finger to the pinch to right click.".into() }
        }
        Basic::TwoHands => {
            let apart = 0.1 + 0.12 * ramp(u, 0.25, 0.7);
            let mut lines = bones(&pinch(0.0), (0.5 - apart - 0.06, 0.62), SIZE * 0.75);
            lines.extend(bones(&pinch(0.0), (0.5 + apart + 0.06, 0.62), SIZE * 0.75));
            Demo { lines, faint: vec![], caption: "Pinch with both hands. Pull apart or push together to zoom; move both together to drag.".into() }
        }
    }
}

/// Replays your recording: its first try, in its usual hand shape.
fn custom(c: &Custom, u: f32) -> Demo {
    let mut caption = format!("\"{}\", as you recorded it.", c.name);
    let Some(sample) = c.samples.first() else { return Demo { lines: vec![], faint: vec![], caption } };
    let as_shape = |v: &[f32]| -> Option<Shape> {
        (v.len() >= 42).then(|| std::array::from_fn(|i| (v[2 * i], v[2 * i + 1])))
    };
    let size = SIZE * 0.8;
    match (c.kind, c.parts) {
        (Kind::Move, Parts::OneHand | Parts::TwoHands) => {
            let steps = sample.len() / 2;
            if c.parts == Parts::TwoHands || steps < 2 { caption.push_str(" Shown with one hand."); }
            let f = ramp(u, 0.2, 0.75) * (steps - 1) as f32;
            let (i, frac) = (f.floor() as usize, f.fract());
            let step = |k: usize| (sample[2 * k.min(steps - 1)], sample[2 * k.min(steps - 1) + 1]);
            let path = lerp(step(i), step(i + 1), frac);
            let at = (0.5 + path.0 * size, 0.55 + path.1 * size);
            let hand = as_shape(&c.shape).unwrap_or_else(|| shape("timrp"));
            let trail: Vec<Point> = (0..steps).map(|k| { let p = step(k); (0.5 + p.0 * size, 0.55 + p.1 * size) }).collect();
            Demo { lines: if u < 0.9 { bones(&hand, at, size) } else { vec![] }, faint: vec![trail], caption }
        }
        (Kind::Hold, Parts::OneHand) => held(as_shape(sample).unwrap_or_else(|| shape("timrp")), u, &caption),
        (Kind::Hold, Parts::TwoHands) => {
            let (a, b) = (as_shape(sample), sample.get(42..).and_then(as_shape));
            let gap = sample.get(84).copied().unwrap_or(2.0).clamp(1.0, 3.0) * size / 2.0;
            let mut lines = a.map(|a| bones(&a, (0.5 - gap, 0.6), size)).unwrap_or_default();
            lines.extend(b.map(|b| bones(&b, (0.5 + gap, 0.6), size)).unwrap_or_default());
            Demo { lines: if u < 0.9 { lines } else { vec![] }, faint: vec![], caption }
        }
        (Kind::Hold, Parts::HandAndFace) => {
            let hand = as_shape(sample).unwrap_or_else(|| shape("i"));
            // Where the hand was, in face heights from the nose; the drawn face is 0.46 tall.
            let (dx, dy) = (sample.get(42).copied().unwrap_or(0.0), sample.get(43).copied().unwrap_or(0.5));
            let at = (0.5 + dx * 0.46, 0.4 + dy * 0.46);
            Demo { lines: if u < 0.9 { bones(&hand, at, size * 0.8) } else { vec![] }, faint: simple_face(), caption }
        }
        _ => {
            caption.push_str(" Watch the face in the preview while you do it.");
            Demo { lines: vec![], faint: simple_face(), caption }
        }
    }
}
