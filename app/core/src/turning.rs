//! Turning a pinching hand around an upright pole through it, like a key in a lock overhead or a swivel chair, moves the
//! cursor along, together with moving the hand: so far for each degree, and back when it turns back. Held at any angle, it stays put.
//!
//! A camera sees that turn far less directly than a tilt: the palm gets a little narrower, the pinch in front of it
//! goes across it, and one side of the hand gets further away. So the hand as it was when the pinch began, in three
//! dimensions, is turned until it fits what's seen now. That trembles by about a degree, which is a finger's width on
//! the screen, so a hand that isn't surely turning is held still, and what a moving arm explains isn't counted.
use crate::poses::{Hand, Point};
use std::collections::VecDeque;

/// The palm, and the tips of thumb and index finger, which stand out in front of it.
const FITTED: [usize; 8] = [0, 1, 5, 9, 13, 17, 4, 8];
/// Depth counts for this much of what width and height do. The tracker guesses it.
const DEPTH: f32 = 0.4;
/// How far the picture is from the lens, in picture heights: what a webcam about 70 degrees wide has.
const LENS: f32 = 1.27;
/// From the elbow to the wrist, in palm lengths, on the short side. An arm swinging sideways from the elbow turns the hand along.
const FOREARM: f32 = 2.4;
/// For each palm length a hand moves, the tracker may misjudge how far it's turned by this much more, in degrees.
const ABOUT: f32 = 4.0;
/// Tilted by more than this lately, in degrees, and by more than this share of how far it turned, the hand is tilting, not turning.
const TILTED: (f32, f32) = (4.0, 0.8);
/// What the arm may have done is settled after this long, in seconds.
const ARM_OVER: f32 = 0.25;
/// Trembling to start with, in degrees, before this hand has been seen for a while.
const TREMBLE: f32 = 1.0;
/// Surely turning from this far off on, and entirely sure so much further, for each degree it trembles.
const SURE: (f32, f32) = (1.8, 3.0);
/// How quickly the angle is followed: held still, turning, in changes a second; and surely turning, as a share at every frame.
const STEADY: f32 = 1.3;
const FOLLOW: f32 = 2.5;
const QUICK: f32 = 0.8;
/// At rest again: changing no more than this, and no further off, for each degree it trembles.
const REST: (f32, f32) = (1.0, 0.7);
/// Held still, the angle may wander this far, for each degree it trembles, before the cursor moves. Turning on makes up for
/// this much of it for each degree.
const ROOM: f32 = 1.3;
const REGAIN: f32 = 0.3;
/// And this much further while a finger comes over to click or the pinch opens, in degrees.
const BUSY: f32 = 25.0;
/// Out of sight this long, or turning faster than this, in seconds and degrees a second, the hand carries on from where it is.
const LOST: f32 = 0.12;
const TOP_SPEED: f32 = 600.0;
/// After a click the hand looks steady again within this, in seconds.
const STEADY_WITHIN: f64 = 0.5;

/// How far you can comfortably turn your hand while pinching, towards your body and away from it, in degrees.
/// The two together say how far the cursor goes for each degree.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TurnFit { pub inward: f32, pub outward: f32 }
impl Default for TurnFit { fn default() -> Self { TurnFit { inward: 32.0, outward: 32.0 } } }
impl TurnFit {
    /// What counts as a full turn, whichever way: there and back has to end where it began.
    pub fn full(self) -> f32 { (self.inward + self.outward) / 2.0 }
}

type V3 = [f32; 3];
/// The points that are fitted, around their middle, in hand sizes. `None` for a hand without depth, as in old recordings.
fn shape(h: &Hand, size: f32) -> Option<[V3; 8]> {
    if h.depth.iter().all(|z| *z == 0.0) { return None }
    let p = FITTED.map(|i| [h.pts[i].0 / size, h.pts[i].1 / size, h.depth[i] / size]);
    let mid: V3 = std::array::from_fn(|k| p.iter().map(|q| q[k]).sum::<f32>() / 8.0);
    Some(p.map(|q| std::array::from_fn(|k| q[k] - mid[k])))
}

/// The hand as it was, and how it has to be turned to look like it does now.
struct Turned { shape: [V3; 8], size: f32, /** Upright, forwards and in the picture, in radians; and how much larger. */ by: [f32; 4] }
impl Turned {
    fn new(h: &Hand) -> Option<Turned> { Some(Turned { shape: shape(h, h.scale)?, size: h.scale, by: [0.0, 0.0, 0.0, 1.0] }) }
    /// What's left between the turned hand and the one seen, and a slight pull towards not turning.
    fn off(&self, by: &[f32; 4], seen: &[V3; 8]) -> [f32; 28] {
        let ((sy, cy), (sp, cp), (sr, cr)) = (by[0].sin_cos(), by[1].sin_cos(), by[2].sin_cos());
        let mut out = [0.0; 28];
        for (i, (p, q)) in self.shape.iter().zip(seen).enumerate() {
            let (x, z) = (p[0] * cy + p[2] * sy, p[2] * cy - p[0] * sy);
            let (y, z) = (p[1] * cp - z * sp, p[1] * sp + z * cp);
            let (x, y) = (x * cr - y * sr, x * sr + y * cr);
            out[3 * i] = by[3] * x - q[0];
            out[3 * i + 1] = by[3] * y - q[1];
            out[3 * i + 2] = DEPTH * (by[3] * z - q[2]);
        }
        for k in 0..3 { out[24 + k] = 0.02 * by[k] }
        out[27] = 0.05 * (by[3] - 1.0);
        out
    }
    /// How far it has turned around the upright pole since the start, in degrees: right is positive, as you see yourself.
    /// Least squares, a few steps on from where it was a moment ago.
    fn turned(&mut self, h: &Hand) -> Option<f32> {
        let seen = shape(h, self.size)?;
        for _ in 0..3 {
            let now = self.off(&self.by, &seen);
            let slopes: [[f32; 28]; 4] = std::array::from_fn(|k| {
                let mut by = self.by;
                by[k] += 1e-2;
                let next = self.off(&by, &seen);
                std::array::from_fn(|i| (next[i] - now[i]) / 1e-2)
            });
            let dot = |a: &[f32; 28], b: &[f32; 28]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
            let m: [[f32; 5]; 4] = std::array::from_fn(|r| std::array::from_fn(|c| if c == 4 { -dot(&slopes[r], &now) } else { dot(&slopes[r], &slopes[c]) + if r == c { 1e-6 } else { 0.0 } }));
            for (b, step) in self.by.iter_mut().zip(solve(m)) { *b += step.clamp(-0.4, 0.4) }
        }
        if self.by.iter().any(|b| !b.is_finite()) { self.by = [0.0, 0.0, 0.0, 1.0]; return None }
        Some(-self.by[0].to_degrees())
    }
}
/// Four equations, the right-hand side last. They're symmetric with a positive diagonal, so no rows need swapping.
fn solve(mut m: [[f32; 5]; 4]) -> [f32; 4] {
    for c in 0..4 {
        for r in 0..4 {
            if r == c { continue }
            let f = m[r][c] / m[c][c];
            for k in c..5 { m[r][k] -= f * m[c][k] }
        }
    }
    std::array::from_fn(|r| m[r][4] / m[r][r])
}

/// A hand off to the side is seen from its other side, as if it had turned.
fn seen_from(h: &Hand) -> f32 { ((h.center().0 - h.aspect / 2.0) / LENS).atan().to_degrees() }
fn little(h: &Hand) -> f32 {
    let (up, across) = ((h.pts[9].0 - h.pts[0].0, h.pts[9].1 - h.pts[0].1), (h.pts[17].0 - h.pts[5].0, h.pts[17].1 - h.pts[5].1));
    if across.0 * -up.1 + across.1 * up.0 < 0.0 { -1.0 } else { 1.0 }
}

/// How far the hand turns along, in degrees, when the arm swings it this far sideways from the elbow, in palm lengths.
fn swing(x: f32) -> f32 { (x / FOREARM).atan().to_degrees() }
/// How much of the arm's sideways movement comes from swinging at the elbow, 0 to 1. That is a habit, so it's learned
/// while you point: each time the hand comes to rest somewhere else, from how much it turned on the way.
#[derive(Clone, Debug, Default)]
pub struct Arm { seen: VecDeque<f32> }
/// Swings smaller than this, in degrees, are too small to learn from.
const SWUNG: f32 = 7.0;
impl Arm {
    fn learn(&mut self, turned: f32, swing: f32) {
        if swing.abs() < SWUNG { return }
        self.seen.push_back((turned / swing).clamp(-0.5, 1.5));
        if self.seen.len() > 15 { self.seen.pop_front(); }
    }
    /// The least and the most it's likely to be. Until it's known, only that it's somewhere in between.
    fn share(&self) -> (f32, f32) {
        if self.seen.len() < 3 { return (0.0, 1.0) }
        let mut v: Vec<f32> = self.seen.iter().copied().collect();
        v.sort_by(f32::total_cmp);
        let (middle, n) = (v[v.len() / 2], v.len() as f32);
        // How far the middle half is spread, and more room while little has been seen.
        let room = 0.75 * (v[v.len() * 3 / 4] - v[v.len() / 4]) + 0.5 / n;
        ((middle - room).clamp(0.0, 1.0), (middle + room).clamp(0.0, 1.0))
    }
}

/// A hand holding the cursor, and how far it has turned since the pinch began.
pub struct Swivel {
    hand: Turned,
    /// Every point at the start, in hand sizes.
    tips: [V3; 21],
    /// From where the camera sees the hand, in degrees off the middle, at the start.
    seen_from: f32,
    t: f64,
    /// Starting again, at the latest by then, and the frames seen since.
    waits: Option<f64>, seen: u32,
    /// The last angles as measured, how much they tremble, the steadied angle, and whether it's turning, in degrees.
    few: [f32; 5], tremble: f32, angle: f32, turning: bool,
    /// Where the wrist is, steadied the same way, in palm lengths.
    wrist: Point,
    /// How far it leans over and nods, too, in degrees.
    tilt: [f32; 2],
    /// The angle and both of those over the last moments.
    lately: VecDeque<[f32; 3]>,
    /// How far the angle may wander without moving the cursor, and how far that just went, in degrees.
    room: f32, went: f32,
    /// For how many frames it has been at rest, and the angle and place it last came to rest at.
    rested: u32, rest: Option<(f32, f32)>,
    /// How much of the angle hasn't moved the cursor, and how much of it the arm may have done.
    kept: f32, arm: (f32, f32),
}
impl Swivel {
    pub fn new(h: &Hand, now: f64) -> Option<Swivel> {
        Some(Swivel { hand: Turned::new(h)?, tips: std::array::from_fn(|i| [h.pts[i].0 / h.scale, h.pts[i].1 / h.scale, h.depth[i] / h.scale]), seen_from: seen_from(h), t: now, waits: Some(now), seen: 0, few: [0.0; 5], tremble: TREMBLE, angle: 0.0, turning: false, room: 0.0, wrist: (h.pts[0].0 / h.scale, h.pts[0].1 / h.scale), tilt: [0.0; 2], lately: VecDeque::new(), went: 0.0, rested: 0, rest: None, kept: 0.0, arm: (0.0, 0.0) })
    }
    /// As measured, in degrees since the start.
    pub fn turned(&mut self, h: &Hand) -> Option<f32> { Some(self.hand.turned(h)? - (seen_from(h) - self.seen_from)) }
    /// Carry on from here, without moving the cursor for what happened since. `over` means a finger has been over to click:
    /// that made the hand look turned, so first it has to look steady again.
    pub fn restart(&mut self, over: bool, now: f64) {
        self.waits = Some(now + if over { STEADY_WITHIN } else { 0.0 });
        self.seen = 0;
    }
    /// Seen long enough, and steady, to go on from. Until then nothing moves.
    fn ready(&mut self, h: &Hand, a: f32, now: f64) -> bool {
        self.few.rotate_left(1);
        self.few[4] = a;
        self.seen += 1;
        let Some(until) = self.waits else { return true };
        let v = &self.few[1..];
        let apart = v.iter().fold(f32::MIN, |m, x| m.max(*x)) - v.iter().fold(f32::MAX, |m, x| m.min(*x));
        if self.seen < 4 || now < until && apart > 3.5 * self.tremble { return false }
        let a = v.iter().sum::<f32>() / 4.0;
        (self.few, self.angle, self.kept, self.arm, self.wrist) = ([a; 5], a, a, (a, a), (h.pts[0].0 / self.hand.size, h.pts[0].1 / self.hand.size));
        self.lately.clear();
        self.tilt = [self.hand.by[2].to_degrees(), self.hand.by[1].to_degrees()];
        (self.waits, self.turning, self.room, self.rested, self.rest) = (None, false, 0.0, 0, None);
        false
    }
    /// How far it turned since the moment before, in degrees, right positive. Exactly 0 while the hand is held still.
    /// `busy` is how far a finger has come over to click, or the pinch has opened, 0 to 1: that makes the hand look turned, too.
    pub fn next(&mut self, h: &Hand, busy: f32, arm: &mut Arm, now: f64) -> f32 {
        let dt = (now - self.t) as f32;
        if dt <= 0.0 { return 0.0 }
        let Some(a) = self.turned(h) else { return 0.0 };
        self.t = now;
        let last = self.few[4];
        // Out of sight for a moment, or somewhere no hand gets that fast: the tracker lost its place.
        if self.waits.is_none() && (dt > LOST || (a - last).abs() > TOP_SPEED * dt + 6.0 * self.tremble) { self.restart(false, now) }
        if !self.ready(h, a, now) { return 0.0 }
        // The middle of a turn is about halfway between the frames before and after it. What's off is trembling.
        let off = (a - 2.0 * last + self.few[2]).abs() / 2.0;
        self.tremble += 0.04 * (off.min(2.0) - self.tremble);
        // Steady while it only trembles, quick once it's surely turning, until it has come to rest again.
        let (middle, ago) = ((self.few[2] + self.few[3] + self.few[4]) / 3.0, (self.few[0] + self.few[1]) / 2.0);
        let off = (middle - self.angle).abs() / self.tremble;
        let sure = ((off - SURE.0) / SURE.1).clamp(0.0, 1.0);
        if sure > 0.0 { self.turning = true } else if (middle - ago).abs() < REST.0 * self.tremble && off < REST.1 { self.turning = false }
        let before = self.angle;
        let slow = 1.0 - (-dt * std::f32::consts::TAU * if self.turning { FOLLOW } else { STEADY }).exp();
        let k = slow + (QUICK - slow) * sure;
        self.angle += k * (middle + sure * (a - middle) - self.angle);
        let (x, y) = (h.pts[0].0 / self.hand.size, h.pts[0].1 / self.hand.size);
        let from = self.wrist;
        self.wrist = (from.0 + k * (x - from.0), from.1 + k * (y - from.1));
        let (dx, far) = (self.wrist.0 - from.0, (self.wrist.0 - from.0).hypot(self.wrist.1 - from.1));
        // An arm swinging from the elbow turns the hand along, and is moving the cursor already. Seen from elsewhere, a hand looks a little turned, too.
        let ((least, most), by, about) = (arm.share(), swing(dx), ABOUT * far);
        let (a0, a1) = (least * by, most * by);
        // Leaning over like a dial, or nodding, looks a little like a turn as well.
        let was = self.tilt;
        for (t, to) in self.tilt.iter_mut().zip([self.hand.by[2], self.hand.by[1]]) { *t += k * (to.to_degrees() - *t) }
        let tilted = (self.tilt[0] - was[0]).hypot(self.tilt[1] - was[1]);
        self.lately.push_back([self.angle, self.tilt[0], self.tilt[1]]);
        if self.lately.len() > 6 { self.lately.pop_front(); }
        let went: [f32; 3] = std::array::from_fn(|i| self.lately[self.lately.len() - 1][i] - self.lately[0][i]);
        let tilt = went[1].hypot(went[2]);
        let sure = ((tilt - TILTED.0) / TILTED.0).clamp(0.0, 1.0) * ((tilt / went[0].abs().max(0.1) - TILTED.1) / 0.5).clamp(0.0, 1.0);
        let about = about + sure * tilted;
        self.arm = (self.arm.0 + a0.min(a1) - about, self.arm.1 + a0.max(a1) + about);
        if self.turning { self.rested = 0 } else { self.rested += 1 }
        if far > 0.02 { self.rested = 0 }
        if self.rested == 4 {
            if let Some((angle, x)) = self.rest { arm.learn(self.angle - angle, swing(self.wrist.0 - x)) }
            self.rest = Some((self.angle, self.wrist.0));
        }
        // Held still, it may wander this far. Once it moves on, that is made up for bit by bit.
        let full = ROOM * self.tremble;
        self.room = if self.turning { (self.room - REGAIN * self.went).max(0.0) } else { (self.room + full * dt / 0.15).min(full) };
        let room = self.room + BUSY * busy;
        let was = before - self.kept;
        self.kept = (self.angle - was).clamp(self.arm.0 - room, self.arm.1 + room);
        let (to, ease) = (self.kept.clamp(self.arm.0, self.arm.1), 1.0 - (-dt / ARM_OVER).exp());
        self.arm = (self.arm.0 + ease * (to - self.arm.0), self.arm.1 + ease * (to - self.arm.1));
        let by = self.angle - self.kept - was;
        self.went = by.abs();
        by
    }
    /// How much nearer to the pinch a fingertip looks only because the hand has turned: 1 for as near as at the start, less for nearer.
    pub fn nearer(&self, tip: usize) -> f32 {
        let q: V3 = std::array::from_fn(|k| self.tips[tip][k] - (self.tips[4][k] + self.tips[8][k]) / 2.0);
        let (sin, cos) = self.hand.by[0].sin_cos();
        ((q[0] * cos + q[2] * sin).hypot(q[1]) / q[0].hypot(q[1]).max(1e-3)).clamp(0.6, 1.0)
    }
}

/// How far the hand turns to each side over a recording of pinching, from how it was held at first. `None` if there's
/// too little pinching to tell.
pub fn farthest<'a>(hands: impl Iterator<Item = &'a Hand>) -> Option<TurnFit> {
    let held: Vec<&Hand> = hands.filter(|h| h.pinch_gap() < 0.45).collect(); // loosely, as yours may be a loose pinch
    if held.len() < 25 { return None }
    let (mut s, little) = (Swivel::new(held[0], 0.0)?, little(held[0]));
    let v: Vec<f32> = held.iter().filter_map(|h| Some(little * s.turned(h)?)).collect();
    let sorted = |v: &[f32]| { let mut v = v.to_vec(); v.sort_by(f32::total_cmp); v };
    if v.len() < 25 { return None }
    let rest = sorted(&v[..8])[4];
    // The farthest that lasted a moment, not a single frame's.
    let v = sorted(&v);
    let few = v.len() / 20;
    Some(TurnFit { inward: rest - v[few], outward: v[v.len() - 1 - few] - rest })
}
