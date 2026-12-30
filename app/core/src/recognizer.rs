//! Turns a stream of camera frames into gesture events. Time is passed in, so it is easy to test.
use crate::config::{ClickFinger, Controls, Gesture, Modifier, Motion, ScrollWith, Timing, Tweak};
use crate::custom::{Custom, Kind, Snap};
use crate::fit::Fit;
use crate::poses::{Hand, Head, Point, Pose, Scene, dist};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Wake,
    /// An open palm that curled into a fist.
    Sleep,
    /// A fist while recording, or with something waiting to be sent.
    Fist,
    Do(Gesture),
    /// A gesture that was held has ended.
    End(Gesture),
    /// Scroll at this rate: positive is up.
    Scroll(f32),
    /// A pinch took hold of the cursor, moved it (in palm lengths), and let go.
    Grab,
    Move(f32, f32),
    /// The hand is tilted to one side while holding the cursor: for how many seconds at full speed, right positive.
    Turn(f32),
    Release,
    /// A quick pinch. 2 is a double click.
    Click(u8),
    RightClick,
    /// Nearly a gesture, and what was missing.
    NearMiss(Gesture, Miss),
    DragStart,
    DragEnd,
    /// Both hands pinching and moving apart (positive) or together.
    Zoom(i32),
}

/// A pose may flicker this long without losing its hold.
const GRACE: f64 = 0.12;
/// Fast swipes blur an open hand, so it may be unreadable for longer.
const BLUR_GRACE: f64 = 0.25;
/// A fist must come this soon after a still palm to count as curling it.
const CURL_WINDOW: f64 = 0.8;
/// Fists during dictation must last at least this long, because a lowered hand often curls up.
const DISCARD_HOLD: f64 = 0.6;
/// How far a head must turn to count as looking away.
const AWAY_TURN: f32 = 0.45;
/// A pinch must move this far, in palm lengths, before the cursor does.
const CURSOR_START: f32 = 0.12;
/// How much a finger's reach must change, as a share of its usual reach, to count as a flick.
const FLICK: f32 = 0.18;
/// A flick must be over this soon. Longer is just changing your grip.
const FLICK_WITHIN: f64 = 0.7;

#[derive(Default)]
struct Track {
    pose: Option<Pose>,
    since: f64,
    seen: f64,
    fired: bool,
    trail: VecDeque<Mark>,
    /// When the hand came into view, so a hand arriving isn't a swipe.
    hand_since: Option<f64>,
    still_since: Option<f64>,
    point: Option<Pointing>,
    last_hand: Option<f64>,
    /// A fist seen while the finger was just on the chin: when it began and where.
    chin_fist: Option<(f64, Point)>,
    /// Where and since when the hand has stayed put, for finger counts and turning on.
    still_at: Option<(f64, Point)>,
    /// Just swiped: the open hand that did it doesn't also count as four fingers.
    after_swipe: bool,
    /// What fired was turning on or off, not the pose's own gesture, so it has no end.
    switched: bool,
    /// A hint was given for this showing.
    hinted: bool,
    /// The farthest a swipe got across and up or down, in palm lengths, since the hand last rested.
    peak: Point,
    /// A swipe went off, so the rest of that movement is no near miss.
    swiped: bool,
    /// When the hand was last resting: only movement since then counts.
    rested_at: f64,
    /// The last second or so of where the hand was, for telling a swipe from everyday movement.
    path: VecDeque<Step>,
}

/// One moment of the hand's way: how big it looked, and whether it was at the face.
#[derive(Clone, Copy, Debug)]
struct Step { t: f64, at: Point, size: f32, open: bool, level: bool, lean: f32, sideways: bool, at_face: bool, /** Still coming into the picture. */ edge: bool }

/// What a hand did on its way across, up or down, in palm lengths and seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stroke {
    pub distance: f32,
    /// The fastest part, over three frames, in palm lengths a second, and how fast it is now.
    pub speed: f32, pub now: f32,
    pub seconds: f64,
    /// The share of it with an open hand, with the hand held right (upright across, level up and down),
    /// and with the fingers pointing sideways across the picture.
    pub open: f32, pub shaped: f32, pub sideways: f32,
    /// How far the hand leaned from upright, in degrees, halfway.
    pub lean: f32,
    /// It set off from the face: fingertips in your hair, on your cheek or at your glasses.
    pub from_face: bool,
    /// It is at the face now, so it may be going there.
    pub at_face: bool,
    /// It has been going since the hand came into the picture.
    pub arriving: bool,
    /// How often the hand turned about, on the move, in the second or two before.
    pub turns: u32,
    /// Held level and still, low in the picture, before going down out of it: there's no room to stop in view.
    pub settled: bool,
    /// The hand's size as a share of your face's. Reaching out makes it larger. 0 if no face is in view.
    pub size: f32,
}
/// The fastest a hand really moves, in palm lengths a second. Beyond it, the tracker lost its place.
const TOP_SPEED: f32 = 24.0;
/// A sweeping hand blurs out of sight for a frame or few. Longer than this and it's another movement.
const SWIPE_GAP: f64 = 0.17;
/// A hand that has turned about this often just before is talking or waving, not about to swipe.
const RESTLESS: u32 = 2;
/// How long a way back to look for what the hand did before.
const PATH: f64 = 1.8;
/// Slower than this along the way, in palm lengths a second, the movement hasn't begun.
const SETS_OFF: f32 = 1.0;

/// A finger pointing at the screen: since when, when it last looked like one, and its lean, smoothed.
#[derive(Clone, Copy)]
struct Pointing { since: f64, seen: f64, lean: f32, /** Where it began. */ at: Point }
/// Leaning less than this either way, in palm lengths, is pointing straight at the screen: no
/// scrolling. Recordings: straight at it is about 0, fully up about -0.8, fully down about +1.2.
const POINT_UP: f32 = -0.3;
const POINT_DOWN: f32 = 0.15;
/// How much more lean gives full speed. Down has more room, since the whole hand tips with it.
const POINT_UP_RANGE: f32 = 0.5;
const POINT_DOWN_RANGE: f32 = 0.9;
/// A point that stops looking like one for this long has ended; shorter is a blurred frame.
const POINT_GONE: f64 = 0.3;

/// Scrolling speed for a pointing finger's lean: positive scrolls up, at 1 the usual full speed.
pub fn point_speed(lean: f32) -> Option<f32> {
    let amount = if lean < POINT_UP { -(lean - POINT_UP) / POINT_UP_RANGE } else if lean > POINT_DOWN { -(lean - POINT_DOWN) / POINT_DOWN_RANGE } else { return None };
    // Gentle near the middle for fine control, quicker towards the ends.
    Some(1.6 * amount.signum() * amount.abs().min(1.4).powf(1.5))
}

/// What a near miss lacked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Miss { /** A swipe that didn't go far enough. */ Short, /** Finger counts need an upright, flat hand. */ Tilted, /** Close to one of yours. */ Close }

/// A moment that nearly looked like one of your gestures.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Near { gesture: Gesture, t: f64, score: f32 }

/// Closer than this, but not a match, is a near miss.
const NEAR: f32 = 1.6;

/// Where the hand was, and whether its shape can be part of a swipe.
#[derive(Clone, Copy, Debug)]
/// `level`: palm towards the floor, for swiping up and down.
struct Mark { size: f32, t: f64, at: Point, sweeps: bool, open: bool, level: bool }

/// The second hand while pinching. `Resting`: it only looked like a pinch (curled on a rail, say)
/// and stayed put while this hand moved, so the cursor carries on as if it weren't there.
enum Two { Deciding { hands: (Point, Point) }, Drag, Zoom { gap: f32 }, Ignored, Resting }
/// After a zoom, the cursor waits this long once the other hand has gone, so lowering it doesn't move anything.
const AFTER_ZOOM: f64 = 0.6;

/// The little fingertip this close to the pinch, in hand sizes, is touching it; this far is apart again.
pub const TOUCH: f32 = 0.32;
const UNTOUCH: f32 = 0.5;
/// Once the pinky has come this share of the way from where it rests, the cursor waits so the click lands where you aimed.
const TOUCH_NEAR: f32 = 0.4;

/// How far the little fingertip is from where thumb and index meet, in hand sizes.
fn tip_gap(h: &Hand, tip: usize) -> f32 {
    let meet = ((h.pts[4].0 + h.pts[8].0) / 2.0, (h.pts[4].1 + h.pts[8].1) / 2.0);
    dist(h.pts[tip], meet) / h.scale.max(1e-4)
}
/// How near the little finger is to the pinch, in hand sizes.
pub fn pinky_gap(h: &Hand) -> f32 { tip_gap(h, 20) }
/// The fingertips that click by touching the pinch: little finger (left click), middle (right click).
const TOUCH_TIPS: [usize; 2] = [20, 12];

/// A fingertip that clicks by touching the pinch.
#[derive(Clone, Copy, Debug)]
struct Toucher { touching: bool, /** Where it rests, from the pinch. */ rest: f32 }
impl Toucher {
    fn new(gap: f32) -> Self { Toucher { touching: gap < UNTOUCH, rest: gap.max(UNTOUCH) } }
}

/// Finger counts, and the palm that turns gestures on, only count once the hand stays within this many palm lengths: moving, it's on its way somewhere.
const COUNT_STILL: f32 = 0.35;
/// A pinch only starts the cursor below this speed, in palm lengths a second.
const PINCH_STILL: f32 = 2.5;
/// Below this speed, in palm lengths a second, the hand is resting before a swipe.
const RESTING: f32 = 1.6;

/// A finger flicked while pinching: bent and straightened, or the other way round.
struct Flick { usual: f32, since: Option<f64>, most: f32, frames: u8 }

struct Pinching { flick: Option<Flick>, /** Little and middle fingers. */ touch: [Toucher; 2], /** Since when the cursor has waited for a finger to touch. */ near: Option<f64>, seen: f64, /** Where it began, steadied. */ start: Point, steady: Steadier, moved: bool, used: bool, two: Option<Two>, two_seen: f64, dial: Option<Dial> }
/// Tilting the hand to one side while it holds the cursor, like turning a dial: past a few degrees the cursor
/// goes that way, faster the further. The angle is how far the palm has turned in the picture since the pinch
/// began, from all of its points at once. That is what a camera sees best of a hand: it follows to about a degree.
struct Dial { palm: [Point; 5], size: f32, /** Which way the little finger is: 1 right, -1 left. */ little: f32, since: f64, t: f64, angle: f32,
              /** Level: the angle the hand last settled at, and where the wrist was then, across. */ rest: f32, wrist: f32,
              /** Angles that were level not long ago, where the wrist was, and until when they still count. */ were: Vec<(f32, f32, f64)>,
              /** Lately: when, the angle, and the wrist. */ recent: VecDeque<(f64, f32, f32)>,
              /** Turned back: where, until it's level again or turns out further. */ back: Option<f32>, /** Past the dead zone, and not back in it yet. */ out: bool }
const PALM: [usize; 5] = [0, 5, 9, 13, 17];
/// From the elbow to the wrist, in palm lengths, on the short side. An arm swinging sideways from the elbow tilts the hand along.
const FOREARM: f32 = 2.4;
/// It takes this long to see how the hand rests.
const SETTLE: f64 = 0.25;
/// Level follows a sagging wrist slowly, in seconds.
const SAG_EASE: f32 = 1.5;
/// Settled: turning no more than this, in degrees, and the wrist going no further than this, in palm lengths, over `TURNED_WITHIN`.
const SETTLED: (f32, f32) = (2.0, 0.08);
/// Settled away from level by more than this, in degrees, the new angle is level. The old one still is for a while, in seconds:
/// if that was half a tilt, going back from it isn't one the other way.
const RESETTLED: f32 = 3.0;
const WAS_LEVEL: f64 = 3.0;
/// Turned back this far this quickly, the cursor stops, in degrees and seconds.
const TURNED_BACK: f32 = 4.0;
const TURNED_WITHIN: f64 = 0.2;
/// How much of the arm's sideways movement comes from swinging at the elbow, 0 to 1. That is a habit, so it's learned
/// while you point: each time the hand settles somewhere else, from how much it turned on the way.
#[derive(Clone, Debug, Default)]
struct Arm { seen: VecDeque<f32> }
/// Swings smaller than this, in degrees, are too small to learn from.
const SWUNG: f32 = 7.0;
impl Arm {
    fn learn(&mut self, turned: f32, swing: f32) {
        if swing.abs() < SWUNG { return }
        self.seen.push_back((turned / swing).clamp(-0.5, 1.5));
        if self.seen.len() > 15 { self.seen.pop_front(); }
    }
    /// The least and the most it's likely to be, and the likeliest. Until it's known, only that it's somewhere in between.
    fn share(&self) -> (f32, f32, f32) {
        if self.seen.len() < 3 { return (0.0, 1.0, 0.0) }
        let mut v: Vec<f32> = self.seen.iter().copied().collect();
        v.sort_by(f32::total_cmp);
        let (middle, n) = (v[v.len() / 2], v.len() as f32);
        // How far the middle half is spread, and more room while little has been seen.
        let spread = (v[v.len() * 3 / 4] - v[v.len() / 4]) / 2.0;
        let room = 1.5 * spread + 0.15 + 0.5 / n;
        ((middle - room).clamp(0.0, 1.0), (middle + room).clamp(0.0, 1.0), middle.clamp(0.0, 1.0))
    }
}
impl Dial {
    fn new(h: &Hand, now: f64) -> Dial {
        let (up, across) = ((h.pts[9].0 - h.pts[0].0, h.pts[9].1 - h.pts[0].1), (h.pts[17].0 - h.pts[5].0, h.pts[17].1 - h.pts[5].1));
        Dial { palm: PALM.map(|i| h.pts[i]), wrist: h.pts[0].0, size: h.scale, little: if across.0 * -up.1 + across.1 * up.0 < 0.0 { -1.0 } else { 1.0 },
               since: now, t: now, angle: 0.0, rest: 0.0, were: vec![], recent: VecDeque::new(), back: None, out: false }
    }
    /// How far the palm has turned since the start, clockwise as you see yourself, in degrees.
    fn turned(&self, h: &Hand) -> f32 {
        let now = PALM.map(|i| h.pts[i]);
        let mid = |v: &[Point; 5]| v.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0 / 5.0, s.1 + p.1 / 5.0));
        let (a, b) = (mid(&self.palm), mid(&now));
        let (mut along, mut across) = (0.0, 0.0);
        for (p, q) in self.palm.iter().zip(&now) {
            let (p, q) = ((p.0 - a.0, p.1 - a.1), (q.0 - b.0, q.1 - b.1));
            along += p.0 * q.0 + p.1 * q.1;
            across += p.0 * q.1 - p.1 * q.0;
        }
        across.atan2(along).to_degrees()
    }
    /// How hard it's turned now, from -1 (left) to 1. 0 for as long as it's held about level.
    fn next(&mut self, h: &Hand, full: TurnFit, arm: &mut Arm, now: f64) -> f32 {
        let dt = ((now - self.t) as f32).clamp(1e-3, 0.2);
        self.t = now;
        self.angle += (1.0 - (-dt / 0.045).exp()) * (self.turned(h) - self.angle);
        if now - self.since < SETTLE {
            self.rest += (1.0 - (-dt / 0.08).exp()) * (self.angle - self.rest);
            self.wrist = h.pts[0].0;
            return 0.0;
        }
        let wrist = h.pts[0].0;
        self.recent.push_back((now, self.angle, wrist));
        while self.recent.front().is_some_and(|r| now - r.0 > TURNED_WITHIN) { self.recent.pop_front(); }
        let range = |of: fn(&(f64, f32, f32)) -> f32| self.recent.iter().map(of).fold(f32::MIN, f32::max) - self.recent.iter().map(of).fold(f32::MAX, f32::min);
        let settled = self.recent.len() > 3 && range(|r| r.1) < SETTLED.0 && range(|r| r.2) < SETTLED.1 * self.size;
        // An arm swinging from the elbow tilts the hand along; one moving from the shoulder doesn't. Anywhere between is level.
        let size = self.size;
        let from = |w: f32| ((wrist - w) / size / FOREARM).atan().to_degrees();
        let (swing, (least, most, likely)) = (from(self.wrist), arm.share());
        self.were.retain(|w| now < w.2);
        let (low, high) = self.were.iter().map(|w| w.0 + likely * from(w.1)).chain([self.rest + least * swing, self.rest + most * swing]).fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        let side = if self.angle > (low + high) / 2.0 { self.little } else { -self.little };
        let full = if side > 0.0 { full.outward } else { full.inward };
        let dead = (0.46 * full).clamp(8.0, 11.5);
        let past = self.angle - self.angle.clamp(low - dead, high + dead);
        if past == 0.0 || settled && self.back.is_some() {
            let was_out = std::mem::take(&mut self.out);
            self.back = None;
            if settled {
                if !was_out { arm.learn(self.angle - self.rest, swing) }
                if (self.angle - self.rest).abs() > RESETTLED { self.were.push((self.rest, self.wrist, now + WAS_LEVEL)); self.rest = self.angle }
                self.rest += (self.angle - self.rest) * (1.0 - (-dt / SAG_EASE).exp());
                self.wrist = wrist;
            }
            return 0.0;
        }
        let way = past.signum();
        let farthest = self.recent.iter().map(|r| way * r.1).fold(f32::MIN, f32::max);
        let at = way * self.angle;
        match self.back {
            Some(b) if at > b + TURNED_BACK => self.back = None,
            Some(b) => { self.back = Some(b.min(at)); return 0.0 }
            None if farthest - at > TURNED_BACK => { self.back = Some(at); return 0.0 }
            None => {}
        }
        self.out = true;
        way * (past.abs() / (full - dead)).min(1.0).powf(1.3)
    }
}
/// How far the hand tilts to each side over a recording of pinching, from how it was held at first: towards the
/// thumb and towards the little finger, in degrees. `None` if there's too little pinching to tell.
pub fn tilted<'a>(hands: impl Iterator<Item = &'a Hand>) -> Option<TurnFit> {
    let held: Vec<&Hand> = hands.filter(|h| h.pinch_gap() < 0.45).collect(); // loosely, as yours may be a loose pinch
    if held.len() < 25 { return None }
    let d = Dial::new(held[0], 0.0);
    let v: Vec<f32> = held.iter().map(|h| d.little * d.turned(h)).collect();
    let middle = |v: &[f32]| { let mut v = v.to_vec(); v.sort_by(f32::total_cmp); v };
    let rest = middle(&v[..8])[4];
    // The farthest that lasted a moment, not a single frame's.
    let v = middle(&v);
    let few = v.len() / 20;
    Some(TurnFit { inward: rest - v[few], outward: v[v.len() - 1 - few] - rest })
}
/// How far you can comfortably tilt your hand towards your thumb and towards your little finger, in degrees.
/// That far, the cursor goes at full speed.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TurnFit { pub inward: f32, pub outward: f32 }
impl Default for TurnFit { fn default() -> Self { TurnFit { inward: 19.0, outward: 26.0 } } }

/// Steadies slow movement and keeps up with fast movement (the "one euro" filter).
struct Smooth { at: Point, speed: Point, t: f64, cutoff: f32 }
impl Smooth {
    fn new(at: Point, t: f64, cutoff: f32) -> Self { Smooth { at, speed: (0.0, 0.0), t, cutoff } }
    /// Positions are in palm lengths.
    fn next(&mut self, p: Point, t: f64) -> Point {
        let dt = (t - self.t).max(1e-3) as f32;
        self.t = t;
        let alpha = |cutoff: f32| { let r = std::f32::consts::TAU * cutoff * dt; r / (r + 1.0) };
        let cutoff = self.cutoff;
        let step = |at: &mut f32, speed: &mut f32, p: f32| {
            *speed += alpha(1.0) * ((p - *at) / dt - *speed);
            *at += alpha(cutoff + 1.5 * speed.abs()) * (p - *at);
        };
        step(&mut self.at.0, &mut self.speed.0, p.0);
        step(&mut self.at.1, &mut self.speed.1, p.1);
        self.at
    }
}

/// Walking rocks your head and the hand in front of you together, in step. `Gait` listens for
/// that rhythm, learns how much of it your hand shares, and says how far to shift the hand back.
/// Leaning, turning or nodding on your own isn't rhythmic, or isn't shared by the hand, so it
/// shifts nothing.
#[derive(Clone, Debug, Default)]
pub struct Gait {
    t: Option<f64>,
    head_base: Point,
    hand_base: Option<Point>,
    /// The head's rocking, squared, and its product with the hand's, both averaged.
    head_var: Point,
    together: Point,
    /// Which side of its middle the head was last on, and when it crossed recently.
    up: bool,
    crossings: VecDeque<f64>,
    /// 0 standing still, 1 walking.
    pub walking: f32,
    sway: Point,
}
/// Slower movement than this is leaning or reaching, not stepping.
const GAIT_BASE: f64 = 0.45;
/// How long to listen for the rhythm.
const GAIT_WINDOW: f64 = 2.0;
/// Rocking smaller than this, in frame heights, is standing still.
const GAIT_MIN_ROCK: f32 = 0.003;
impl Gait {
    pub fn new() -> Self { Gait::default() }
    /// How far to shift the hand, in frame units.
    pub fn sway(&self) -> Point { self.sway }
    pub fn update(&mut self, scene: &Scene, now: f64) {
        let Some(f) = &scene.face else { self.t = None; self.sway = (0.0, 0.0); self.walking *= 0.9; return };
        let head = ((f.pts[10].0 + f.pts[152].0) / 2.0, (f.pts[10].1 + f.pts[152].1) / 2.0);
        let hand = scene.hand.as_ref().map(Hand::center);
        let dt = match self.t { Some(t) if now - t < 0.5 => (now - t).max(0.0), _ => {
            (self.t, self.head_base, self.hand_base) = (Some(now), head, hand);
            return;
        } };
        self.t = Some(now);
        let mix = |tau: f64| (1.0 - (-dt / tau).exp()) as f32;
        let (base, window) = (mix(GAIT_BASE), mix(GAIT_WINDOW));
        let ease = |v: &mut Point, to: Point, a: f32| { v.0 += a * (to.0 - v.0); v.1 += a * (to.1 - v.1) };
        ease(&mut self.head_base, head, base);
        let rock = (head.0 - self.head_base.0, head.1 - self.head_base.1);
        ease(&mut self.head_var, (rock.0 * rock.0, rock.1 * rock.1), window);
        match (hand, self.hand_base.as_mut()) {
            (Some(c), Some(b)) => {
                ease(b, c, base);
                let swing = (c.0 - b.0, c.1 - b.1);
                ease(&mut self.together, (rock.0 * swing.0, rock.1 * swing.1), window);
            }
            _ => self.hand_base = hand,
        }
        // The rhythm: the head crossing its middle, up and down, a few times a second.
        let size = self.head_var.1.sqrt();
        if size > GAIT_MIN_ROCK && (rock.1 > 0.4 * size) != self.up && rock.1.abs() > 0.4 * size {
            self.up = !self.up;
            self.crossings.push_back(now);
        }
        while self.crossings.front().is_some_and(|t| now - t > GAIT_WINDOW) { self.crossings.pop_front(); }
        // Walking bobs about twice a second: two crossings per bob.
        let steady_beat = (4..=18).contains(&self.crossings.len()) && size > GAIT_MIN_ROCK;
        self.walking += mix(0.6) * (if steady_beat { 1.0 } else { 0.0 } - self.walking);
        let share = |together: f32, var: f32| if var > 1e-7 { (together / var).clamp(0.0, 1.5) } else { 0.0 };
        let w = self.walking;
        self.sway = (w * share(self.together.0, self.head_var.0) * rock.0, w * share(self.together.1, self.head_var.1) * rock.1);
    }
}

/// Where the cursor hand is, in palm lengths, smoothed and with the rocking of walking taken out.
pub struct Steadier { smooth: Smooth, size: f32, walk: bool }
impl Steadier {
    pub fn new(hand: &Hand, sway: Point, now: f64, walk: bool, steadiness: f32) -> Steadier {
        let cutoff = 2.5 - 2.1 * steadiness.clamp(0.0, 1.0);
        let mut s = Steadier { smooth: Smooth::new((0.0, 0.0), now, cutoff), size: hand.scale, walk };
        s.restart(hand, sway, now);
        s
    }
    /// Without smoothing.
    pub fn raw(&self, hand: &Hand, sway: Point) -> Point {
        let c = hand.center();
        let sway = if self.walk { sway } else { (0.0, 0.0) };
        ((c.0 - sway.0) / self.size, (c.1 - sway.1) / self.size)
    }
    pub fn next(&mut self, hand: &Hand, sway: Point, now: f64) -> Point { let p = self.raw(hand, sway); self.smooth.next(p, now) }
    /// Carry on from here without a jump.
    pub fn restart(&mut self, hand: &Hand, sway: Point, now: f64) {
        let p = self.raw(hand, sway);
        self.smooth = Smooth::new(p, now, self.smooth.cutoff);
    }
    pub fn at(&self) -> Point { self.smooth.at }
}

/// The hand holding the modifier pose, and where the other one was last seen.
struct ModifierHand { at: Point, since: f64, seen: f64, changed: Option<f64>, main: Option<Point> }
/// How long the modifier pose has to show before it counts.
const MODIFIER_HOLD: f64 = 0.15;
/// How long it can be out of sight, or look like another shape, before it stops counting.
const MODIFIER_LOST: f64 = 0.5;
const MODIFIER_CHANGED: f64 = 0.25;
/// Two hands share the picture, so there is less room to sweep.
const MODIFIED_SWIPE: f32 = 0.8;

/// A hand in view, and whether it rests on the face: chin on a fist, finger up the cheek, lips between the fingers.
/// Such a hand looks like pointing, pinching or a count for as long as you sit there, so it does nothing.
#[derive(Clone, Debug)]
struct Seen { /** The last seconds over the face: when, where the hand was, and the head. */ path: VecDeque<(f64, Point, Point)>, at: Point, t: f64, /** How large it looks beside the face, steadied, and over how many frames. */ size: f32, frames: u16, /** Since when it has touched the face, and when it last did. */ on: Option<(f64, f64)>, /** Where it was then. */ spot: Point, /** Since when it has been held out in front of the face. */ out: Option<f64> }
/// A hand touching the face is as far away as the face is, and looks about this large beside it.
/// Some look larger there, but so do some held out in front: until yours has been seen, the real gestures come first.
pub const ON_FACE: f32 = 0.51;
/// The same, as a share of how large yours looks out in the air, once you've used it there.
const ON_FACE_OF_AIR: f32 = 0.9;
/// Larger than this, it's nearer the camera than your face, however it moves.
const ON_FACE_MOST: f32 = 0.62;
/// Fingers this near the edge of the head, in face heights, touch it.
pub const ROOM: f32 = 0.08;
/// For how long to compare where the hand and the head went.
const ALONG: f64 = 2.0;
/// Staying put on the face this long is resting.
const STAYS: f64 = 3.0;
/// How far the head moved, and how far the hand moved against it, in face heights. `None` if it's too soon to tell.
fn moved_apart(path: &VecDeque<(f64, Point, Point)>, height: f32) -> Option<(f32, f32)> {
    if path.back().zip(path.front()).is_none_or(|(b, a)| b.0 - a.0 < 1.2) { return None }
    // In fifths of a second, so jitter evens out.
    let mut parts: Vec<(Point, Point)> = vec![];
    let (mut n, mut sum, mut until) = (0.0, ((0.0, 0.0), (0.0, 0.0)), path[0].0 + 0.2);
    for (t, a, b) in path {
        n += 1.0;
        sum = ((sum.0.0 + a.0, sum.0.1 + a.1), (sum.1.0 + b.0, sum.1.1 + b.1));
        if *t >= until { parts.push(((sum.0.0 / n, sum.0.1 / n), (sum.1.0 / n, sum.1.1 / n))); (n, sum, until) = (0.0, ((0.0, 0.0), (0.0, 0.0)), t + 0.2) }
    }
    let spread = |f: &dyn Fn(&(Point, Point)) -> Point| {
        let r = |v: &mut dyn Iterator<Item = f32>| { let (a, b) = v.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x))); b - a };
        r(&mut parts.iter().map(|p| f(p).0)).hypot(r(&mut parts.iter().map(|p| f(p).1))) / height
    };
    Some((spread(&|p| p.1), spread(&|p| (p.0.0 - p.1.0, p.0.1 - p.1.1))))
}
/// The face is often hidden by the hand on it, so where it was counts for this long.
const HEAD_KEPT: f64 = 5.0;
/// A hand that rested may drift off the face for this long and still be resting, or on its way down.
const REST_GONE: f64 = 0.4;
/// Having rested a while, a hand may look this much larger before it's taken for held out in front.
const REST_SLACK: f32 = 0.15;

#[derive(Default)]
struct Held { gesture: Option<Gesture>, since: f64, seen: f64, fired: bool }

pub struct Recognizer {
    pub timing: Timing,
    pub motion: Motion,
    pub awake: bool,
    /// Trials and "Try it" never fall asleep.
    pub keep_awake: bool,
    /// Your own gestures that do something in the current app.
    pub customs: Vec<Custom>,
    /// Gestures that start and finish dictation, so they still work during it.
    pub toggles: Vec<Gesture>,
    pub pause_when_away: bool,
    pub click_finger: ClickFinger,
    pub controls: Controls,
    pub tweaks: BTreeMap<Gesture, Tweak>,
    /// This person's own limits.
    pub fit: Fit,
    /// The other hand is holding the modifier pose.
    pub modified: bool,
    modifier_hand: Option<ModifierHand>,
    /// Watches for a turn-on gesture of your choosing.
    wake: Held,
    /// Awake, but looking away.
    pub paused: bool,
    recording: bool,
    /// Something is waiting to be sent, so a plain fist discards it.
    pub can_discard: bool,
    t: Track,
    palm_ready: Option<(f64, Point)>,
    pinch: Option<Pinching>,
    last_click: Option<f64>,
    own: Held,
    both: Held,
    recent: VecDeque<Snap>,
    last_turn: f32,
    away_since: Option<f64>,
    blocked: BTreeMap<Gesture, f64>,
    pub gait: Gait,
    /// The latest moment that nearly matched one of your gestures, and when one last went off.
    near: Option<Near>,
    near_hinted: bool,
    last_own: f64,
    /// The latest frame.
    now: f64,
    /// The middle of your face and its height, if it's in view.
    face: Option<(Point, f32)>,
    /// Where the head was last seen, and when.
    head: Option<(Head, f64)>,
    /// The hands in view, for telling which of them rest on the face.
    seen: Vec<Seen>,
    /// How large your hand looked beside your face while it certainly rested there.
    rest_size: Option<f32>,
    /// And how large it usually looks out in the air, scrolling or moving the cursor, with how many frames say so.
    air_size: Option<(f32, u32)>,
    arm: Arm,
    /// When a hand last rested on the face.
    last_rest: f64,
    /// The hand followed is resting on the face.
    resting: bool,
    /// The hand first in view is resting, so the other one is followed instead: when that was last seen.
    passed_over: Option<f64>,
    /// The latest movement that went as far as a swipe, and why it wasn't one if it wasn't.
    pub stroke: Option<(Gesture, Stroke, Option<Everyday>)>,
}

/// Why a movement that went far enough isn't a swipe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Everyday { /** Unhurried, like a hand moving while you talk. */ Slow, /** One of many movements, as when you talk. */ Restless, /** Not in one go. */ Short, /** Set off from the face. */ FromFace, /** At the face just now. */ AtFace, /** The hand came into the picture like that. */ Arriving, /** Leaning over, or not held that way for most of it. */ Turned, /** The hand wasn't open. */ Closed,
    /** Fingers sideways at the face, as in scratching. */ Sideways, /** The hand is on its way down, out of view. */ Lowering }

fn opposite(g: Gesture) -> Gesture {
    match g {
        Gesture::SwipeLeft => Gesture::SwipeRight,
        Gesture::SwipeRight => Gesture::SwipeLeft,
        Gesture::SwipeUp => Gesture::SwipeDown,
        _ => Gesture::SwipeUp,
    }
}

/// How far a finger reaches from the wrist, compared with its knuckle.
fn finger_reach(h: &Hand, f: ClickFinger) -> Option<f32> {
    let (knuckle, tip) = match f { ClickFinger::Off | ClickFinger::Touch => return None, ClickFinger::Middle => (9, 12), ClickFinger::Ring => (13, 16), ClickFinger::Little => (17, 20) };
    Some(dist(h.pts[tip], h.pts[0]) / dist(h.pts[knuckle], h.pts[0]).max(1e-4))
}

fn pose_gesture(pose: Pose) -> Option<Gesture> {
    Some(match pose {
        Pose::One => Gesture::One,
        Pose::Two => Gesture::Two,
        Pose::Thumb => Gesture::ThumbsUp,
        Pose::ThumbDown => Gesture::ThumbsDown,
        Pose::ThumbLeft => Gesture::ThumbLeft,
        Pose::RockOn => Gesture::RockOn,
        Pose::Chin => Gesture::Chin,
        _ => return None,
    })
}

impl Held {
    /// Fires once the gesture has been there for `hold`, and again when it has gone.
    fn update(&mut self, now_seen: Option<Gesture>, hold: f64, release: f64, now: f64, events: &mut Vec<Event>) {
        if now_seen.is_some() && now_seen == self.gesture {
            self.seen = now;
        } else if self.gesture.is_none() || now - self.seen > release {
            self.end(events);
            *self = Held { gesture: now_seen, since: now, seen: now, fired: false };
        }
        if let Some(g) = self.gesture && !self.fired && now_seen.is_some() && now - self.since >= hold {
            self.fired = true;
            events.push(Event::Do(g));
        }
    }
    fn end(&mut self, events: &mut Vec<Event>) {
        if let Some(g) = self.gesture.take() && self.fired { events.push(Event::End(g)) }
        self.fired = false;
    }
}

impl Recognizer {
    pub fn new(timing: Timing, motion: Motion) -> Self {
        Recognizer { timing, motion, awake: false, keep_awake: false, customs: vec![], toggles: vec![],
                     pause_when_away: true, click_finger: ClickFinger::Ring, controls: Controls::default(), tweaks: BTreeMap::new(), fit: Fit::default(), modified: false,
                     modifier_hand: None, wake: Held::default(), paused: false, recording: false, can_discard: false, t: Track::default(),
                     palm_ready: None, pinch: None, last_click: None, own: Held::default(), both: Held::default(),
                     recent: VecDeque::new(), last_turn: 0.0, away_since: None, blocked: BTreeMap::new(), gait: Gait::new(), near: None, near_hinted: false, last_own: f64::MIN, now: 0.0, face: None, head: None, seen: vec![], rest_size: None, air_size: None, arm: Arm::default(), last_rest: f64::MIN, resting: false, passed_over: None, stroke: None }
    }

    /// While dictating, only the end of the gesture, a fist, and start/finish gestures count.
    pub fn set_recording(&mut self, on: bool) { self.recording = on }

    /// Forget everything in progress. Anything being held is the caller's to let go of.
    pub fn reset(&mut self) {
        (self.t, self.pinch, self.palm_ready, self.paused, self.away_since) = (Track::default(), None, None, false, None);
        (self.own, self.both, self.wake, self.modifier_hand, self.modified) = (Held::default(), Held::default(), Held::default(), None, false);
        (self.passed_over, self.resting) = (None, false);
        self.recent.clear();
    }

    /// Whether this held gesture is in view in the latest frame, rather than just not yet ended.
    pub fn showing_now(&self, g: Gesture) -> bool {
        let pose = self.t.pose.and_then(pose_gesture) == Some(g) && self.t.seen >= self.now;
        pose || self.own.gesture == Some(g) && self.own.seen >= self.now
    }

    pub fn update(&mut self, scene: &Scene, now: f64) -> Vec<Event> {
        self.now = now;
        self.face = scene.face.as_ref().map(|f| (((f.pts[10].0 + f.chin().0) / 2.0, (f.pts[10].1 + f.chin().1) / 2.0), f.height));
        let mut events = vec![];
        self.notice_away(scene, now);
        let empty = Scene::default();
        let scene = if self.paused { &empty } else { scene };
        self.notice_rest(scene, now);
        let split = self.split_modifier(scene, now);
        let scene = &split;
        self.gait.update(scene, now);

        self.recent.push_back(Snap { t: now, scene: scene.clone() });
        while self.recent.front().is_some_and(|s| now - s.t > 3.6) { self.recent.pop_front(); }
        self.turn_on(scene, now, &mut events);

        // Your own gestures come first: while one is showing, the built-in ones are quiet.
        let custom_cursor = matches!(self.controls.cursor, Some(Gesture::Custom(_)));
        let busy = !self.awake || (self.pinch.is_some() && !custom_cursor);
        let own = if busy { None } else { self.own_pose(scene) };
        let hold = own.map_or(self.timing.count_hold, |g| self.hold_of(g));
        let release = if self.own.gesture == Some(Gesture::Chin) { self.timing.chin_release } else { 0.25 };
        let mut mine = vec![];
        if !busy && !self.recording { self.watch_near(scene, now, &mut events) }
        self.own.update(own, hold, release, now, &mut mine);
        if !busy && !self.recording && let Some(g) = self.own_movement() { mine.push(Event::Do(g)); self.recent.clear() }
        if mine.iter().any(|e| matches!(e, Event::Do(_))) { self.last_own = now }
        // Turning on and the cursor do nothing else.
        events.extend(mine.into_iter().filter(|e| !matches!(e, Event::Do(g) | Event::End(g) if self.is_control(*g))));
        // The built-in ones leave a hand on your face alone. Yours may well cross it, so they see everything.
        let left = self.without_resting(scene, &mut events);
        let scene = left.as_ref().unwrap_or(scene);
        let open = |h: &Option<Hand>| h.as_ref().is_some_and(|h| h.pose.is_open());
        let both_open = open(&scene.hand) && open(&scene.other);
        let both = (!busy && !self.recording && own.is_none() && both_open && !self.resting && !self.standard_off(Gesture::BothPalms)).then_some(Gesture::BothPalms);
        let hold = self.hold_of(Gesture::BothPalms);
        self.both.update(both, hold, 0.25, now, &mut events);
        let quiet = own.is_some() || (both_open && self.awake);

        match &scene.hand {
            None => {
                let patience = if self.t.pose == Some(Pose::Chin) { 0.8 } else { 0.25 };
                // Lowering your hand out of view must never finish a downward swipe.
                if self.t.last_hand.is_none_or(|t| now - t > patience) || self.paused {
                    self.end_pose(&mut events);
                    self.t = Track::default();
                    self.let_go(&mut events);
                } else if self.t.last_hand.is_some_and(|t| now - t > 0.15) {
                    self.t.trail.clear();
                    self.t.still_since = None;
                }
            }
            Some(hand) => {
                self.t.last_hand = Some(now);
                self.track_pose(hand, now, &mut events);
                events.extend(self.held_pose(hand, quiet, now));
                if self.awake && !self.recording {
                    self.cursor(scene, hand, own, now, &mut events);
                    if self.pinch.is_none() && !quiet {
                        events.extend(self.swipe(hand, now));
                        events.extend(self.scroll(hand, now));
                    }
                }
            }
        }
        events
    }

    // ---- near misses ----
    /// Notes the closest near miss of your gestures, and hints at it if nothing else came of it.
    fn watch_near(&mut self, scene: &Scene, now: f64, events: &mut Vec<Event>) {
        let seen: Vec<Near> = self.customs.iter().filter(|c| self.usable(c)).filter_map(|c| {
            let score = c.score(scene, &self.recent)?;
            (1.0..NEAR).contains(&score).then(|| Near { gesture: Self::meaning(c), t: now, score })
        }).collect();
        for n in seen {
            if self.near.is_none_or(|o| now - o.t > 1.5 || n.score < o.score) { (self.near, self.near_hinted) = (Some(n), false) }
        }
        if let Some(n) = self.near && !self.near_hinted && now - n.t > 0.6 && self.last_own < n.t {
            self.near_hinted = true;
            events.push(Event::NearMiss(n.gesture, Miss::Close));
        }
    }

    // ---- looking away ----
    fn notice_away(&mut self, scene: &Scene, now: f64) {
        // If the face disappears, it counts as turned away only if it was already turning.
        let away = match &scene.face {
            Some(f) => { self.last_turn = f.turn(); self.last_turn.abs() > AWAY_TURN }
            None => self.last_turn.abs() > 0.6 * AWAY_TURN,
        };
        self.away_since = away.then(|| self.away_since.unwrap_or(now));
        let long = self.away_since.is_some_and(|t| now - t > 0.6);
        // Never in the middle of something.
        self.paused = self.pause_when_away && self.awake && !self.recording && self.pinch.is_none() && !self.keep_awake && long;
    }

    // ---- settings for single gestures ----
    fn tweak(&self, g: Gesture) -> Tweak { self.tweaks.get(&g).cloned().unwrap_or_default() }
    /// The built-in way of recognizing it is switched off.
    pub fn standard_off(&self, g: Gesture) -> bool { let t = self.tweak(g); t.off || t.only_mine }
    fn is_control(&self, g: Gesture) -> bool { [self.controls.turn_on, self.controls.cursor, self.controls.scroll_with.gesture()].contains(&Some(g)) }
    fn hold_of(&self, g: Gesture) -> f64 {
        let usual = match g { Gesture::ThumbsUp | Gesture::ThumbsDown => self.timing.thumb_hold, Gesture::Chin => self.timing.chin_hold, _ => self.timing.count_hold };
        self.tweak(g).hold.unwrap_or(usual)
    }
    /// What a recording of yours stands for.
    fn meaning(c: &Custom) -> Gesture { c.replaces.unwrap_or(Gesture::Custom(c.id)) }
    fn usable(&self, c: &Custom) -> bool { !self.tweak(Gesture::Custom(c.id)).off && !c.replaces.is_some_and(|g| self.tweak(g).off) }

    // ---- your own ----
    fn own_pose(&self, scene: &Scene) -> Option<Gesture> {
        let cursor_only = self.pinch.is_some(); // only the cursor's own shape matters while it's moving
        self.customs.iter().filter(|c| self.usable(c))
            .filter(|c| !cursor_only || self.controls.cursor == Some(Self::meaning(c)))
            .filter(|c| !self.recording || self.toggles.contains(&Self::meaning(c)) || self.own.gesture == Some(Self::meaning(c)))
            .filter_map(|c| {
                let g = Self::meaning(c);
                // A little more forgiving once it has started, so it doesn't flicker.
                let limit = self.tweak(Gesture::Custom(c.id)).leeway.unwrap_or(1.0) * if self.own.gesture == Some(g) { 1.25 } else { 1.0 };
                c.pose_score(scene).filter(|s| *s < limit).map(|s| (s, g))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }
    fn own_movement(&self) -> Option<Gesture> {
        self.customs.iter().filter(|c| c.kind == Kind::Move && self.usable(c)).filter_map(|c| {
            let limit = self.tweak(Gesture::Custom(c.id)).leeway.unwrap_or(1.0);
            c.move_score(&self.recent).filter(|s| *s < limit).map(|s| (s, Self::meaning(c)))
        }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }

    /// Is this gesture showing right now? For a turn-on gesture of your choosing.
    fn showing(&self, g: Gesture, scene: &Scene) -> bool {
        match g {
            Gesture::Custom(_) => self.customs.iter().filter(|c| Self::meaning(c) == g).any(|c| match c.kind {
                Kind::Hold => c.pose_score(scene).is_some_and(|s| s < 1.0),
                Kind::Move => c.move_score(&self.recent).is_some_and(|s| s < 1.0),
            }),
            Gesture::BothPalms => [&scene.hand, &scene.other].iter().all(|h| h.as_ref().is_some_and(|h| h.pose.is_open())),
            _ => scene.hand.as_ref().is_some_and(|h| pose_gesture(h.pose) == Some(g)),
        }
    }
    fn turn_on(&mut self, scene: &Scene, now: f64, events: &mut Vec<Event>) {
        let Some(g) = self.controls.turn_on.filter(|_| !self.awake) else { self.wake = Held::default(); return };
        let moving = matches!(g, Gesture::Custom(id) if self.customs.iter().any(|c| c.id == id && c.kind == Kind::Move));
        let hold = if moving { 0.0 } else { self.hold_of(g) };
        let seen = self.showing(g, scene).then_some(g);
        let mut out = vec![];
        self.wake.update(seen, hold, 0.25, now, &mut out);
        if out.contains(&Event::Do(g)) {
            self.awake = true;
            events.push(Event::Wake);
            // The same showing of it mustn't also count as something else.
            self.t.fired = true;
            self.own = Held { gesture: Some(g), since: now, seen: now, fired: true };
            self.recent.clear();
        }
    }

    // ---- resting on your face ----
    /// Keeps track of which hands rest on the face. Over it isn't enough: a hand held out in front looks larger.
    fn notice_rest(&mut self, scene: &Scene, now: f64) {
        if self.fit.resting == Some(0.0) { self.seen.clear(); return }
        if let Some(f) = &scene.face { self.head = Some((f.head(), now)) }
        let head = self.head.filter(|(_, t)| now - t < HEAD_KEPT).map(|h| h.0);
        let usual = self.air_size.filter(|a| a.1 >= 15).map_or(ON_FACE, |a| (ON_FACE_OF_AIR * a.0).clamp(0.5, 0.6));
        let limit = self.fit.resting.unwrap_or(usual).max(self.rest_size.map_or(0.0, |s| 1.08 * s));
        let (mut rest_size, mut air_size) = (self.rest_size, self.air_size);
        let mut seen = vec![];
        for (k, h) in [&scene.hand, &scene.other].into_iter().enumerate().filter_map(|(k, h)| Some((k, h.as_ref()?))) {
            let c = h.center();
            // The other hand, coming up beside it, isn't the one that was there.
            let mine = |s: &&Seen| [&scene.hand, &scene.other].into_iter().flatten().all(|o| dist(s.at, o.center()) >= dist(s.at, c));
            let was = self.seen.iter().filter(|s| dist(s.at, c) < 1.2 * h.scale).filter(mine).min_by(|a, b| dist(a.at, c).total_cmp(&dist(b.at, c)));
            let looks = head.map_or(1.0, |x| h.scale / x.height);
            let on = was.and_then(|s| s.on);
            // Quick to settle at first, steady after.
            let frames = was.map_or(1, |s| s.frames.saturating_add(1));
            let size = was.map_or(looks, |s| s.size + (1.0 / frames as f32).max(0.15) * (looks - s.size));
            // The longer it has rested, the more it takes to be anything else.
            let slack = 1.0 + REST_SLACK * on.map_or(0.0, |(since, last)| ((last - since) / 2.0).min(1.0) as f32);
            // What began out in the air goes on, even across your face.
            let in_use = k == 0 && on.is_none() && (self.pinch.is_some()
                || self.t.point.is_some_and(|p| now - p.since > self.timing.scroll_hold && (dist(p.at, c) < 0.5 * h.scale || was.and_then(|s| s.out).is_some_and(|t| now - t > 0.6))));
            let over = head.is_some_and(|x| x.meets(h, if on.is_some() { 2.0 * ROOM } else { ROOM }));
            // Whatever its size, a hand that goes where the head goes is on it. That tells how large yours looks there.
            let mut path = was.map(|s| s.path.clone()).filter(|_| over && scene.face.is_some()).unwrap_or_default();
            if let Some(x) = head.filter(|_| over && scene.face.is_some()) { path.push_back((now, c, x.middle)) }
            while path.front().is_some_and(|s| now - s.0 > ALONG) { path.pop_front(); }
            let working = k == 0 && (self.pinch.as_ref().is_some_and(|p| p.moved) || self.t.point.is_some_and(|p| now - p.since > 0.5));
            // Out in the air it shows how large it looks there: on the face is smaller.
            if working && !over && now - self.last_rest > 5.0 {
                let (a, n) = air_size.unwrap_or((size, 0));
                air_size = Some((a + (1.0 / (n + 1) as f32).max(0.02) * (size - a), (n + 1).min(1000)));
                if let Some(s) = rest_size.as_mut() { *s = s.min(0.92 * size) }
            }
            let could = size < ON_FACE_MOST && !(k == 0 && (self.pinch.as_ref().is_some_and(|p| p.moved) || h.pointing().is_some_and(|l| l > POINT_DOWN)));
            // Or one that stays put on it for a good while, unless yours is known to look like that out in the air.
            let long = was.and_then(|s| s.out).is_some_and(|t| now - t > STAYS) && air_size.is_none_or(|a| a.1 < 15 || size < 0.92 * a.0);
            let along = could && head.and_then(|x| moved_apart(&path, x.height)).is_some_and(|(head, apart)| head > 0.04 && apart < 0.35 * head || long && apart < 0.08);
            if along { rest_size = Some(rest_size.map_or(size, |s: f32| s.max(size))) }
            // Leaning on it, a finger points up or across, hardly ever down. Tipped down in the first moments, it's scrolling.
            let lean = h.pointing().filter(|_| k == 0 && h.pose != Pose::Chin);
            let down = lean.is_some_and(|l| l > 0.35) && on.is_none_or(|(since, _)| now - since < 1.5) && size > 0.5;
            let touches = !down && (!in_use || along) && size < limit * slack && over
                // Hidden face: it's still there as long as the hand hasn't moved off.
                || scene.face.is_none() && on.is_some() && was.is_some_and(|s| dist(s.spot, c) < 0.6 * h.scale);
            if touches { self.last_rest = now }
            let on = if touches { Some((on.map_or(now, |o| o.0), now)) } else { on.filter(|_| !down).filter(|(since, last)| now - last < (last - since).clamp(0.07, REST_GONE)) };
            seen.push(Seen { path, at: c, t: now, size, frames, on, spot: if touches { c } else { was.map_or(c, |s| s.spot) }, out: (over && on.is_none()).then(|| was.and_then(|s| s.out).unwrap_or(now)) });
        }
        // Lost for a moment, as hands on faces often are.
        seen.extend(self.seen.iter().filter(|s| now - s.t < 1.0 && seen.iter().all(|n| dist(n.at, s.at) > 0.05)).cloned().collect::<Vec<_>>());
        (self.seen, self.rest_size, self.air_size) = (seen, rest_size, air_size);
    }
    fn rests(&self, h: &Hand) -> bool { let c = h.center(); self.seen.iter().any(|s| s.t >= self.now && s.at == c && s.on.is_some()) }

    /// The picture without a resting hand, if there's another one to follow; a finger on the chin is a gesture, though.
    fn without_resting(&mut self, scene: &Scene, events: &mut Vec<Event>) -> Option<Scene> {
        let idle = |h: &Option<Hand>| h.as_ref().is_some_and(|h| self.rests(h));
        let (first, second) = (idle(&scene.hand), idle(&scene.other));
        let chin = self.t.pose == Some(Pose::Chin) || scene.hand.as_ref().is_some_and(|h| h.pose == Pose::Chin);
        let pass = if self.passed_over.is_some() {
            // What the other hand is doing goes on when this one leaves the face, or that one blurs for a moment.
            if scene.other.is_some() { self.passed_over = Some(self.now) }
            let doing = self.recording || self.pinch.is_some() || self.t.fired;
            self.passed_over.is_some_and(|t| self.now - t < 0.25) && (first || doing) && (!second || doing)
        } else { first && !second && scene.other.is_some() && !chin && !self.recording };
        if pass != self.passed_over.is_some() {
            // Another hand from here on.
            self.end_pose(events);
            self.let_go(events);
            (self.t, self.passed_over) = (Track::default(), pass.then_some(self.now));
        }
        self.resting = first && !pass;
        if !pass && !(second && !self.recording) { return None }
        let mut rest = scene.clone();
        if pass { rest.hand = rest.other.take() } else { rest.other = None }
        Some(rest)
    }

    // ---- the modifier hand ----
    /// Takes the hand holding the modifier pose out of the picture, and notes whether it is there.
    /// Once it counts, that hand is followed by where it is rather than by its shape, since a fist is
    /// often misread for a frame or two and a moving hand blurs away.
    fn split_modifier(&mut self, scene: &Scene, now: f64) -> Scene {
        let want = match self.controls.modifier {
            Modifier::Off => None, Modifier::Fist => Some(Pose::Fist), Modifier::Palm => Some(Pose::Palm), Modifier::OneFinger => Some(Pose::One),
        };
        let Some(want) = want.filter(|_| self.awake) else {
            (self.modifier_hand, self.modified) = (None, false);
            return scene.clone();
        };
        // Your chin on your fist changes nothing about what the other hand does.
        let idle: Vec<Point> = [&scene.hand, &scene.other].into_iter().flatten().filter(|h| self.rests(h)).map(Hand::center).collect();
        let is = |h: &Hand| !idle.contains(&h.center()) && (h.pose == want || want == Pose::Fist && h.pose == Pose::None && h.nearly_fist());
        let away = |h: &Hand, at: Point| dist(h.center(), at) / h.scale;
        let hands: Vec<&Hand> = [&scene.hand, &scene.other].into_iter().flatten().collect();

        if !self.modified {
            // Counts from when the shape first showed, even before the other hand came up.
            let before = self.modifier_hand.as_ref().filter(|m| now - m.seen <= 0.2);
            let found = hands.iter().copied().filter(|h| is(h)).min_by(|a, b| {
                let far = |h: &Hand| before.map_or(0.0, |m| away(h, m.at));
                far(a).total_cmp(&far(b))
            });
            match found {
                Some(h) => {
                    let since = before.filter(|m| away(h, m.at) < 1.0).map_or(now, |m| m.since);
                    self.modifier_hand = Some(ModifierHand { at: h.center(), since, seen: now, changed: None, main: None });
                    if hands.len() < 2 || self.pinch.is_some() || now - since < MODIFIER_HOLD { return scene.clone() }
                    self.modified = true;
                    // What was followed until now may have been this very hand.
                    if scene.hand.as_ref().is_some_and(|m| m.center() == h.center()) { self.t = Track::default() }
                }
                None => {
                    if before.is_none() { self.modifier_hand = None }
                    return scene.clone();
                }
            }
        }

        let Some(m) = self.modifier_hand.as_mut() else { return scene.clone() };
        let cost = |h: &Hand| away(h, m.at) + if is(h) { 0.0 } else { 0.5 };
        let mut mine = (0..hands.len()).min_by(|&a, &b| cost(hands[a]).total_cmp(&cost(hands[b])));
        // Only one hand left: is it this one, or the one making the gesture?
        if let [only] = hands[..] {
            let main = m.main.map_or(1.5, |at| away(only, at)) + if is(only) { 0.5 } else { 0.0 };
            if main < cost(only) { mine = None }
        }
        let main = (0..hands.len()).find(|&i| Some(i) != mine).map(|i| hands[i].clone());
        if let Some(h) = &main { m.main = Some(h.center()) }
        if let Some(h) = mine.map(|i| hands[i]) {
            (m.at, m.seen) = (h.center(), now);
            // Unclear shapes don't end it; clearly making another one does. A thumb often sticks out of a fist.
            let same = is(h) || h.pose == Pose::None || want == Pose::Fist && matches!(h.pose, Pose::Thumb | Pose::ThumbDown | Pose::ThumbLeft);
            m.changed = (!same).then(|| m.changed.unwrap_or(now));
        }
        if now - m.seen > MODIFIER_LOST || m.changed.is_some_and(|t| now - t >= MODIFIER_CHANGED) {
            (self.modifier_hand, self.modified) = (None, false);
            return scene.clone();
        }
        let mut rest = scene.clone();
        (rest.hand, rest.other) = (main, None);
        rest
    }

    // ---- held poses ----
    fn end_pose(&mut self, events: &mut Vec<Event>) {
        if self.t.fired && !self.t.switched && let Some(g) = self.t.pose.and_then(pose_gesture) { events.push(Event::End(g)) }
        (self.t.fired, self.t.switched) = (false, false);
    }

    fn track_pose(&mut self, hand: &Hand, now: f64, events: &mut Vec<Event>) {
        let pose = hand.pose;
        let current = self.t.pose.unwrap_or(Pose::None);
        if self.t.pose == Some(pose) {
            (self.t.seen, self.t.chin_fist) = (now, None);
            return;
        }
        let mut grace = match current {
            Pose::Chin if self.t.fired => self.timing.chin_release,
            p if pose == Pose::None && p.is_open() => BLUR_GRACE,
            _ if pose == Pose::Pinch => 0.04, // quick pinches are over soon
            _ => GRACE,
        };
        if current == Pose::Chin && self.t.fired && self.recording {
            // A fist held right there throws the recording away. A lowered hand moves, so it doesn't.
            if pose == Pose::Fist {
                let (since, at) = *self.t.chin_fist.get_or_insert((now, hand.center()));
                if dist(at, hand.center()) < 0.5 * hand.scale {
                    grace = f64::MAX;
                    if now - since >= DISCARD_HOLD {
                        events.push(Event::Fist);
                        grace = 0.0;
                    }
                }
            } else { self.t.chin_fist = None }
        }
        if current == Pose::None || now - self.t.seen > grace {
            let discarded = events.last() == Some(&Event::Fist);
            self.end_pose(events);
            // Any other pose in between means the palm wasn't curling up.
            if !matches!(pose, Pose::Palm | Pose::Fist | Pose::None) { self.palm_ready = None }
            if !pose.is_open() && pose != Pose::None { self.t.after_swipe = false }
            (self.t.pose, self.t.since, self.t.seen, self.t.fired, self.t.hinted) = (Some(pose), now, now, discarded, false);
            (self.t.chin_fist, self.t.still_at) = (None, None);
        }
    }

    fn held_pose(&mut self, hand: &Hand, quiet: bool, now: f64) -> Option<Event> {
        if self.t.pose != Some(hand.pose) { return None }
        if matches!(hand.pose, Pose::Palm | Pose::Fist) { self.remember(hand, now) }
        let held = now - self.t.since;
        let watched = self.t.trail.front().map_or(0.0, |s| now - s.t);
        // A raised hand counts, thumb out or alongside: four fingers up is what matters.
        if self.resting { self.palm_ready = None }
        else if hand.pose.is_open() && self.is_still(hand) && held >= 0.3 && watched >= 0.25 { self.palm_ready = Some((now, hand.center())) }
        if self.t.fired { return None }
        // Nothing shown while leaning on it counts, nor does the time it was. A finger on the chin does.
        if self.resting && !self.recording && hand.pose != Pose::Chin { (self.t.still_at, self.t.since) = (None, now); return None }
        let tm = &self.timing;
        let event = if self.recording {
            let toggle = pose_gesture(hand.pose).filter(|g| self.toggles.contains(g) && !self.standard_off(*g));
            match hand.pose {
                Pose::Fist if held >= DISCARD_HOLD && self.is_still(hand) => Event::Fist,
                _ if toggle.is_some_and(|g| held >= self.hold_of(g)) => Event::Do(toggle?),
                _ => return None,
            }
        } else if !self.awake {
            if self.controls.turn_on.is_some() || !hand.pose.is_open() { return None }
            // Strict, so a hand passing by or wiping your eye doesn't count: the whole hold has to be
            // straight up, flat to the camera and in one place.
            if !hand.raised_straight() { self.t.still_at = None; return None }
            if now - self.still_since(hand, now, false) >= self.timing.wake_hold {
                self.awake = true;
                self.palm_ready = None;
                Event::Wake
            } else { return None }
        } else {
            match hand.pose {
                Pose::Fist if held >= tm.fist_hold => {
                    let curled = self.palm_ready.take().is_some_and(|(t, at)|
                        self.t.since - t < CURL_WINDOW && dist(at, hand.center()) < 1.2 * hand.scale);
                    if curled && self.controls.curl_off {
                        self.awake = self.keep_awake;
                        Event::Sleep
                    } else if self.can_discard { Event::Fist } else { self.t.fired = true; return None }
                }
                p => {
                    let g = pose_gesture(p)?;
                    if self.standard_off(g) || self.is_control(g) || quiet && g != Gesture::Chin { return None }
                    if self.t.after_swipe && p.is_open() { return None }
                    // Mid-scroll, the little finger can flick out: that's still the scroll, not rock on.
                    if g == Gesture::RockOn && self.t.point.is_some() { return None }
                    // Finger counts are shown deliberately: upright and flat to the camera.
                    let counting = matches!(g, Gesture::One | Gesture::Two);
                    if counting && !hand.upright_and_flat() {
                        self.t.still_at = None;
                        // Held a while like that: say why nothing happens.
                        if held >= self.hold_of(g) + 0.4 && self.is_still(hand) && !self.t.hinted {
                            self.t.hinted = true;
                            return Some(Event::NearMiss(g, Miss::Tilted));
                        }
                        return None;
                    }
                    // Counted from when the hand stopped, not from when the shape first showed.
                    let held = now - self.still_since(hand, now, g == Gesture::Chin);
                    if held < self.hold_of(g) { return None }
                    Event::Do(g)
                }
            }
        };
        self.t.fired = true;
        self.t.switched = matches!(event, Event::Wake | Event::Sleep);
        Some(event)
    }

    fn remember(&mut self, hand: &Hand, now: f64) {
        if self.t.trail.back().is_some_and(|s| s.t == now) { return }
        let at = self.steady_center(hand);
        // Curved and tilted hands sweep too; a pinch or fist is the hand coming back.
        let sweeps = !matches!(hand.pose, Pose::Pinch | Pose::Bunch | Pose::Fist | Pose::Thumb | Pose::ThumbDown | Pose::ThumbLeft | Pose::Chin);
        self.t.path.push_back(Step { t: now, at, size: hand.scale, open: hand.pose.is_open(), level: hand.level(), lean: hand.lean(), sideways: hand.sideways(), at_face: self.at_face(hand), edge: hand.at_edge() });
        while self.t.path.front().is_some_and(|s| now - s.t > PATH) { self.t.path.pop_front(); }
        self.t.trail.push_back(Mark { size: hand.scale, t: now, at, sweeps, open: hand.pose.is_open(), level: hand.level() });
        while self.t.trail.front().is_some_and(|s| now - s.t > self.motion.swipe_window) { self.t.trail.pop_front(); }
    }

    /// Fingertips on the face or in the hair, and the hand no nearer the camera than the face is. Reaching
    /// out in front of it, as for a swipe, the hand looks larger.
    fn at_face(&self, hand: &Hand) -> bool {
        let Some((c, height)) = self.face else { return false };
        let over = |p: Point| ((p.0 - c.0) / (0.42 * height)).hypot((p.1 - (c.1 - 0.1 * height)) / (0.65 * height)) < 1.0;
        hand.scale < self.fit.in_front.unwrap_or(self.motion.swipe_in_front) * height && [8, 12, 16].iter().filter(|&&i| over(hand.pts[i])).count() >= 2
    }

    /// The movement that ends now, back to where the hand set off in this direction.
    pub fn stroke_of(&self, g: Gesture) -> Stroke {
        let way = if matches!(g, Gesture::SwipeRight | Gesture::SwipeDown) { 1.0 } else { -1.0 };
        let along = |p: Point| way * if matches!(g, Gesture::SwipeLeft | Gesture::SwipeRight) { p.0 } else { p.1 };
        let p: Vec<&Step> = self.t.path.iter().collect();
        let Some(end) = p.last() else { return Stroke::default() };
        let mut sizes: Vec<f32> = p.iter().filter(|s| end.t - s.t < 0.3).map(|s| s.size).collect();
        sizes.sort_by(f32::total_cmp);
        let size = sizes[sizes.len() / 2].max(1e-4);
        // Over three frames, so one frame of jitter is neither a start nor a burst.
        let pace = |i: usize| { let (a, b) = (p[i.saturating_sub(1)], p[(i + 1).min(p.len() - 1)]); if b.t > a.t { along((b.at.0 - a.at.0, b.at.1 - a.at.1)) / size / (b.t - a.t) as f32 } else { 0.0 } };
        // It may have just stopped.
        let last = (0..p.len()).rev().take_while(|&i| end.t - p[i].t < 0.2).find(|&i| pace(i) > SETS_OFF).unwrap_or(p.len() - 1);
        let mut start = last;
        // One slow frame on the way is the tracker, not a stop.
        while start > 0 && (pace(start - 1) > SETS_OFF || start > 1 && pace(start - 2) > SETS_OFF) { start -= 1 }
        let s = &p[start..=last];
        let share = |f: fn(&Step) -> bool| s.iter().filter(|x| f(x)).count() as f32 / s.len() as f32;
        // Where it was just before setting off.
        let before: Vec<_> = p.iter().filter(|x| x.t > p[start].t - 0.2 && x.t <= p[start].t + 0.04).collect();
        Stroke {
            distance: along((p[last].at.0 - s[0].at.0, p[last].at.1 - s[0].at.1)) / size,
            speed: (start..=last).map(pace).fold(0.0, f32::max), now: pace(p.len() - 1),
            seconds: p[last].t - s[0].t, open: share(|x| x.open), sideways: share(|x| x.sideways),
            shaped: share(if matches!(g, Gesture::SwipeLeft | Gesture::SwipeRight) { |x| !x.level } else { |x| x.level }),
            lean: s[s.len() / 2].lean, at_face: end.at_face, arriving: self.t.hand_since.is_some_and(|t| p[start].t - t < 0.1) && s[0].edge && {
                // Slanting in from below or the side. Some people raise a hand and sweep in one go, but level.
                let (dx, dy) = ((p[last].at.0 - s[0].at.0).abs(), (p[last].at.1 - s[0].at.1).abs());
                matches!(g, Gesture::SwipeUp | Gesture::SwipeDown) || dy > 0.35 * dx
            },
            settled: end.edge && s[0].at.1 > 0.6 && p[start].t - p[0].t > 0.35
                && p.iter().filter(|x| x.t <= p[start].t && x.t > p[start].t - 0.35).all(|x| x.level && !x.sideways && dist(x.at, s[0].at) < 0.3 * size),
            turns: {
                // Each time the hand, on the move, heads another way than it last did.
                let step = |i: usize| ((p[i + 2].at.0 - p[i].at.0) / size, (p[i + 2].at.1 - p[i].at.1) / size, (p[i + 2].t - p[i].t).max(1e-3) as f32);
                let mut heading: Option<Point> = None;
                (0..start.saturating_sub(2)).fold(0, |n, i| {
                    let (x, y, dt) = step(i);
                    if x.hypot(y) / dt < 2.5 { return n }
                    let turned = heading.is_some_and(|h| h.0 * x + h.1 * y < 0.0);
                    if heading.is_none() || turned { heading = Some((x, y)) }
                    n + turned as u32
                })
            },
            from_face: before.iter().filter(|x| x.at_face).count() * 2 > before.len(),
            size: self.face.map_or(0.0, |f| size / f.1),
        }
    }

    /// Real swipes are quick, made with an open hand, and set off from the air in front of you.
    fn everyday(&self, g: Gesture, s: &Stroke) -> Option<Everyday> {
        let upright = matches!(g, Gesture::SwipeLeft | Gesture::SwipeRight);
        let mine = self.fit.swipes.get(&g);
        if s.speed < mine.map_or(self.motion.swipe_speed, |m| m.speed) { return Some(Everyday::Slow) }
        // Most of the way was something else, such as the tracker finding its place again.
        if s.distance < 0.6 * self.need(g) { return Some(Everyday::Short) }
        if s.arriving { return Some(Everyday::Arriving) }
        if s.shaped < 0.6 { return Some(Everyday::Turned) }
        // Level hands don't scratch or brush. An upright one may, unless it's really quick.
        let quick = s.speed >= self.motion.swipe_quick;
        if upright && s.from_face && !quick { return Some(Everyday::FromFace) }
        // It may be going to the face, or just past it: the next moments tell.
        if upright && s.turns >= RESTLESS && !quick { return Some(Everyday::Restless) }
        if upright && s.at_face && (!quick || s.now < 3.0) { return Some(Everyday::AtFace) }
        if s.open < if upright { 0.5 } else { 0.3 } { return Some(Everyday::Closed) }
        if upright { return (s.lean > mine.map_or(self.motion.swipe_lean, |m| m.lean)).then_some(Everyday::Turned) }
        if s.sideways > 0.5 && s.from_face || s.sideways > 0.5 && self.t.path.iter().rev().take(6).any(|x| x.at_face) { return Some(Everyday::Sideways) }
        // A swipe down is over in a palm length or two, so by now it's slowing. A hand on its way to
        // your lap is still speeding up.
        if s.distance > 3.0 || g == Gesture::SwipeDown && !s.settled && s.now > 0.9 * s.speed { return Some(Everyday::Lowering) }
        None
    }

    /// The hand's middle, without the rocking of walking.
    fn steady_center(&self, hand: &Hand) -> Point {
        let (c, sway) = (hand.center(), if self.controls.steady_walk { self.gait.sway() } else { (0.0, 0.0) });
        (c.0 - sway.0, c.1 - sway.1)
    }

    /// When this showing of the pose came to rest in one place. `anywhere` ignores where it is.
    fn still_since(&mut self, hand: &Hand, now: f64, anywhere: bool) -> f64 {
        let at = self.steady_center(hand);
        let still = match self.t.still_at {
            Some((t, a)) if anywhere || dist(a, at) < COUNT_STILL * hand.scale => t,
            _ => { self.t.still_at = Some((now, at)); now }
        };
        still.max(self.t.since)
    }

    fn is_still(&self, hand: &Hand) -> bool {
        let spread = |f: fn(&Point) -> f32| {
            let v = self.t.trail.iter().map(|s| f(&s.at));
            v.clone().fold(f32::MIN, f32::max) - v.fold(f32::MAX, f32::min)
        };
        spread(|p| p.0).max(spread(|p| p.1)) < 0.5 * hand.scale
    }

    // ---- the cursor ----
    /// The hand shape that moves the cursor: a built-in pose, or one of yours.
    fn cursor_pose(&self) -> Result<Pose, Gesture> {
        match self.controls.cursor {
            None => Ok(Pose::Pinch),
            Some(g @ Gesture::Custom(_)) => Err(g),
            Some(g) => Ok([Pose::One, Pose::Two, Pose::Thumb, Pose::ThumbDown].into_iter()
                .find(|p| pose_gesture(*p) == Some(g)).unwrap_or(Pose::Pinch)),
        }
    }

    fn cursor(&mut self, scene: &Scene, hand: &Hand, own_now: Option<Gesture>, now: f64, events: &mut Vec<Event>) {
        let shape = self.cursor_pose();
        let sway = self.gait.sway();
        let (held, now_showing, since) = match shape {
            Ok(p) => (self.t.pose == Some(p), hand.pose == p, self.t.since),
            Err(g) => (self.own.gesture == Some(g), own_now == Some(g), self.own.since),
        };
        if !held { self.let_go(events); return }
        if !now_showing { return } // opening up: hold still until we're sure
        let at = hand.center();
        if self.pinch.is_none() {
            if self.resting && shape.is_ok() || now - since < self.timing.pinch_hold { return }
            // A hand curled on its way back from a swipe looks like a pinch, but it's moving fast.
            if self.speed(hand, now) > PINCH_STILL { return }
            let c = &self.controls;
            let steady = Steadier::new(hand, sway, now, c.steady_walk, c.steadiness);
            self.pinch = Some(Pinching { flick: None, touch: TOUCH_TIPS.map(|t| Toucher::new(tip_gap(hand, t))), near: None, seen: now, start: steady.raw(hand, sway), steady, moved: false,
                                         used: false, two: None, two_seen: now, dial: None });
        }
        let two_hands = self.controls.two_hands;
        let Some(p) = self.pinch.as_mut() else { return };
        p.seen = now;
        let here = p.steady.raw(hand, sway);
        // The second hand: pulling apart zooms, moving together drags.
        match scene.other.as_ref().filter(|o| two_hands && shape.is_ok_and(|s| o.pose == s)) {
            Some(o) => {
                let (gap, size) = (dist(at, o.center()), hand.scale.max(o.scale));
                p.two_seen = now;
                p.used = true;
                let start = match &mut p.two {
                    None => { p.two = Some(Two::Deciding { hands: (at, o.center()) }); return }
                    Some(Two::Deciding { hands }) => Some(*hands),
                    Some(Two::Zoom { gap: last }) => {
                        let steps = ((gap - *last) / size / 0.5).trunc();
                        if steps != 0.0 { *last += steps * 0.5 * size; events.push(Event::Zoom(steps as i32)) }
                        return;
                    }
                    Some(Two::Ignored) => return,
                    Some(Two::Drag | Two::Resting) => None,
                };
                if let Some((a, b)) = start {
                    let first = dist(a, b);
                    // Zooming and dragging both move the two hands; one moving alone is just the cursor.
                    let (mine, other) = (dist(a, at) / size, dist(b, o.center()) / size);
                    if (gap - first).abs() > 0.5 * size && mine > 0.15 && other > 0.15 { p.two = Some(Two::Zoom { gap: first }) }
                    else if mine > 0.5 && other > 0.3 {
                        events.push(Event::DragStart);
                        p.two = Some(Two::Drag);
                        p.moved = true;
                        p.steady.restart(hand, sway, now);
                    } else if mine > 0.5 && other < 0.15 {
                        p.two = Some(Two::Resting);
                        p.steady.restart(hand, sway, now); // carry on from here, without a jump
                    }
                    return;
                }
            }
            // After zooming, the first hand waits a moment, so lowering the other doesn't move the cursor.
            None if matches!(p.two, Some(Two::Ignored)) => {
                if now - p.two_seen < AFTER_ZOOM { return }
                p.two = None;
                p.steady.restart(hand, sway, now);
                return;
            }
            None if p.two.is_some() && now - p.two_seen > GRACE => {
                if matches!(p.two, Some(Two::Drag)) { events.push(Event::DragEnd) }
                p.two = if matches!(p.two, Some(Two::Zoom { .. })) { Some(Two::Ignored) } else { None };
                p.steady.restart(hand, sway, now);
                return;
            }
            // A blink of the other hand going: hold still, unless it was only resting.
            None if matches!(p.two, Some(Two::Deciding { .. } | Two::Zoom { .. })) => return,
            None => {}
        }

        // Tilting the hand moves the cursor on, to reach further than the arm does. Only with one hand.
        let (mut turn, mut turning) = (0.0, false);
        if !self.controls.turn_cursor || p.two.is_some() { p.dial = None } else {
            let last = p.dial.as_ref().map_or(now, |d| d.t);
            let d = p.dial.get_or_insert_with(|| Dial::new(hand, now));
            turning = d.out;
            turn = d.next(hand, self.fit.turn.unwrap_or_default(), &mut self.arm, now) * (now - last).min(0.1) as f32;
            // Level again: the hand carries on from here. Its own way back moves nothing.
            if turning && !d.out { p.start = here; p.steady.restart(hand, sway, now) }
            turning = d.out;
        }

        // Touching the little finger to the pinch clicks, the middle finger right clicks, once per touch.
        // While one comes over, the cursor waits.
        let using = [self.click_finger == ClickFinger::Touch, self.controls.right_click];
        if using.iter().any(|u| *u) {
            let (mut clicked, mut busy) = (None, false);
            let waited = p.near.is_some_and(|t| now - t > FLICK_WITHIN);
            let touch = [self.fit.touch.unwrap_or(TOUCH), TOUCH];
            for (k, f) in p.touch.iter_mut().enumerate().filter(|(k, _)| using[*k]) {
                let gap = tip_gap(hand, TOUCH_TIPS[k]);
                if f.touching {
                    if gap > UNTOUCH { f.touching = false }
                } else if gap < touch[k] {
                    f.touching = true;
                    clicked = clicked.or(Some(k));
                }
                let coming = gap < f.rest - TOUCH_NEAR * (f.rest - TOUCH);
                // Halfway there for a while is just a new grip, so it stops holding the cursor up.
                if coming && !f.touching && waited { f.rest = gap.max(UNTOUCH) }
                else if f.touching || coming { busy = true }
                else { f.rest += 0.1 * (gap.max(UNTOUCH) - f.rest) }
            }
            if let Some(k) = clicked {
                p.used = true;
                p.near.get_or_insert(now);
                let e = if k == 0 { self.click(now) } else { Event::RightClick };
                events.push(e);
                return;
            }
            if busy { p.near.get_or_insert(now); return }
            if p.near.take().is_some() {
                // Carry on from here, so the finger's movement doesn't move the cursor.
                p.start = here;
                p.steady.restart(hand, sway, now);
                return;
            }
        }
        // Flicking a finger clicks. Meanwhile the cursor waits, so the click lands where you aimed.
        if let Some(reach) = finger_reach(hand, self.click_finger) {
            let f = p.flick.get_or_insert(Flick { usual: reach, since: None, most: 0.0, frames: 0 });
            let change = (reach - f.usual) / f.usual.max(1e-3);
            let mut clicked = false;
            match f.since {
                None if change.abs() > 0.6 * FLICK => (f.since, f.most, f.frames) = (Some(now), change.abs(), 0),
                None => f.usual += 0.15 * (reach - f.usual),
                Some(t) => {
                    f.most = f.most.max(change.abs());
                    if change.abs() > FLICK { f.frames += 1 }
                    let back = change.abs() < 0.35 * FLICK;
                    if back || now - t > FLICK_WITHIN {
                        clicked = back && f.most > FLICK && f.frames >= 2 && now - t <= FLICK_WITHIN;
                        if !back { f.usual = reach } // a new grip
                        f.since = None;
                        // Carry on from here, so the finger's movement doesn't move the cursor.
                        p.start = here;
                        p.steady.restart(hand, sway, now);
                    }
                }
            }
            let waiting = f.since.is_some();
            if clicked { p.used = true; let e = self.click(now); events.push(e); return }
            if waiting { return }
        }
        if !p.moved {
            if dist(p.start, here) < CURSOR_START && turn == 0.0 { return }
            p.moved = true;
            p.steady.restart(hand, sway, now); // start from here, so the cursor doesn't jump
            events.push(Event::Grab);
            return;
        }
        let before = p.steady.at();
        let after = p.steady.next(hand, sway, now);
        // Tilting takes the palm along sideways a little, there and back, which isn't meant.
        let (dx, dy) = (if turning { 0.0 } else { after.0 - before.0 }, after.1 - before.1);
        if dx.hypot(dy) > 1e-4 { events.push(Event::Move(dx, dy)) }
        if turn != 0.0 { events.push(Event::Turn(turn)) }
    }

    fn let_go(&mut self, events: &mut Vec<Event>) {
        let Some(p) = self.pinch.take() else { return };
        if matches!(p.two, Some(Two::Drag)) { events.push(Event::DragEnd) }
        if p.moved { events.push(Event::Release) }
    }
    fn click(&mut self, now: f64) -> Event {
        let double = self.last_click.is_some_and(|t| now - t < 0.9);
        self.last_click = (!double).then_some(now);
        Event::Click(if double { 2 } else { 1 })
    }

    // ---- swipes and scrolling ----
    /// Palm lengths per second over the last tenth of a second or so.
    fn speed(&self, hand: &Hand, now: f64) -> f32 {
        let first = self.t.trail.iter().find(|s| now - s.t <= 0.12);
        match (first, self.t.trail.back()) {
            (Some(a), Some(b)) if b.t > a.t => dist(a.at, b.at) / hand.scale / (b.t - a.t) as f32,
            _ => 0.0,
        }
    }

    fn swipe(&mut self, hand: &Hand, now: f64) -> Option<Event> {
        // Left and right are an upright open hand brushing across, coming back curled so the way back
        // isn't a swipe the other way. Up and down are a level hand, palm to the floor: dropping your
        // arm or moving an upright hand around never looks like that, so they need no waiting.
        let arrived = *self.t.hand_since.get_or_insert(now);
        self.remember(hand, now);
        if now - arrived < 0.3 { return None }
        let slow = self.speed(hand, now) < RESTING;
        self.t.still_since = slow.then(|| self.t.still_since.unwrap_or(now));
        let rested = self.t.still_since.is_some_and(|s| now - s >= 0.12);

        // How far the sweeping shapes travelled, step by step, held upright or level.
        // A jump bigger than a hand can move in a frame is the tracker losing its place, not a swipe.
        // Measured by the hand's usual size here: a hand turning away looks smaller, which would stretch
        // a small movement into a swipe.
        let mut sizes: Vec<f32> = self.t.trail.iter().map(|m| m.size).collect();
        sizes.sort_by(f32::total_cmp);
        let palm = hand.scale.max(sizes[sizes.len() / 2]);
        let jump = |dt: f64| (dt as f32 * TOP_SPEED).max(0.6) * palm;
        let travel = |level: bool| {
            let (x, y) = self.t.trail.iter().zip(self.t.trail.iter().skip(1))
                .filter(|(a, b)| a.t >= self.t.rested_at && a.sweeps && b.sweeps && a.level == level && b.level == level && b.t - a.t < SWIPE_GAP && dist(a.at, b.at) < jump(b.t - a.t))
                .fold((0.0, 0.0), |(x, y), (a, b)| (x + b.at.0 - a.at.0, y + b.at.1 - a.at.1));
            (x / palm, y / palm)
        };
        // Across needs an open hand at some point: moving with two fingers up is just moving.
        let (ax, ay) = if self.t.trail.iter().any(|m| m.open && !m.level) { travel(false) } else { (0.0, 0.0) };
        let (lx, ly) = travel(true);
        let across = if ax > 0.0 { Gesture::SwipeRight } else { Gesture::SwipeLeft };
        let vertical = if ly > 0.0 { Gesture::SwipeDown } else { Gesture::SwipeUp };
        // Remember how far it got, and if the hand stops short of a swipe, say so.
        if ax.abs() > self.t.peak.0.abs() { self.t.peak.0 = ax }
        if ly.abs() > self.t.peak.1.abs() { self.t.peak.1 = ly }
        let peak = if rested { Some(std::mem::take(&mut self.t.peak)).filter(|_| !std::mem::take(&mut self.t.swiped)) } else { None };
        if rested { self.t.rested_at = now }
        let room = if self.modified { MODIFIED_SWIPE } else { 1.0 };
        let need = |g: Gesture| room * self.need(g);
        let ready = |g: Gesture| !self.standard_off(g) && !self.is_blocked(g, now);
        if let Some((px, py)) = peak {
            let short = |v: f32, g: Gesture| v.abs() >= 0.55 * need(g) && v.abs() < need(g) && ready(g);
            let g = if px > 0.0 { Gesture::SwipeRight } else { Gesture::SwipeLeft };
            if short(px, g) { return Some(Event::NearMiss(g, Miss::Short)) }
            let g = if py > 0.0 { Gesture::SwipeDown } else { Gesture::SwipeUp };
            if short(py, g) { return Some(Event::NearMiss(g, Miss::Short)) }
        }
        let g = if ax.abs() >= need(across) && ax.abs() > 1.6 * ay.abs() { across }
            else if ly.abs() >= need(vertical) && ly.abs() > 1.6 * lx.abs() { vertical } else { return None };
        if !ready(g) { return None }
        // Far enough. Is it a swipe, or the hand on its way to or from something?
        let s = self.stroke_of(g);
        let why = self.everyday(g, &s);
        self.stroke = Some((g, s, why));
        if why.is_some() { self.t.swiped = true; return None } // nothing to coach either
        self.emit_swipe(g, now)
    }

    /// How far this swipe has to go, in palm lengths: as set for it, as fitted to you, or the usual.
    fn need(&self, g: Gesture) -> f32 {
        self.tweak(g).distance.or(self.fit.swipes.get(&g).map(|f| f.distance * self.motion.distance_scale())).unwrap_or(self.motion.swipe_need(g))
    }
    fn is_blocked(&self, g: Gesture, now: f64) -> bool { self.blocked.get(&g).is_some_and(|t| now < *t) }

    fn emit_swipe(&mut self, g: Gesture, now: f64) -> Option<Event> {
        if self.is_blocked(g, now) || self.standard_off(g) { return None }
        self.t.trail.clear();
        self.t.path.clear();
        (self.t.still_since, self.t.after_swipe, self.t.peak, self.t.swiped) = (None, true, (0.0, 0.0), true);
        self.palm_ready = None;
        self.blocked.insert(opposite(g), now + self.motion.swipe_cooldown); // the hand coming back
        self.blocked.insert(g, now + 0.35); // the end of the same sweep
        Some(Event::Do(g))
    }

    fn scroll(&mut self, hand: &Hand, now: f64) -> Option<Event> {
        if self.controls.scroll_with == ScrollWith::Point { self.point_scroll(hand, now) } else { None }
    }

    /// Point at the screen to hold still; lean the finger up or down to scroll that way, faster the
    /// farther it leans. Nothing is a movement: where the finger points sets the speed.
    fn point_scroll(&mut self, hand: &Hand, now: f64) -> Option<Event> {
        if self.resting { self.t.point = None; return None }
        let lean = hand.pointing().filter(|_| hand.pose != Pose::Chin);
        match (lean, self.t.point.as_mut()) {
            (Some(l), Some(p)) => { p.seen = now; p.lean += 0.35 * (l - p.lean) }
            (Some(l), None) => self.t.point = Some(Pointing { since: now, seen: now, lean: l, at: hand.center() }),
            (None, Some(p)) if now - p.seen > POINT_GONE => self.t.point = None,
            _ => {}
        }
        let p = self.t.point?;
        if now - p.since < self.timing.scroll_hold || now - p.seen > 0.0 { return None }
        point_speed(p.lean).map(Event::Scroll)
    }
}
