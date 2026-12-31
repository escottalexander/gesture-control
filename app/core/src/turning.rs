//! Turning a pinching hand around an upright pole through it, like a key in a lock overhead or a swivel chair:
//! to the right the cursor keeps going right, to the left it goes left, faster the further.
//!
//! A camera sees that turn far less directly than a tilt: the palm gets a little narrower, the pinch in front of it
//! goes across it, and one side of the hand gets further away. So the hand as it was when the pinch began, in three
//! dimensions, is turned until it fits what's seen now. On hands filmed from several sides at once that came out
//! about 3 to 4 degrees off, now and then 15, so the dead zone is wider than a more visible movement would need.
use crate::poses::Hand;
use std::collections::VecDeque;

/// The palm, and the tips of thumb and index finger, which stand out in front of it.
const FITTED: [usize; 8] = [0, 1, 5, 9, 13, 17, 4, 8];
/// Depth counts for this much of what width and height do. The tracker guesses it.
const DEPTH: f32 = 0.4;
/// How far the picture is from the lens, in picture heights: what a webcam about 70 degrees wide has.
const LENS: f32 = 1.27;
/// From the elbow to the wrist, in palm lengths, on the short side. An arm swinging sideways from the elbow turns the hand along.
const FOREARM: f32 = 2.4;
/// It takes this long to see how the hand rests.
const SETTLE: f64 = 0.25;
/// Straight follows a hand that gets comfortable slowly, in seconds.
const EASE: f32 = 1.5;
/// Settled: turning no more than this, in degrees, and the wrist going no further than this, in palm lengths, over `TURNED_WITHIN`.
const SETTLED: (f32, f32) = (3.0, 0.08);
/// Settled away from straight by more than this, in degrees, the new angle is straight. The old one still is for a while,
/// in seconds: if that was half a turn, going back from it isn't one the other way.
const RESETTLED: f32 = 4.0;
const WAS_STRAIGHT: f64 = 3.0;
/// Turned back this far this quickly, the cursor stops, in degrees and seconds.
const TURNED_BACK: f32 = 6.0;
const TURNED_WITHIN: f64 = 0.2;
/// Turning this far within that time, in degrees, is on the way to a turn rather than a hand rocking with a click.
const UNDER_WAY: f32 = 10.0;
/// Leaning over sideways, like turning a dial, looks a little like a turn. It has to be this much larger, as a share of the lean.
const LEANING: f32 = 0.35;

/// How far you can comfortably turn your hand while pinching, towards your body and away from it, in degrees.
/// That far, the cursor goes at full speed.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TurnFit { pub inward: f32, pub outward: f32 }
impl Default for TurnFit { fn default() -> Self { TurnFit { inward: 32.0, outward: 32.0 } } }
impl TurnFit {
    /// Up to here nothing happens.
    fn dead(full: f32) -> f32 { (0.45 * full).clamp(12.0, 15.0) }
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

/// How much of the arm's sideways movement comes from swinging at the elbow, 0 to 1. That is a habit, so it's learned
/// while you point: each time the hand settles somewhere else, from how much it turned on the way.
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

/// A hand holding the cursor, and how it has turned since the pinch began.
pub struct Swivel { hand: Turned, /** Which way the little finger is: 1 right, -1 left. */ little: f32, since: f64, pub t: f64, angle: f32, /** How far the hand leans over since the start, and does when straight, in degrees. */ lean: f32, upright: f32,
                    /** From where the camera sees the hand, in degrees off the middle, at the start. */ seen_from: f32,
                    /** Straight: the angle the hand last settled at, and where the wrist was then, across. */ rest: f32, wrist: f32,
                    /** Angles that were straight not long ago, where the wrist was, and until when they still count. */ were: Vec<(f32, f32, f64)>,
                    /** Lately: when, the angle, and the wrist. */ recent: VecDeque<(f64, f32, f32)>,
                    /** Turned back: where, until it's straight again or turns out further. */ back: Option<f32>, /** Past the dead zone, and not back in it yet. */ pub out: bool, /** Halfway there. */ halfway: bool }
/// A hand off to the side is seen from its other side, as if it had turned.
fn seen_from(h: &Hand) -> f32 { ((h.center().0 - h.aspect / 2.0) / LENS).atan().to_degrees() }
fn little(h: &Hand) -> f32 {
    let (up, across) = ((h.pts[9].0 - h.pts[0].0, h.pts[9].1 - h.pts[0].1), (h.pts[17].0 - h.pts[5].0, h.pts[17].1 - h.pts[5].1));
    if across.0 * -up.1 + across.1 * up.0 < 0.0 { -1.0 } else { 1.0 }
}
impl Swivel {
    pub fn new(h: &Hand, now: f64) -> Option<Swivel> {
        Some(Swivel { hand: Turned::new(h)?, seen_from: seen_from(h), little: little(h), wrist: h.pts[0].0, since: now, t: now, angle: 0.0, lean: 0.0, upright: 0.0, rest: 0.0, were: vec![], recent: VecDeque::new(), back: None, out: false, halfway: false })
    }
    fn turned(&mut self, h: &Hand) -> Option<f32> { Some(self.hand.turned(h)? - (seen_from(h) - self.seen_from)) }
    /// The angle as it's used, steadied.
    pub fn angle(&self) -> f32 { self.angle }
    /// Turning quickly, whether or not it's past the dead zone yet.
    pub fn under_way(&self) -> bool {
        let v = self.recent.iter().map(|r| r.1);
        self.halfway && v.clone().fold(f32::MIN, f32::max) - v.fold(f32::MAX, f32::min) > UNDER_WAY
    }
    /// How hard it's turned now, from -1 (left) to 1. 0 for as long as it's held about straight.
    pub fn next(&mut self, h: &Hand, full: TurnFit, arm: &mut Arm, now: f64) -> f32 {
        let dt = ((now - self.t) as f32).clamp(1e-3, 0.2);
        self.t = now;
        let Some(turned) = self.turned(h) else { return 0.0 };
        let keep = 1.0 - (-dt / 0.045).exp();
        self.angle += keep * (turned - self.angle);
        self.lean += keep * (self.hand.by[2].to_degrees() - self.lean);
        if now - self.since < SETTLE {
            self.rest += (1.0 - (-dt / 0.08).exp()) * (self.angle - self.rest);
            (self.wrist, self.upright) = (h.pts[0].0, self.lean);
            return 0.0;
        }
        let (wrist, size) = (h.pts[0].0, self.hand.size);
        self.recent.push_back((now, self.angle, wrist));
        while self.recent.front().is_some_and(|r| now - r.0 > TURNED_WITHIN) { self.recent.pop_front(); }
        let range = |of: fn(&(f64, f32, f32)) -> f32| self.recent.iter().map(of).fold(f32::MIN, f32::max) - self.recent.iter().map(of).fold(f32::MAX, f32::min);
        let settled = self.recent.len() > 3 && range(|r| r.1) < SETTLED.0 && range(|r| r.2) < SETTLED.1 * size;
        // An arm swinging from the elbow turns the hand along; one moving from the shoulder doesn't. Anywhere between is straight.
        let from = |w: f32| ((wrist - w) / size / FOREARM).atan().to_degrees();
        let (swing, (least, most, likely)) = (from(self.wrist), arm.share());
        self.were.retain(|w| now < w.2);
        let (low, high) = self.were.iter().map(|w| w.0 + likely * from(w.1)).chain([self.rest + least * swing, self.rest + most * swing]).fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        let side = if self.angle > (low + high) / 2.0 { self.little } else { -self.little };
        let full = if side > 0.0 { full.outward } else { full.inward };
        let dead = TurnFit::dead(full) + LEANING * (self.lean - self.upright).abs();
        let past = self.angle - self.angle.clamp(low - dead, high + dead);
        self.halfway = self.angle != self.angle.clamp(low - 0.5 * dead, high + 0.5 * dead);
        if past == 0.0 || settled && self.back.is_some() {
            let was_out = std::mem::take(&mut self.out);
            self.back = None;
            if settled {
                if !was_out { arm.learn(self.angle - self.rest, swing) }
                if (self.angle - self.rest).abs() > RESETTLED { self.were.push((self.rest, self.wrist, now + WAS_STRAIGHT)); self.rest = self.angle }
                self.rest += (self.angle - self.rest) * (1.0 - (-dt / EASE).exp());
                (self.wrist, self.upright) = (wrist, self.lean);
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
        way * (past.abs() / (full - dead).max(8.0)).min(1.0).powf(1.3)
    }
}

/// How far the hand turns to each side over a recording of pinching, from how it was held at first. `None` if there's
/// too little pinching to tell.
pub fn farthest<'a>(hands: impl Iterator<Item = &'a Hand>) -> Option<TurnFit> {
    let held: Vec<&Hand> = hands.filter(|h| h.pinch_gap() < 0.45).collect(); // loosely, as yours may be a loose pinch
    if held.len() < 25 { return None }
    let mut s = Swivel::new(held[0], 0.0)?;
    let v: Vec<f32> = held.iter().filter_map(|h| Some(s.little * s.turned(h)?)).collect();
    let sorted = |v: &[f32]| { let mut v = v.to_vec(); v.sort_by(f32::total_cmp); v };
    if v.len() < 25 { return None }
    let rest = sorted(&v[..8])[4];
    // The farthest that lasted a moment, not a single frame's.
    let v = sorted(&v);
    let few = v.len() / 20;
    Some(TurnFit { inward: rest - v[few], outward: v[v.len() - 1 - few] - rest })
}
