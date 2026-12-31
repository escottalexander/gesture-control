//! Little line-drawing animations of how to do each gesture, with a sentence saying what matters.
//! Drawn in a square box: (0, 0) top left, (1, 1) bottom right, as you see yourself in the preview.
use crate::config::{ClickFinger, Gesture, ScrollWith};
use crate::custom::{Custom, Kind, Parts};
use crate::poses::Point;

/// One moment of a demonstration.
pub struct Demo {
    /// The hands, drawn solid.
    pub hands: Vec<Solid>,
    /// A face, and arrows showing the way to move, drawn faint.
    pub faint: Vec<Vec<Point>>,
    pub caption: String,
}

/// The things on the Controls page worth showing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Basic { TurnOn, TurnOff, Cursor, Click(ClickFinger), RightClick, TwoHands, Turn, Scroll(ScrollWith) }

/// Each demonstration repeats this often, in seconds.
pub const LOOP: f32 = 2.6;

type Shape = [Point; 21];
use crate::hand3d::{self as h3, Solid, Spec};

fn lerp(a: Point, b: Point, f: f32) -> Point { (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f) }

/// 0 before `from`, 1 after `to`, smoothly in between.
fn ramp(u: f32, from: f32, to: f32) -> f32 {
    let x = ((u - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A posed hand with the middle of its palm at `at`.
fn hand(s: &Spec, at: Point, size: f32) -> Solid { Solid::new(&h3::pose(s), at, size, false) }
fn hand_between(a: &Spec, b: &Spec, f: f32, at: Point, size: f32) -> Solid { Solid::new(&h3::blend(a, b, f), at, size, false) }
/// Your left hand, for two-handed gestures.
fn left_hand(s: &Spec, at: Point, size: f32) -> Solid { Solid::new(&h3::pose(s), at, size, true) }
/// A recorded hand, drawn flat.
fn flat(p: &Shape, at: Point, size: f32) -> Solid {
    let palm = crate::poses::dist(p[0], p[9]).max(0.2);
    Solid { pts: p.map(|q| (at.0 + q.0 * size, at.1 + q.1 * size)), depth: [0.0; 21], size: size * palm }
}
fn one() -> Spec { h3::fingers_up([true, false, false, false]) }
fn two() -> Spec { h3::fingers_up([true, true, false, false]) }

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
const SIZE: f32 = 0.3;

fn swipe(g: Gesture, u: f32) -> Demo {
    let way = match g { Gesture::SwipeLeft => (-1.0, 0.0), Gesture::SwipeRight => (1.0, 0.0), Gesture::SwipeUp => (0.0, -1.0), _ => (0.0, 1.0) };
    let reach = 0.34;
    let start = (0.5 - way.0 * reach / 2.0, 0.6 - way.1 * reach / 2.0);
    let end = (start.0 + way.0 * reach, start.1 + way.1 * reach);
    let at = lerp(start, end, ramp(u, 0.35, 0.52));
    let shown = u < 0.82; // then gone, so it doesn't look like swiping back
    let side = match g { Gesture::SwipeLeft => "left", Gesture::SwipeRight => "right", Gesture::SwipeUp => "up", _ => "down" };
    let (spec, caption) = if way.1 != 0.0 {
        (h3::level(), format!("Hold your hand level, palm to the floor, and move it about a hand length {side}."))
    } else {
        (h3::palm(), format!("Sweep your open hand, fingers up, about one and a half hand lengths {side}. Bring it back curled or out of view."))
    };
    Demo {
        hands: if shown { vec![hand(&spec, at, SIZE * 0.75)] } else { vec![] },
        faint: arrow((start.0, start.1 - 0.25), (end.0, end.1 - 0.25)),
        caption,
    }
}

fn held(s: Spec, u: f32, caption: &str) -> Demo {
    let rise = ramp(u, 0.0, 0.18);
    let at = (0.5, 0.5 + 0.1 * (1.0 - rise));
    Demo { hands: if u < 0.9 { vec![hand(&s, at, SIZE).centred(at)] } else { vec![] }, faint: vec![], caption: caption.into() }
}
fn held_flat(p: Shape, u: f32, caption: &str) -> Demo {
    let rise = ramp(u, 0.0, 0.18);
    let at = (0.5, 0.62 + 0.12 * (1.0 - rise));
    Demo { hands: if u < 0.9 { vec![flat(&p, at, SIZE * 0.8)] } else { vec![] }, faint: vec![], caption: caption.into() }
}

/// How to do a gesture. `mine` is your recorded version of it, or the gesture itself if it's yours.
pub fn gesture(g: Gesture, mine: Option<&Custom>, t: f32) -> Demo {
    let u = (t % LOOP) / LOOP;
    if let Some(c) = mine { return custom(c, u) }
    match g {
        Gesture::SwipeLeft | Gesture::SwipeRight | Gesture::SwipeUp | Gesture::SwipeDown => swipe(g, u),
        Gesture::One => held(one(), u, "Raise one finger with your hand upright, flat to the camera and still, for half a second."),
        Gesture::Two => held(two(), u, "Raise two fingers with your hand upright, flat to the camera and still, for half a second."),
        Gesture::ThumbsUp => held(h3::thumbs_up(), u, "A thumbs up, held still for a moment."),
        Gesture::ThumbsDown => held(h3::thumbs_down(), u, "A thumbs down, held still for a moment."),
        Gesture::ThumbLeft => held(h3::thumb_left(), u, "A fist with your thumb pointing left, like the arrow on the delete key. Held, it keeps deleting."),
        Gesture::RockOn => held(h3::fingers_up([true, false, false, true]), u, "Index and little finger up, the middle two curled, held still for a moment."),
        Gesture::BothPalms => {
            let rise = 0.12 * (1.0 - ramp(u, 0.0, 0.18));
            let hands = vec![left_hand(&h3::palm(), (0.27, 0.6 + rise), SIZE * 0.62), hand(&h3::palm(), (0.73, 0.6 + rise), SIZE * 0.62)];
            Demo { hands: if u < 0.9 { hands } else { vec![] }, faint: vec![], caption: "Both open hands up together for a moment.".into() }
        }
        Gesture::Chin => {
            // The back of the hand towards you, finger up to the chin.
            let spec = one().turned([(1, 180.0), (2, 12.0), (0, 0.0)]);
            let size = SIZE * 0.6;
            let tip = hand(&spec, (0.0, 0.0), size).pts[8];
            let resting = (CHIN.0 - tip.0, CHIN.1 - tip.1);
            let at = lerp((resting.0 + 0.15, resting.1 + 0.08), resting, ramp(u, 0.05, 0.25));
            let at = lerp(at, (resting.0 + 0.15, resting.1 + 0.08), ramp(u, 0.8, 0.95));
            Demo { hands: vec![hand(&spec, at, size)], faint: simple_face(),
                   caption: "Touch one finger to your chin and talk. Take it away when you're done.".into() }
        }
        Gesture::Custom(_) => Demo { hands: vec![], faint: vec![], caption: "Your own gesture.".into() },
    }
}

/// How to do the things on the Controls page.
pub fn basic(b: Basic, t: f32) -> Demo {
    let u = (t % LOOP) / LOOP;
    let at = (0.5, 0.62);
    match b {
        Basic::TurnOn => held(h3::palm(), u, "Raise your hand straight up, palm flat to the camera, and hold it still for a full second."),
        Basic::TurnOff => {
            let p = hand_between(&h3::palm(), &h3::fist(), ramp(u, 0.35, 0.55), at, SIZE);
            Demo { hands: if u < 0.9 { vec![p] } else { vec![] }, faint: vec![], caption: "Show an open hand, then curl it into a fist.".into() }
        }
        Basic::Cursor => {
            let a = std::f32::consts::TAU * ramp(u, 0.15, 0.85);
            let here = (at.0 + 0.12 * a.sin(), at.1 - 0.06 * (1.0 - a.cos()));
            Demo { hands: vec![hand(&h3::pinch(), here, SIZE)], faint: vec![],
                   caption: "Pinch thumb and index together and move your hand. Let go to stop.".into() }
        }
        // Straight, turned to one side around the pole, straight, turned to the other.
        Basic::Turn => {
            let turn = 36.0 * (ramp(u, 0.12, 0.24) - ramp(u, 0.4, 0.5) - ramp(u, 0.58, 0.7) + ramp(u, 0.86, 0.96));
            let mut spec = h3::pinch();
            spec.turn[0].1 = turn - 12.0;
            // The pole, and an arrow going round the front of it.
            let mut faint = vec![vec![(at.0, 0.02), (at.0, 0.1)], vec![(at.0, 0.9), (at.0, 0.98)]];
            if turn.abs() > 12.0 {
                let round = |f: f32| { let a = turn.signum() * (-1.1 + 2.2 * f); (at.0 + 0.2 * a.sin(), 0.05 + 0.07 * a.cos()) };
                let (from, to) = (round(0.85), round(1.0));
                faint.push((0..=12).map(|k| round(k as f32 / 12.0)).collect());
                faint.push(arrow(from, to).remove(1));
            }
            Demo { hands: vec![hand(&spec, at, SIZE)], faint,
                   caption: "While pinching, turn your hand to the right or left, as if around a pole standing up through it. The cursor goes that way by as much as you turn, and stays when you hold still. Turn back and it comes back.".into() }
        }
        Basic::Click(f) => {
            let touch = ramp(u, 0.35, 0.45) - ramp(u, 0.6, 0.7);
            let pinch = h3::pinch();
            let (to, caption) = match f {
                // The little finger folds in to where thumb and index meet.
                ClickFinger::Touch => (pinch.with_finger(3, [85.0, 80.0, 50.0]).with_finger(2, [40.0, 45.0, 25.0]),
                                       "While pinching, touch your little finger to the pinch.".to_string()),
                ClickFinger::Off => (pinch, "Clicking while pinching is off.".to_string()),
                f => {
                    let finger = match f { ClickFinger::Middle => 1, ClickFinger::Ring => 2, _ => 3 };
                    (pinch.with_finger(finger, h3::CURLED),
                     format!("While pinching, flick your {} finger down and back up, quickly.", f.name().trim_start_matches("Flick ").to_lowercase()))
                }
            };
            let quick = if matches!(f, ClickFinger::Touch | ClickFinger::Off) { touch } else { ramp(u, 0.35, 0.42) - ramp(u, 0.48, 0.55) };
            Demo { hands: vec![hand_between(&pinch, &to, quick, at, SIZE)], faint: vec![], caption }
        }
        Basic::RightClick => {
            // The middle finger bends down onto where thumb and index meet.
            let bend = ramp(u, 0.35, 0.45) - ramp(u, 0.6, 0.7);
            let to = h3::pinch().with_finger(1, [65.0, 70.0, 35.0]);
            Demo { hands: vec![hand_between(&h3::pinch(), &to, bend, at, SIZE)], faint: vec![], caption: "While pinching, touch your middle finger to the pinch to right click.".into() }
        }
        // Seen from the side: pointing at the screen (the line), then tilting up and holding, then down.
        Basic::Scroll(_) => {
            let tilt = 30.0 * (ramp(u, 0.15, 0.3) - ramp(u, 0.45, 0.55) - ramp(u, 0.6, 0.75));
            let spec = one().turned([(0, 90.0 - tilt), (1, -80.0), (2, 0.0)]);
            let screen = vec![vec![(0.1, 0.25), (0.1, 0.75)]];
            Demo { hands: vec![hand(&spec, (0.5, 0.6), SIZE).centred((0.58, 0.5))], faint: screen, caption: ScrollWith::Point.how().into() }
        }
        Basic::TwoHands => {
            let apart = 0.1 + 0.12 * ramp(u, 0.25, 0.7);
            let hands = vec![left_hand(&h3::pinch(), (0.5 - apart - 0.08, 0.6), SIZE * 0.62), hand(&h3::pinch(), (0.5 + apart + 0.08, 0.6), SIZE * 0.62)];
            Demo { hands, faint: vec![], caption: "Pinch with both hands. Pull apart or push together to zoom; move both together to drag.".into() }
        }
    }
}

/// Replays your recording: its first try, in its usual hand shape.
fn custom(c: &Custom, u: f32) -> Demo {
    let mut caption = format!("\"{}\", as you recorded it.", c.name);
    let Some(sample) = c.samples.first() else { return Demo { hands: vec![], faint: vec![], caption } };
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
            let trail: Vec<Point> = (0..steps).map(|k| { let p = step(k); (0.5 + p.0 * size, 0.55 + p.1 * size) }).collect();
            let drawn = match as_shape(&c.shape) { Some(p) => flat(&p, at, size), None => hand(&h3::palm(), at, size) };
            Demo { hands: if u < 0.9 { vec![drawn] } else { vec![] }, faint: vec![trail], caption }
        }
        (Kind::Hold, Parts::OneHand) => match as_shape(sample) { Some(p) => held_flat(p, u, &caption), None => held(h3::palm(), u, &caption) },
        (Kind::Hold, Parts::TwoHands) => {
            let (a, b) = (as_shape(sample), sample.get(42..).and_then(as_shape));
            let gap = sample.get(84).copied().unwrap_or(2.0).clamp(1.0, 3.0) * size / 2.0;
            let hands: Vec<Solid> = [a.map(|a| flat(&a, (0.5 - gap, 0.6), size)), b.map(|b| flat(&b, (0.5 + gap, 0.6), size))].into_iter().flatten().collect();
            Demo { hands: if u < 0.9 { hands } else { vec![] }, faint: vec![], caption }
        }
        (Kind::Hold, Parts::HandAndFace) => {
            // Where the hand was, in face heights from the nose; the drawn face is 0.46 tall.
            let (dx, dy) = (sample.get(42).copied().unwrap_or(0.0), sample.get(43).copied().unwrap_or(0.5));
            let at = (0.5 + dx * 0.46, 0.4 + dy * 0.46);
            let drawn = match as_shape(sample) { Some(p) => flat(&p, at, size * 0.8), None => hand(&one(), at, size * 0.8) };
            Demo { hands: if u < 0.9 { vec![drawn] } else { vec![] }, faint: simple_face(), caption }
        }
        _ => {
            caption.push_str(" Watch the face in the preview while you do it.");
            Demo { hands: vec![], faint: simple_face(), caption }
        }
    }
}
