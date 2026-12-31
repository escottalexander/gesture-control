//! Made-up people doing real swipes and everyday movements, as MediaPipe would report them: a jointed
//! 3D hand turned and moved in front of a face, seen at 30 frames a second with jitter, blur and lost
//! frames. Nobody's recording is in here. Sizes and speeds follow a recorded swipe session: a palm is
//! about 0.7 of a face height in front of you, and a sweep covers two palm lengths in about 0.3 s.
#![allow(dead_code)]
use gesture_core::capture::Frame;
use gesture_core::config::Gesture;
use gesture_core::hand3d::{self as h3, STRAIGHT, CURLED, Spec};

/// The same numbers on every computer.
pub struct Dice(u64);
impl Dice {
    pub fn new(seed: u64) -> Dice { let mut d = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03); for _ in 0..4 { d.next(); } d }
    fn next(&mut self) -> f32 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0 >> 40) as f32 / (1u64 << 24) as f32 }
    pub fn between(&mut self, a: f32, b: f32) -> f32 { a + (b - a) * self.next() }
    pub fn chance(&mut self, p: f32) -> bool { self.next() < p }
    fn bell(&mut self) -> f32 { (0..6).map(|_| self.next()).sum::<f32>() * 2.0_f32.sqrt() - 3.0 * 2.0_f32.sqrt() }
}

pub const ASPECT: f32 = 16.0 / 9.0;
type P = (f32, f32);

/// Whose hand it is, how near the camera, and their style.
#[derive(Clone, Copy, Debug)]
pub struct Person {
    /// Face height, in picture heights, and where its middle is.
    pub face: f32, pub head: P,
    /// Palm length as a share of the face, when the hand is at the face; and how much nearer the camera
    /// (so larger) it is when gesturing.
    pub palm: f32, pub nearer: f32,
    pub right_handed: bool,
    /// How far and how long a swipe is: palm lengths and seconds.
    pub sweep: f32, pub seconds: f32,
    /// How much the hand turns and arcs during a swipe, 0 to 1.
    pub curve: f32,
    /// How high they swipe: 0 at the face, 1 a face height below it.
    pub low: f32,
}
impl Person {
    pub fn any(d: &mut Dice) -> Person {
        Person { face: d.between(0.2, 0.36), head: (d.between(0.75, 1.03), d.between(0.36, 0.46)), palm: d.between(0.48, 0.58), nearer: d.between(1.12, 1.45),
                 right_handed: d.chance(0.8), sweep: d.between(1.5, 2.8), seconds: d.between(0.24, 0.42), curve: d.between(0.0, 1.0), low: d.between(0.3, 1.4) }
    }
    fn side(&self) -> f32 { if self.right_handed { 1.0 } else { -1.0 } }
    fn near_size(&self) -> f32 { self.face * self.palm * self.nearer }
    fn face_size(&self) -> f32 { self.face * self.palm * 1.06 }
    /// A place on the face or around it, in face heights from its middle; positive x is the side of the hand they use.
    fn on_face(&self, x: f32, y: f32) -> P { (self.head.0 + self.side() * x * self.face, self.head.1 + y * self.face) }
}

/// Where the hand is at a moment, on its way from the key before.
#[derive(Clone, Copy)]
struct Key { t: f32, at: P, size: f32, bend: [[f32; 3]; 4], thumb: h3::Thumb, /** roll, pitch, yaw */ turn: [f32; 3], seen: bool, /** 1 when it rests on the head and goes where that goes. */ on: f32 }

pub struct Trial { pub kind: &'static str, pub want: Vec<Gesture>, /** When the first wanted sweep began. */ pub onset: f32, pub frames: Vec<Frame>, pub person: Person }

/// A movement being put together.
struct Script { p: Person, keys: Vec<Key>, t: f32, /** A shape held as it is, turns and all. */ still: Option<Spec>, /** Where the thumb goes, for the keys that follow. */ thumb: h3::Thumb, /** The head moves about, and a hand resting on it goes along. */ head: Option<Head>, /** The hand rests on the head, from the next key on. */ resting: bool, /** Depth is seen too, this well. */ eye: Option<Eye> }

/// The tracker's state from one frame to the next.
struct Seeing { before: Option<P>, sway: P, lost: i32, drift: P, hidden: i32 }
impl Seeing { fn new(d: &mut Dice) -> Seeing { Seeing { before: None, sway: (d.between(0.0, 6.0), d.between(0.0, 6.0)), lost: 0, drift: (0.0, 0.0), hidden: 0 } } }

/// How well the camera sees a hand turn around an upright pole, as measured on filmed hands and drawn ones.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    /// How much of a turn it sees, and how much a sideways lean looks like one.
    gain: f32, lean: f32,
    /// How far off it is, in degrees, differently in every place. Not when the hand stays put.
    off: f32, places: [f32; 4],
    /// The hand's turn and lean it's right about.
    yaw: f32, roll: f32,
}
impl Eye {
    fn any(yaw: f32, roll: f32, d: &mut Dice) -> Eye { Eye { gain: d.between(0.75, 1.2), lean: d.between(-0.4, 0.4), off: d.between(1.5, 5.0), places: [d.between(0.0, 6.28), d.between(0.0, 6.28), d.between(0.8, 2.0), d.between(0.8, 2.0)], yaw, roll } }
    /// How much further it seems to be turned than it is, in degrees. `at` is in hand sizes.
    fn error(&self, yaw: f32, roll: f32, at: P) -> f32 {
        let [a, b, m, n] = self.places;
        (self.gain - 1.0) * (yaw - self.yaw) + self.lean * (roll - self.roll) + self.off * ((m * at.0 + a).sin() + (n * at.1 + b).sin()) / 1.4
    }
}

/// Someone sitting there for a while: the head sways and shifts, and a hand on it hides the face now and then.
#[derive(Clone, Copy)]
struct Head { sway: [f32; 6], /** Share of a face height. */ far: f32, tilt: f32, hides: f32 }
impl Head {
    fn any(d: &mut Dice) -> Head { Head { sway: std::array::from_fn(|_| d.between(0.0, 6.28)), far: d.between(0.04, 0.16), tilt: d.between(2.0, 11.0), hides: if d.chance(0.5) { 0.0 } else { d.between(0.001, 0.006) } } }
    /// How far it has moved, in face heights, and its lean in degrees.
    fn at(&self, t: f32) -> (P, f32) {
        let s = |hz: f32, k: usize| (6.283 * hz * t + self.sway[k]).sin();
        let nod = s(0.9, 4) * s(0.06, 5).max(0.0).powi(3); // nodding along, now and then
        ((self.far * (0.6 * s(0.043, 0) + 0.4 * s(0.21, 1)), self.far * (0.6 * s(0.037, 2) + 0.25 * s(0.27, 3) + 0.35 * nod)), self.tilt * (0.7 * s(0.031, 1) + 0.3 * s(0.17, 0)))
    }
}

const FLAT: [[f32; 3]; 4] = [STRAIGHT; 4];
const LOOSE: [[f32; 3]; 4] = [[12.0, 16.0, 8.0], [14.0, 18.0, 10.0], [16.0, 20.0, 10.0], [16.0, 20.0, 12.0]];
const HOOKED: [[f32; 3]; 4] = [[25.0, 45.0, 25.0], [28.0, 50.0, 30.0], [30.0, 55.0, 30.0], [34.0, 55.0, 30.0]];
const POINTING: [[f32; 3]; 4] = [[8.0, 12.0, 6.0], CURLED, CURLED, CURLED];
const HALF: [[f32; 3]; 4] = [[10.0, 20.0, 10.0], [30.0, 50.0, 30.0], [55.0, 75.0, 45.0], [65.0, 80.0, 45.0]];

impl Script {
    fn new(p: Person) -> Script { Script { p, keys: vec![], t: 0.0, still: None, thumb: h3::THUMB_OUT, head: None, resting: false, eye: None } }
    fn spec(bend: [[f32; 3]; 4], thumb: h3::Thumb, turn: [f32; 3]) -> Spec { Spec::new(bend, 0.7, thumb).turned([(0, turn[1]), (1, turn[2]), (2, turn[0])]) }
    fn key(&mut self, after: f32, at: P, size: f32, bend: [[f32; 3]; 4], turn: [f32; 3]) -> &mut Self {
        self.t += after;
        self.keys.push(Key { t: self.t, at, size, bend, thumb: self.thumb, turn, seen: true, on: if self.resting { 1.0 } else { 0.0 } });
        self
    }
    /// The hand placed so that a fingertip (or other point) touches a place.
    fn touch(&mut self, after: f32, point: usize, place: P, size: f32, bend: [[f32; 3]; 4], turn: [f32; 3]) -> &mut Self {
        let (pts, _) = h3::project(&h3::pose(&Script::spec(bend, self.thumb, turn)));
        let side = self.p.side();
        self.key(after, (place.0 - side * pts[point].0 * size, place.1 - pts[point].1 * size), size, bend, turn)
    }
    fn hold(&mut self, seconds: f32) -> &mut Self { let mut k = *self.keys.last().unwrap(); self.t += seconds; k.t = self.t; self.keys.push(k); self }
    /// Out of view, below the picture.
    fn start_below(&mut self, x: f32, bend: [[f32; 3]; 4], turn: [f32; 3]) -> &mut Self { let s = self.p.face_size() * 1.1; self.key(0.4, (x, 1.25), s, bend, turn) }
    fn leave_below(&mut self, after: f32, x: f32) -> &mut Self { let k = *self.keys.last().unwrap(); self.key(after, (x, 1.3), k.size, LOOSE, [k.turn[0], k.turn[1] - 25.0, k.turn[2]]).hold(0.7) }

    fn frames(&self, d: &mut Dice) -> Vec<Frame> {
        let ease = |f: f32| f * f * f * (10.0 - 15.0 * f + 6.0 * f * f); // how arms move: slow, fast, slow
        let (mut out, mut t) = (vec![], 0.0f32);
        let mut seeing = Seeing::new(d);
        let sway = seeing.sway;
        while t < self.t {
            let i = self.keys.iter().position(|k| k.t > t).unwrap_or(self.keys.len() - 1).max(1);
            let (a, b) = (&self.keys[i - 1], &self.keys[i]);
            let f = ease(((t - a.t) / (b.t - a.t).max(1e-3)).clamp(0.0, 1.0));
            let mix = |x: f32, y: f32| x + (y - x) * f;
            let spec = Script::spec(std::array::from_fn(|n| std::array::from_fn(|j| mix(a.bend[n][j], b.bend[n][j]))), if f < 0.5 { a.thumb } else { b.thumb }, std::array::from_fn(|n| mix(a.turn[n], b.turn[n])));
            let spec = self.still.unwrap_or(spec);
            let size = mix(a.size, b.size);
            // Nobody holds perfectly still.
            let at = (mix(a.at.0, b.at.0) + 0.004 * (1.7 * t + sway.0).sin(), mix(a.at.1, b.at.1) + 0.004 * (2.3 * t + sway.1).sin());
            let at = match self.head { Some(h) => { let (off, lean) = h.at(t); self.along(at, off, lean, mix(a.on, b.on)) } None => at };
            out.push(self.see(&mut seeing, t, at, &spec, size, a.on > 0.5, a.seen, d));
            t += 1.0 / 30.0 * d.between(0.92, 1.08);
        }
        out
    }
    /// What the camera makes of the hand at a moment.
    fn see(&self, seeing: &mut Seeing, t: f32, at: P, spec: &Spec, size: f32, on: bool, shown: bool, d: &mut Dice) -> Frame {
        let speed = seeing.before.map_or(0.0, |q: P| (at.0 - q.0).hypot(at.1 - q.1) * 30.0 / size);
        seeing.before = Some(at);
        let side = self.p.side();
        let mut pose = h3::pose(spec);
        if let Some(eye) = self.eye {
            // A hand off to one side is seen from its other side, as if it were turned.
            let view = side * ((at.0 - ASPECT / 2.0) / 1.27).atan().to_degrees();
            let (sin, cos) = (view + eye.error(spec.turn[1].1, spec.turn[2].1, (at.0 / size, at.1 / size))).to_radians().sin_cos();
            for q in &mut pose { *q = [q[0] * cos + q[2] * sin, q[1], q[2] * cos - q[0] * sin] }
        }
        let (pts, depth) = h3::project(&pose);
        if let Some(h) = self.head { if seeing.hidden > 0 { seeing.hidden -= 1 } else if on && d.chance(h.hides) { seeing.hidden = d.between(5.0, 120.0) as i32 } }
        // The tracker's own wander, which lasts a few frames, and each point's jitter, worse when blurred.
        seeing.drift = (0.8 * seeing.drift.0 + 0.006 * d.bell(), 0.8 * seeing.drift.1 + 0.006 * d.bell());
        let rough = 0.008 + 0.0028 * speed.min(12.0);
        let centre = (self.p.head.0, self.p.head.1);
        let over_face = (at.0 - centre.0).abs() < 0.45 * self.p.face && (at.1 - centre.1).abs() < 0.65 * self.p.face;
        // Skin over skin, and blur, lose the hand for a few frames.
        if seeing.lost > 0 { seeing.lost -= 1 } else if d.chance(if over_face { 0.05 } else { 0.0 } + 0.004 * (speed - 6.0).clamp(0.0, 6.0)) { seeing.lost = 1 + (d.between(0.0, 4.0)) as i32 }
        let blur = if speed > 5.0 { d.between(0.0, 0.10) } else { 0.0 }; // fast fingers look shorter
        let mut raw = vec![];
        for k in 0..21 {
            let near = 1.0 / (1.0 - 0.12 * depth[k]);
            let shorten = if [7, 8, 11, 12, 15, 16, 19, 20].contains(&k) { 1.0 - blur } else { 1.0 };
            let x = at.0 + side * (pts[k].0 * near * shorten + seeing.drift.0 + rough * d.bell()) * size;
            let y = at.1 + (pts[k].1 * near * shorten + seeing.drift.1 + rough * d.bell()) * size;
            raw.extend([1.0 - x / ASPECT, y]);
        }
        let behind: Vec<f32> = if self.eye.is_some() { (0..21).map(|k| ((depth[0] - depth[k]) + 2.0 * rough * d.bell()) * size / ASPECT).collect() } else { vec![] };
        let visible = (0..21).filter(|k| (-0.02..1.02).contains(&raw[2 * k]) && (-0.02..1.05).contains(&raw[2 * k + 1])).count();
        let hands = if visible >= 13 && seeing.lost == 0 && shown { vec![(raw, false)] } else { vec![] };
        let depth = if behind.is_empty() || hands.is_empty() { vec![] } else { vec![behind] };
        Frame { t: t as f64, aspect: ASPECT, hands, depth, face: if seeing.hidden > 0 { None } else { Some(self.face(t, seeing.sway)) } }
    }
    /// A point on the head, once the head has moved and leaned.
    fn along(&self, at: P, off: P, lean: f32, share: f32) -> P {
        let (c, h) = (self.p.head, self.p.face);
        let (s, k) = lean.to_radians().sin_cos();
        let q = (at.0 - c.0, at.1 - c.1);
        let to = (c.0 + q.0 * k - q.1 * s + off.0 * h, c.1 + q.0 * s + q.1 * k + off.1 * h);
        (at.0 + share * (to.0 - at.0), at.1 + share * (to.1 - at.1))
    }
    fn face(&self, t: f32, sway: P) -> (Vec<f32>, Vec<f32>) {
        let (p, h) = (&self.p, self.p.face);
        let c = (p.head.0 + 0.006 * (0.9 * t + sway.0).sin(), p.head.1 + 0.004 * (1.3 * t + sway.1).sin());
        let mut v: Vec<P> = vec![c; 478];
        for (i, x, y) in [(10, 0.0, -0.5), (152, 0.0, 0.5), (234, -0.38, 0.0), (454, 0.38, 0.0), (33, -0.2, -0.12), (263, 0.2, -0.12), (1, 0.0, 0.06)] { v[i] = (c.0 + x * h, c.1 + y * h) }
        if let Some(head) = self.head { let (off, lean) = head.at(t); for q in &mut v { *q = self.along(*q, off, lean, 1.0) } }
        (v.iter().flat_map(|q| [1.0 - q.0 / ASPECT, q.1]).collect(), vec![0.0; 52])
    }
}

/// A swipe: raise the hand (or carry on from the last one), sweep, and bring it back curled or drop it.
fn swipe(s: &mut Script, g: Gesture, d: &mut Dice) -> f32 {
    let p = s.p;
    let size = p.near_size();
    let far = p.sweep * size * d.between(0.9, 1.1);
    let quick = p.seconds * d.between(0.9, 1.1);
    let c = p.curve;
    if matches!(g, Gesture::SwipeLeft | Gesture::SwipeRight) {
        let way = if g == Gesture::SwipeRight { 1.0 } else { -1.0 };
        let y = (p.head.1 + p.low * p.face).clamp(0.35, 0.74) + d.between(-0.03, 0.03);
        let mid = p.head.0 + p.side() * d.between(-0.1, 0.45) * p.face;
        let (from, to) = (mid - way * far / 2.0, mid + way * far / 2.0);
        // The hand leads with its edge and turns through the sweep. Turns are for a right hand.
        let lean = |f: f32| [way * p.side() * f * 16.0 * c, -8.0 * c, way * p.side() * f * 32.0 * c];
        let bend = if c > 0.5 { LOOSE } else { FLAT };
        if s.keys.is_empty() { s.start_below(from, bend, [0.0, -20.0, 0.0]); }
        s.key(d.between(0.35, 0.6), (from, y + 0.12 * c * size), size * 0.95, bend, lean(-1.0));
        s.hold(d.between(0.02, 0.45));
        let onset = s.t;
        s.key(quick * 0.5, ((from + to) / 2.0, y - 0.16 * c * size), size, bend, lean(0.0));
        // One sweep, not two: the middle isn't a stop.
        let k = s.keys.len() - 1;
        s.keys.remove(k);
        s.key(quick * 0.5, (to, y + 0.1 * c * size), size * 0.98, bend, lean(1.0));
        s.hold(d.between(0.03, 0.3));
        if d.chance(0.6) { s.key(0.35, (mid, y + 1.3 * size), size * 0.85, HOOKED, [0.0, -40.0, 0.0]); }
        onset
    } else {
        let way = if g == Gesture::SwipeDown { 1.0 } else { -1.0 };
        let far = (0.62 * far).max(1.0 * size);
        let mid = (p.head.0 + p.side() * d.between(0.3, 1.1) * p.face, (p.head.1 + p.low.max(0.6) * p.face).clamp(0.45, 0.68));
        let level = [d.between(-12.0, 12.0) + 20.0 * p.side() * c, -d.between(68.0, 84.0), 0.0];
        let (from, to) = (mid.1 - way * far / 2.0, mid.1 + way * far / 2.0);
        // Most people raise a relaxed hand and then level it; some raise it level.
        let raised = if d.chance(0.35) { level } else { [0.0, -30.0, 0.0] };
        if s.keys.is_empty() { s.start_below(mid.0, LOOSE, raised); }
        s.key(d.between(0.4, 0.6), (mid.0, from), size, LOOSE, raised);
        s.key(d.between(0.12, 0.3), (mid.0, from), size, LOOSE, level);
        s.hold(d.between(0.1, 0.45));
        let onset = s.t;
        s.key(quick * 0.95, (mid.0 + 0.1 * c * size, to), size, LOOSE, level);
        s.hold(d.between(0.05, 0.3));
        onset
    }
}

pub const SWIPES: [(&str, Gesture); 4] = [("swipe left", Gesture::SwipeLeft), ("swipe right", Gesture::SwipeRight), ("swipe up", Gesture::SwipeUp), ("swipe down", Gesture::SwipeDown)];

/// One swipe by this person.
pub fn a_swipe(person: Person, kind: &'static str, g: Gesture, d: &mut Dice) -> Trial {
    let mut s = Script::new(person);
    let onset = swipe(&mut s, g, d);
    let x = s.keys.last().unwrap().at.0;
    s.leave_below(0.45, x);
    let frames = s.frames(d);
    Trial { kind, want: vec![g], onset, frames, person }
}

pub const EVERYDAY: [&str; 12] = ["scratching the face", "scratching the nose", "brushing hair back", "brushing hair aside", "adjusting glasses", "wiping the face",
    "resting the chin", "reaching for a mug", "drinking", "touching the ear", "waving off a fly", "talking with your hands"];

/// One everyday movement by this person.
pub fn everyday(p: Person, kind: &'static str, d: &mut Dice) -> Trial {
    let mut s = Script::new(p);
    let side = p.side();
    let (fs, home) = (p.face_size(), p.head.0 + side * d.between(0.2, 2.6) * p.face);
    let up = d.between(0.3, 0.65);
    match kind {
        "scratching the face" => {
            // Fingertips on the cheek or jaw, a few quick short strokes.
            let spot = (d.between(0.15, 0.42), d.between(-0.1, 0.42));
            let turn = [d.between(0.0, 75.0), d.between(-40.0, 10.0), d.between(-60.0, 30.0)];
            let bend = if d.chance(0.6) { HOOKED } else { LOOSE };
            s.start_below(home, LOOSE, [0.0, -30.0, 0.0]);
            s.touch(up, 12, p.on_face(spot.0, spot.1), fs, bend, turn);
            let (way, far) = (d.between(0.0, 6.28), d.between(0.12, 0.4));
            for k in 0..(4 + d.between(0.0, 8.0) as i32) {
                let f = if k % 2 == 0 { far } else { -far * 0.3 };
                s.touch(d.between(0.09, 0.16), 12, p.on_face(spot.0 + f * way.cos(), spot.1 + f * way.sin()), fs, bend, turn);
            }
        }
        "scratching the nose" => {
            let turn = [d.between(20.0, 70.0), d.between(-40.0, 0.0), d.between(-40.0, 40.0)];
            s.start_below(home, LOOSE, [0.0, -30.0, 0.0]);
            s.touch(up, 8, p.on_face(0.02, 0.08), fs, HALF, turn);
            for k in 0..(3 + d.between(0.0, 5.0) as i32) { s.touch(d.between(0.1, 0.18), 8, p.on_face(if k % 2 == 0 { 0.08 } else { -0.04 }, 0.08), fs, HALF, turn); }
        }
        "brushing hair back" => {
            // Open fingers from the forehead over the top of the head.
            let turn = [d.between(0.0, 65.0), d.between(-15.0, 30.0), d.between(-40.0, 30.0)];
            s.start_below(home, LOOSE, [0.0, -20.0, 0.0]);
            for n in 0..(1 + d.between(0.0, 2.5) as i32) {
                s.touch(if n == 0 { up } else { d.between(0.25, 0.4) }, 12, p.on_face(d.between(-0.1, 0.2), -0.42), fs, LOOSE, turn);
                s.hold(d.between(0.0, 0.12));
                s.touch(d.between(0.25, 0.6), 12, p.on_face(d.between(0.3, 0.7), -d.between(0.75, 1.0)), fs * 0.92, LOOSE, [turn[0] + 25.0, 20.0, turn[2]]);
            }
        }
        "brushing hair aside" => {
            // Sweeping a fringe across the forehead, or hair away from the cheek and over the shoulder.
            let turn = [d.between(-10.0, 60.0), d.between(-20.0, 10.0), d.between(-45.0, 30.0)];
            let y = d.between(-0.5, 0.2);
            s.start_below(home, LOOSE, [0.0, -20.0, 0.0]);
            for n in 0..(1 + d.between(0.0, 2.5) as i32) {
                s.touch(if n == 0 { up } else { d.between(0.2, 0.4) }, 12, p.on_face(d.between(-0.35, -0.05), y), fs, LOOSE, turn);
                s.hold(d.between(0.0, 0.1));
                s.touch(d.between(0.2, 0.5), 12, p.on_face(d.between(0.5, 1.0), y + d.between(-0.1, 0.35)), fs, LOOSE, [turn[0] + 30.0, turn[1], turn[2] - 20.0]);
            }
        }
        "adjusting glasses" => {
            let turn = [d.between(0.0, 50.0), d.between(-30.0, 5.0), d.between(-60.0, 10.0)];
            let bend = if d.chance(0.5) { HALF } else { HOOKED };
            let spot = if d.chance(0.5) { (0.02, -0.08) } else { (0.36, -0.12) };
            s.start_below(home, LOOSE, [0.0, -30.0, 0.0]);
            s.touch(up, 8, p.on_face(spot.0, spot.1), fs, bend, turn).hold(d.between(0.05, 0.3));
            s.touch(0.18, 8, p.on_face(spot.0, spot.1 - 0.07), fs, bend, turn).hold(d.between(0.1, 0.5));
        }
        "wiping the face" => {
            // An open palm down or across the face, or wiping an eye.
            let turn = [d.between(0.0, 50.0), d.between(-20.0, 15.0), d.between(-30.0, 30.0)];
            s.start_below(home, LOOSE, [0.0, -20.0, 0.0]);
            if d.chance(0.5) {
                s.touch(up, 12, p.on_face(0.0, -0.4), fs, LOOSE, turn).hold(d.between(0.0, 0.2));
                s.touch(d.between(0.3, 0.6), 12, p.on_face(0.02, 0.4), fs, LOOSE, turn);
            } else {
                let y = d.between(-0.2, 0.25);
                s.touch(up, 12, p.on_face(-0.32, y), fs, LOOSE, turn).hold(d.between(0.0, 0.1));
                s.touch(d.between(0.22, 0.45), 12, p.on_face(0.42, y), fs, LOOSE, turn);
            }
        }
        "resting the chin" => {
            let turn = [d.between(0.0, 40.0), d.between(-15.0, 15.0), d.between(-60.0, 30.0)];
            let bend = if d.chance(0.4) { CURLED_ALL } else { HOOKED };
            s.start_below(home, LOOSE, [0.0, -20.0, 0.0]);
            s.touch(up, 9, p.on_face(d.between(0.0, 0.3), 0.5), fs, bend, turn).hold(d.between(0.8, 2.0));
            s.touch(0.25, 9, p.on_face(d.between(0.1, 0.35), 0.45), fs, bend, turn).hold(d.between(0.4, 1.2));
        }
        "reaching for a mug" => {
            // Out to the side and towards the camera, palm in or down, then back.
            let level = [side * d.between(-50.0, 10.0), -d.between(35.0, 80.0), d.between(-60.0, 10.0)];
            let x = p.head.0 + side * d.between(1.2, 2.2) * p.face;
            s.start_below(p.head.0 + side * 0.3 * p.face, LOOSE, [0.0, -40.0, 0.0]);
            s.key(d.between(0.3, 0.6), (x, d.between(0.62, 0.8)), p.near_size() * 1.1, LOOSE, level).hold(d.between(0.1, 0.4));
            s.key(0.2, (x, 0.78), p.near_size() * 1.1, HOOKED, level).hold(0.15);
        }
        "drinking" => {
            let grip = [side * d.between(-30.0, 0.0), d.between(-20.0, 10.0), -d.between(50.0, 80.0)];
            let x = p.head.0 + side * d.between(1.0, 1.8) * p.face;
            s.start_below(x, HOOKED, grip);
            s.key(0.4, (x, 0.75), fs * 1.15, HOOKED, grip);
            s.touch(d.between(0.4, 0.8), 9, p.on_face(0.15, 0.4), fs, HOOKED, grip).hold(d.between(0.6, 1.5));
            s.key(d.between(0.35, 0.7), (x, 0.8), fs * 1.15, HOOKED, grip);
        }
        "touching the ear" => {
            let turn = [d.between(0.0, 25.0), d.between(-20.0, 10.0), -d.between(20.0, 70.0)];
            let bend = if d.chance(0.5) { HALF } else { LOOSE };
            s.start_below(home, LOOSE, [0.0, -20.0, 0.0]);
            s.touch(up, 8, p.on_face(0.42, 0.0), fs, bend, turn).hold(d.between(0.1, 0.5));
            for k in 0..3 { s.touch(d.between(0.12, 0.25), 8, p.on_face(0.42, if k % 2 == 0 { -0.12 } else { 0.1 }), fs, bend, turn); }
        }
        "waving off a fly" => {
            // Quick loose flaps near the face, back and forth.
            let y = d.between(-0.2, 0.3);
            s.start_below(home, LOOSE, [0.0, -20.0, 0.0]);
            s.key(up, p.on_face(0.7, y), fs * 1.05, LOOSE, [0.0, 0.0, -30.0]);
            for k in 0..4 { let x = if k % 2 == 0 { 0.1 } else { 0.75 }; s.key(d.between(0.13, 0.22), p.on_face(x, y + d.between(-0.1, 0.1)), fs * 1.05, LOOSE, [if k % 2 == 0 { 25.0 } else { -20.0 }, 0.0, -20.0]); }
        }
        _ => {
            // Hands moving about while you talk: half open, never quite still, in loops.
            let size = p.near_size() * 0.95;
            s.start_below(home, LOOSE, [0.0, -30.0, 0.0]);
            for n in 0..7 {
                let at = (p.head.0 + side * d.between(0.2, 1.5) * p.face, d.between(0.6, 0.8));
                s.key(if n == 0 { up } else { d.between(0.28, 0.6) }, at, size, if d.chance(0.6) { LOOSE } else { HOOKED }, [side * d.between(-35.0, 35.0), d.between(-60.0, 0.0), d.between(-60.0, 30.0)]);
            }
        }
    }
    let out = home + side * d.between(-0.2, 0.5) * p.face;
    s.hold(d.between(0.0, 0.2)).leave_below(d.between(0.3, 0.6), out);
    let frames = s.frames(d);
    Trial { kind, want: vec![], onset: 0.0, frames, person: p }
}
const CURLED_ALL: [[f32; 3]; 4] = [CURLED; 4];

/// `each` of every kind, every one by a different person. The same `seed` always gives the same movements.
pub fn everyone(seed: u64, each: usize) -> Vec<Trial> {
    let mut all = vec![];
    for n in 0..each {
        for (k, (kind, g)) in SWIPES.into_iter().enumerate() { let mut d = Dice::new(seed + 1000 * n as u64 + k as u64); let p = Person::any(&mut d); all.push(a_swipe(p, kind, g, &mut d)) }
        for (k, kind) in EVERYDAY.into_iter().enumerate() { let mut d = Dice::new(seed + 1000 * n as u64 + 100 + k as u64); let p = Person::any(&mut d); all.push(everyday(p, kind, &mut d)) }
    }
    all
}

/// Movements by one person: `each` of every swipe and everyday movement. `d` differs, the person doesn't.
pub fn by(p: Person, seed: u64, each: usize) -> Vec<Trial> {
    let mut all = vec![];
    for n in 0..each {
        for (k, (kind, g)) in SWIPES.into_iter().enumerate() { all.push(a_swipe(p, kind, g, &mut Dice::new(seed + 1000 * n as u64 + k as u64))) }
        for (k, kind) in EVERYDAY.into_iter().enumerate() { all.push(everyday(p, kind, &mut Dice::new(seed + 1000 * n as u64 + 100 + k as u64))) }
    }
    all
}
/// Many different people.
pub fn people(seed: u64, n: usize) -> Vec<Person> { (0..n).map(|k| Person::any(&mut Dice::new(seed + 7919 * k as u64))).collect() }

/// A held shape: raised, held for `seconds` and lowered.
pub fn held(p: Person, spec: Spec, at_chin: bool, seconds: f32, d: &mut Dice) -> Vec<Frame> {
    let mut s = Script::new(p);
    let size = if at_chin { p.face_size() } else { p.near_size() };
    let (pts, _) = h3::project(&h3::pose(&spec));
    let at = if at_chin { let c = p.on_face(0.02, 0.5); (c.0 - p.side() * pts[8].0 * size, c.1 - pts[8].1 * size) } else { (p.head.0 + p.side() * 0.7 * p.face, 0.62) };
    s.still = Some(spec);
    s.keys.push(Key { t: 0.0, at, size, bend: spec.fingers, thumb: spec.thumb, turn: [0.0; 3], seen: true, on: 0.0 });
    s.t = 0.0;
    s.hold(seconds);
    s.frames(d)
}

/// Ways to rest your chin or face on a hand, most of them with a finger or more out.
pub const RESTS: [&str; 9] = ["finger up the cheek", "chin on fist, finger out", "finger over the lips", "two fingers up the cheek", "chin in thumb and finger",
    "cheek in the palm", "chin on curled fingers", "finger at the temple", "thumb up the jaw"];
const TWO_OUT: [[f32; 3]; 4] = [[8.0, 12.0, 6.0], [10.0, 14.0, 8.0], CURLED, CURLED];
/// Where a finger's tip is: index 8, middle 12. 6 and 10 are their middle joints, 4 the thumb's tip.
struct Rest { point: usize, at: P, bend: [[f32; 3]; 4], thumb: h3::Thumb, turn: [f32; 3] }

/// One way of doing it. The forearm comes up from the side of the hand used, so the fingers lean in over the face.
fn a_rest(kind: &str, d: &mut Dice) -> Rest {
    let out = |d: &mut Dice| -> [f32; 3] { [d.between(2.0, 22.0), d.between(4.0, 38.0), d.between(2.0, 22.0)] };
    let across = h3::THUMB_ACROSS;
    let loosely = |d: &mut Dice, mut b: [[f32; 3]; 4]| { let k = d.between(0.72, 1.0); for f in &mut b { if f[0] > 50.0 { *f = f.map(|v| v * k) } } b };
    let one = |d: &mut Dice| { let b = [out(d), CURLED, CURLED, CURLED]; loosely(d, b) };
    match kind {
        "finger up the cheek" => Rest { point: 8, at: (d.between(0.2, 0.46), d.between(-0.15, 0.25)), bend: one(d), thumb: if d.chance(0.5) { h3::THUMB_OUT } else { across }, turn: [d.between(-12.0, 30.0), d.between(-25.0, 25.0), d.between(-50.0, 60.0)] },
        "chin on fist, finger out" => Rest { point: 10, at: (d.between(-0.08, 0.2), d.between(0.46, 0.58)), bend: one(d), thumb: across, turn: [d.between(-10.0, 110.0), d.between(-50.0, 20.0), d.between(-40.0, 60.0)] },
        "finger over the lips" => Rest { point: 8, at: (d.between(-0.06, 0.12), d.between(0.12, 0.34)), bend: one(d), thumb: if d.chance(0.6) { h3::THUMB_OUT } else { across }, turn: [d.between(0.0, 60.0), d.between(-30.0, 15.0), d.between(-40.0, 50.0)] },
        "two fingers up the cheek" => Rest { point: 12, at: (d.between(0.2, 0.46), d.between(-0.2, 0.2)), bend: { let mut b = TWO_OUT; b[0] = out(d); loosely(d, b) }, thumb: h3::THUMB_OUT, turn: [d.between(-12.0, 30.0), d.between(-25.0, 20.0), d.between(-50.0, 50.0)] },
        "chin in thumb and finger" => Rest { point: 8, at: (d.between(-0.1, 0.06), d.between(0.36, 0.54)), bend: { let k = d.between(0.0, 1.0); [[40.0, 60.0, 40.0], [30.0 + 50.0 * k, 40.0 + 50.0 * k, 30.0], [35.0 + 50.0 * k, 45.0 + 50.0 * k, 30.0], [40.0 + 45.0 * k, 45.0 + 50.0 * k, 30.0]] },
            thumb: h3::Thumb::On(0, 3, [-d.between(0.0, 0.3), 0.0, 0.02]), turn: [d.between(0.0, 45.0), d.between(-30.0, 10.0), d.between(-60.0, 30.0)] },
        "cheek in the palm" => Rest { point: 9, at: (d.between(0.2, 0.42), d.between(0.05, 0.35)), bend: if d.chance(0.5) { LOOSE } else { FLAT }, thumb: h3::THUMB_OUT, turn: [d.between(-15.0, 30.0), d.between(-25.0, 15.0), d.between(-70.0, 70.0)] },
        "chin on curled fingers" => Rest { point: 10, at: (d.between(-0.05, 0.25), d.between(0.45, 0.56)), bend: if d.chance(0.5) { CURLED_ALL } else { HOOKED }, thumb: if d.chance(0.5) { h3::THUMB_OUT } else { across }, turn: [d.between(0.0, 60.0), d.between(-30.0, 15.0), d.between(-60.0, 60.0)] },
        "finger at the temple" => Rest { point: 8, at: (d.between(0.3, 0.44), d.between(-0.42, -0.15)), bend: one(d), thumb: if d.chance(0.6) { h3::THUMB_OUT } else { across }, turn: [d.between(-10.0, 45.0), d.between(-25.0, 25.0), d.between(-60.0, 40.0)] },
        // A fist at the jaw with the thumb up along it.
        _ => Rest { point: 4, at: (d.between(0.15, 0.4), d.between(0.1, 0.35)), bend: CURLED_ALL, thumb: h3::Thumb::Point([d.between(-0.6, -0.1), 1.0, 0.15], 5.0, 5.0), turn: [d.between(-15.0, 30.0), d.between(-20.0, 20.0), d.between(-60.0, 40.0)] },
    }
}

/// Resting for `seconds`, the way people do: settling, fidgeting with the finger, taking the hand off for a moment
/// and putting it back, while the head sways and the hand goes along.
pub fn resting(p: Person, kind: &'static str, seconds: f32, d: &mut Dice) -> Trial {
    let mut s = Script::new(p);
    s.head = Some(Head::any(d));
    let side = p.side();
    let home = p.head.0 + side * d.between(0.2, 1.6) * p.face;
    let size = p.face_size() * d.between(0.92, 1.06);
    s.start_below(home, LOOSE, [0.0, -30.0, 0.0]);
    let mut rest = a_rest(kind, d);
    let put = |s: &mut Script, r: &Rest, after: f32| { s.thumb = r.thumb; s.resting = true; s.touch(after, r.point, s.p.on_face(r.at.0, r.at.1), size, r.bend, r.turn); };
    put(&mut s, &rest, d.between(0.35, 0.8));
    while s.t < seconds {
        s.hold(d.between(1.5, 14.0));
        match d.between(0.0, 10.0) {
            // The finger lifts or taps.
            x if x < 3.5 => for _ in 0..(1 + d.between(0.0, 3.0) as i32) {
                let was = rest.bend[0];
                rest.bend[0] = [d.between(0.0, 45.0), d.between(4.0, 50.0), d.between(2.0, 25.0)];
                // The hand stays; only the finger moves.
                let k = *s.keys.last().unwrap();
                let (after, bend) = (d.between(0.15, 0.4), rest.bend);
                s.key(after, k.at, k.size, bend, k.turn).hold(d.between(0.1, 1.5));
                if d.chance(0.6) { rest.bend[0] = was; let (after, bend) = (d.between(0.15, 0.4), rest.bend); s.key(after, k.at, k.size, bend, k.turn); }
            },
            // Settles a little differently.
            x if x < 6.5 => {
                rest.at = (rest.at.0 + d.between(-0.07, 0.07), rest.at.1 + d.between(-0.07, 0.07));
                for (k, far) in [10.0, 8.0, 12.0].into_iter().enumerate() { rest.turn[k] += d.between(-far, far) }
                put(&mut s, &rest, d.between(0.25, 0.7));
            }
            // Another way of resting.
            x if x < 7.5 => { rest = a_rest(kind, d); put(&mut s, &rest, d.between(0.4, 0.9)) }
            // Off for a moment, and back.
            _ => {
                s.resting = false;
                let (bend, turn) = (rest.bend, rest.turn);
                if d.chance(0.6) { let near = p.on_face(rest.at.0 + d.between(0.1, 0.5), rest.at.1 + d.between(0.15, 0.6)); s.touch(d.between(0.25, 0.6), rest.point, near, size * 1.04, bend, turn); s.hold(d.between(0.0, 0.8)); }
                else { let x = home; s.leave_below(d.between(0.35, 0.7), x); s.start_below(home, LOOSE, [0.0, -30.0, 0.0]); }
                put(&mut s, &rest, d.between(0.3, 0.8));
            }
        }
    }
    s.resting = false;
    s.thumb = h3::THUMB_OUT;
    s.hold(0.1).leave_below(d.between(0.35, 0.7), home);
    let frames = s.frames(d);
    Trial { kind, want: vec![], onset: 0.0, frames, person: p }
}

/// The real thing: what `resting` must not get in the way of.
pub const REAL: [&str; 6] = ["scrolling up", "scrolling down", "a long scroll", "moving the cursor", "finger on chin", "two fingers up"];

/// Where a hand is held to be seen by the camera: beside the face, as recorded, or in front of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place { Beside, Close, InFront }
impl Place {
    fn at(self, p: &Person, d: &mut Dice) -> P {
        let (x, y) = match self { Place::Beside => (d.between(0.95, 1.6), d.between(0.2, 1.1)), Place::Close => (d.between(0.55, 0.95), d.between(0.2, 1.0)), Place::InFront => (d.between(-0.3, 0.5), d.between(0.3, 1.0)) };
        let at = p.on_face(x, y);
        (at.0, at.1.min(0.8))
    }
}

/// One go at a real gesture, held out in the air (or on the chin) the way it's meant to be done.
pub fn real(p: Person, kind: &'static str, place: Place, d: &mut Dice) -> Trial {
    let mut s = Script::new(p);
    s.head = Some(Head { hides: 0.0, ..Head::any(d) });
    let size = p.near_size();
    let at = place.at(&p, d);
    let below = at.0 + p.side() * d.between(-0.1, 0.4) * p.face;
    let onset;
    match kind {
        "scrolling up" | "scrolling down" | "a long scroll" => {
            // A finger out, angled to the side. At the screen: bent forward at the knuckle. Up: raised. Down: the
            // whole hand tips over with it. The leans come out as recorded: about 0, -0.7 and +0.9.
            s.thumb = h3::THUMB_ACROSS;
            let (roll, yaw) = (d.between(0.0, 18.0), d.between(-60.0, -38.0));
            let point = |knuckle: f32| [[knuckle, 12.0, 6.0], CURLED, CURLED, CURLED];
            let (still, tilted) = if kind == "scrolling up" { ((point(d.between(62.0, 78.0)), 12.0), (point(d.between(5.0, 35.0)), d.between(0.0, 20.0))) }
                else { ((point(d.between(62.0, 78.0)), 12.0), (point(d.between(88.0, 100.0)), d.between(28.0, 45.0))) };
            s.start_below(below, still.0, [roll, 0.0, yaw]);
            if d.chance(0.5) { s.key(d.between(0.4, 0.7), at, size, still.0, [roll, still.1, yaw]).hold(d.between(0.3, 0.8)); onset = s.t; s.key(d.between(0.2, 0.4), at, size, tilted.0, [roll, tilted.1, yaw]); }
            // Or raised already tilted.
            else { s.key(d.between(0.4, 0.7), at, size, tilted.0, [roll, tilted.1, yaw]); onset = s.t }
            // Leaning in or back takes the arm along, too.
            if kind == "a long scroll" { s.keys.iter_mut().for_each(|k| k.on = 0.0); let share = d.between(0.0, 0.7); s.keys.last_mut().unwrap().on = share; s.hold(d.between(8.0, 15.0)); s.keys.last_mut().unwrap().on = share }
            s.hold(d.between(1.0, 2.5));
        }
        "moving the cursor" => {
            let ring = h3::pinch();
            s.start_below(below, LOOSE, [0.0, -25.0, -20.0]);
            s.key(d.between(0.4, 0.7), at, size, LOOSE, [0.0, -8.0, -25.0]);
            s.thumb = ring.thumb;
            s.key(0.2, at, size, ring.fingers, [0.0, -8.0, -25.0]).hold(d.between(0.2, 0.4));
            onset = s.t;
            // Around the screen, and across the face.
            for x in [d.between(-1.4, -0.7), d.between(-0.2, 0.5), d.between(-0.9, 0.0)] { let to = (at.0 + p.side() * x * p.face, at.1 + d.between(-0.35, 0.15) * p.face); s.key(d.between(0.5, 1.1), to, size, ring.fingers, [0.0, -8.0, -25.0]).hold(d.between(0.0, 0.3)); }
        }
        "finger on chin" => {
            s.thumb = h3::THUMB_ACROSS;
            let turn = [d.between(5.0, 40.0), d.between(-25.0, 5.0), d.between(-30.0, 30.0)];
            s.start_below(below, POINTING, [turn[0], -40.0, turn[2]]);
            s.resting = true;
            s.touch(d.between(0.35, 0.7), 8, p.on_face(d.between(-0.06, 0.1), d.between(0.44, 0.56)), p.face_size(), POINTING, turn);
            onset = s.t;
            s.hold(d.between(2.0, 5.0));
            s.resting = false;
        }
        // To turn it on, or to change what the other hand does: held up to the camera.
        "an open palm" | "a fist" => {
            let shape = if kind == "a fist" { s.thumb = h3::THUMB_ACROSS; [CURLED; 4] } else { FLAT };
            let turn = [d.between(-5.0, 12.0), -d.between(0.0, 18.0), d.between(-15.0, 15.0)];
            s.start_below(below, shape, [0.0, -30.0, 0.0]);
            s.key(d.between(0.4, 0.7), at, size, shape, turn);
            onset = s.t;
            s.hold(d.between(1.5, 2.5));
        }
        _ => {
            s.thumb = h3::Thumb::On(2, 2, [-0.04, 0.02, 0.09]);
            let turn = [d.between(-5.0, 12.0), -d.between(0.0, 18.0), d.between(-15.0, 15.0)];
            s.start_below(below, TWO_OUT, [0.0, -30.0, 0.0]);
            s.key(d.between(0.4, 0.7), at, size, TWO_OUT, turn);
            onset = s.t;
            s.hold(d.between(1.0, 1.6));
        }
    }
    s.hold(0.1).leave_below(d.between(0.35, 0.7), below);
    let frames = s.frames(d);
    Trial { kind, want: vec![], onset, frames, person: p }
}

/// How someone holds the cursor and turns their hand, in degrees and palm lengths.
#[derive(Clone, Copy, Debug)]
pub struct Turner {
    /// How far they turn when they mean it, towards the body and away from it.
    pub inward: f32, pub outward: f32,
    /// How the hand rests: turned in towards the body, and leaning over.
    pub yaw: f32, pub lean: f32,
    /// How much of an arm's sideways swing comes from the elbow, turning the hand along: 0 to 1; and its forearm.
    pub elbow: f32, pub forearm: f32,
    /// How loosely the wrist hangs: how far it turns, leans and nods by itself from one move to the next.
    pub loose: f32,
}
impl Turner {
    pub fn any(d: &mut Dice) -> Turner { Turner { inward: d.between(28.0, 50.0), outward: d.between(28.0, 45.0), yaw: d.between(-40.0, 5.0), lean: d.between(-14.0, 14.0), elbow: d.between(0.0, 1.0), forearm: d.between(2.5, 3.1), loose: d.between(1.0, 6.0) } }
}

/// Holding the cursor. `ORDINARY` mustn't count as turning the hand; the rest are meant.
pub const ORDINARY: [&str; 6] = ["pointing about", "far and fast", "drifting off", "clicking", "to the edge", "leaning over"];
pub const TURNS: [&str; 4] = ["turn out", "turn in", "reach and turn", "turn on the way"];

/// `turns` are the moments a turn begins, begins to go back, and is over, and which way it goes: 1 is right.
pub struct Held { pub frames: Vec<Frame>, pub turns: Vec<(f32, f32, f32, f32)>, pub from: f32 }

/// How a hand is held: turned away from the body, leaning over to the little finger's side, and nodding, in degrees.
#[derive(Clone, Copy)]
struct Hold { yaw: f32, lean: f32, nod: f32 }

pub fn cursor(p: Person, w: Turner, kind: &str, d: &mut Dice) -> Held {
    let mut s = Script::new(p);
    s.eye = Some(Eye::any(w.yaw, -w.lean, d));
    let (ring, size) = (h3::pinch(), p.near_size());
    let home = (p.head.0 + p.side() * d.between(0.5, 1.1) * p.face, (p.head.1 + d.between(0.4, 1.1) * p.face).min(0.72));
    let put = |s: &mut Script, after: f32, wrist: P, h: Hold| {
        let (sin, cos) = (-h.lean).to_radians().sin_cos();
        // The pole goes through the forearm, a little behind the palm.
        let at = (wrist.0 - p.side() * (0.5 * sin - 0.12 * h.yaw.to_radians().sin()) * size, wrist.1 - 0.5 * cos * size);
        s.key(after, at, size, ring.fingers, [-h.lean, -8.0 + h.nod, h.yaw]);
    };
    let base = (home.0, home.1 + 0.5 * size);
    // An arm swinging out (its own side positive) from the elbow turns the hand out too, or leans it over if the
    // forearm stands upright. Not quite the same share of it each time.
    let swing = |x: f32, d: &mut Dice| {
        let (far, share) = ((x / w.forearm).atan().to_degrees(), (w.elbow + d.between(-0.25, 0.25)).clamp(0.0, 1.0));
        Hold { yaw: w.yaw + share * far, lean: w.lean + 0.7 * (1.0 - share) * far, nod: 0.0 }
    };
    s.start_below(home.0, ring.fingers, [-w.lean, -30.0, w.yaw]);
    s.thumb = ring.thumb;
    put(&mut s, d.between(0.4, 0.6), base, Hold { yaw: w.yaw + d.between(-2.0, 2.0), lean: w.lean, nod: 0.0 });
    s.hold(d.between(0.3, 0.6));
    let from = s.t;
    let (mut turns, mut touches) = (vec![], vec![]);
    if TURNS.contains(&kind) {
        // Pointing about a little first.
        for x in [d.between(0.4, 1.2), d.between(-1.2, -0.4), d.between(0.3, 1.2), d.between(-1.0, 1.0), 0.0] {
            let mut h = swing(x, d);
            h.yaw += d.between(-0.8, 0.8) * w.loose;
            put(&mut s, d.between(0.4, 0.9), (base.0 + p.side() * x * size, base.1 + d.between(-0.3, 0.3) * size), h);
            s.hold(d.between(0.3, 0.8));
        }
        let (mut x, mut go, mut h) = (0.0f32, 0.0f32, Hold { yaw: w.yaw, lean: w.lean, nod: 0.0 });
        // Turning before the arm has got there, the way it's going.
        if kind == "turn on the way" { go = d.between(0.3, 1.2) * if d.chance(0.5) { 1.0 } else { -1.0 } }
        if kind == "reach and turn" { x = d.between(0.4, 1.3) * if d.chance(0.5) { 1.0 } else { -1.0 }; h = swing(x, d); put(&mut s, d.between(0.4, 0.8), (base.0 + p.side() * x * size, base.1 + d.between(-0.4, 0.3) * size), h); s.hold(d.between(0.1, 0.5)); }
        // On the way they were going, or either way.
        let out = match kind { "turn out" => true, "turn in" => false, _ => x + go > 0.0 };
        let far = if out { w.outward } else { -w.inward } * d.between(0.85, 1.1);
        if go != 0.0 { h = swing(go, d) }
        let here = (base.0 + p.side() * (x + go) * size, base.1);
        let begun = s.t;
        put(&mut s, d.between(0.2, 0.45), here, Hold { yaw: h.yaw + far, lean: h.lean + d.between(-10.0, 10.0), nod: d.between(-6.0, 6.0) });
        s.hold(d.between(0.5, 1.6));
        let back = s.t;
        put(&mut s, d.between(0.15, 0.35), here, Hold { yaw: h.yaw + d.between(-5.0, 5.0), ..h });
        turns.push((begun, back, s.t, if out { p.side() } else { -p.side() }));
        s.hold(1.0);
    } else {
        let mut rest = 0.0;
        while s.t < from + 20.0 {
            let far = match kind { "far and fast" => 1.8, "clicking" => 0.7, _ => 1.2 };
            let (mut x, y) = (d.between(-far, far), d.between(-0.5 * far, 0.35 * far));
            // As far as the picture goes, out to the hand's own side.
            if kind == "to the edge" && d.chance(0.5) { x = ((if p.right_handed { ASPECT - base.0 } else { base.0 }) / size - 0.75).clamp(0.5, 3.5) }
            if kind == "drifting off" { rest = (rest + d.between(-6.0, 6.0)).clamp(-14.0, 14.0) }
            let mut h = swing(x, d);
            h.yaw += rest + 1.5 * d.between(-w.loose, w.loose);
            h.lean += d.between(-w.loose, w.loose) + d.between(0.0, 4.0) * y;
            h.nod = d.between(-2.0, 2.0) * w.loose;
            let to = (base.0 + p.side() * x * size, base.1 + y * size);
            put(&mut s, if kind == "far and fast" { d.between(0.25, 0.5) } else { d.between(0.35, 1.1) }, to, h);
            s.hold(d.between(0.05, 0.9));
            if kind == "clicking" {
                // The little finger comes over to the pinch and goes back; the hand rocks a little with it.
                touches.push(s.t);
                put(&mut s, 0.14, to, Hold { yaw: h.yaw + d.between(-4.0, 4.0), lean: h.lean + d.between(-3.0, 3.0), ..h }); s.hold(0.08);
                put(&mut s, 0.16, to, h); s.hold(0.25);
            }
            if kind == "leaning over" {
                // Like turning a dial, as far as the wrist goes.
                let over = d.between(18.0, 32.0) * if d.chance(0.5) { 1.0 } else { -0.7 };
                put(&mut s, d.between(0.2, 0.45), to, Hold { lean: h.lean + over, yaw: h.yaw + d.between(-4.0, 4.0), ..h }); s.hold(d.between(0.3, 1.2));
                put(&mut s, d.between(0.15, 0.35), to, h); s.hold(0.3);
            }
        }
    }
    // Letting go: the fingers open before the hand drops.
    let k = *s.keys.last().unwrap();
    s.key(0.15, k.at, size, FLAT, k.turn).hold(0.3);
    s.leave_below(0.5, home.0);
    let mut frames = s.frames(d);
    for f in &mut frames {
        let Some((v, _)) = f.hands.first_mut() else { continue };
        let Some(t) = touches.iter().map(|t| f.t as f32 - t).find(|t| (0.0..0.38).contains(t)) else { continue };
        let near = (t / 0.14).min((0.38 - t) / 0.16).clamp(0.0, 1.0);
        bring_over(v, 17, near);
    }
    Held { frames, turns, from }
}

/// A finger, by its knuckle, comes over to where thumb and index meet, 0 to 1.
fn bring_over(v: &mut [f32], knuckle: usize, near: f32) {
    for k in 0..2 {
        let to = (v[2 * 4 + k] + v[2 * 8 + k]) / 2.0;
        let from = v[2 * knuckle + k];
        for (i, along) in [(1, 0.4), (2, 0.75), (3, 0.96)] { let q = &mut v[2 * (knuckle + i) + k]; *q += near * (from + along * (to - from) - *q) }
    }
}

/// Pinching, then turning as far as feels easy to one side and the other, as asked for when fitting.
pub fn both_ways(p: Person, w: Turner, d: &mut Dice) -> Vec<Frame> {
    let mut s = Script::new(p);
    s.eye = Some(Eye { gain: 1.0, ..Eye::any(w.yaw, -w.lean, d) });
    let (ring, size) = (h3::pinch(), p.near_size());
    let at = (p.head.0 + p.side() * 0.7 * p.face, (p.head.1 + 0.7 * p.face).min(0.72));
    s.thumb = ring.thumb;
    for (after, turn, hold) in [(0.0, 0.0, 0.9), (0.4, w.outward, 0.5), (0.5, 0.0, 0.2), (0.4, -w.inward, 0.5), (0.4, 0.0, 1.5)] {
        s.key(after, at, size, ring.fingers, [-w.lean, -8.0, w.yaw + turn + d.between(-1.5, 1.5)]).hold(hold);
    }
    s.frames(d)
}

/// Someone holding the cursor who watches it, moment by moment. Places are in palm lengths and turns in degrees, to their right and down.
pub struct Live { s: Script, w: Turner, seeing: Seeing, base: P, shake: [f32; 6], pub t: f32, pub at: P, pub turn: f32, pub open: bool, /** How far the little and the middle finger have come over to click, 0 to 1. */ pub touch: [f32; 2], /** This time, how much of a swing comes from the elbow. */ pub elbow: f32, /** What swinging has turned it so far. */ along: P, was: f32 }
impl Live {
    pub fn new(p: Person, w: Turner, d: &mut Dice) -> Live {
        let mut s = Script::new(p);
        s.eye = Some(Eye::any(w.yaw, -w.lean, d));
        let base = (p.head.0 + p.side() * d.between(0.5, 1.1) * p.face, (p.head.1 + d.between(0.4, 1.1) * p.face).min(0.72));
        Live { s, w, seeing: Seeing::new(d), base, shake: std::array::from_fn(|_| d.between(0.0, 6.28)), t: 0.0, at: (0.0, 0.0), turn: 0.0, open: false, touch: [0.0; 2], elbow: w.elbow, along: (0.0, 0.0), was: 0.0 }
    }
    /// The next movement comes from the elbow about as much as they usually do.
    pub fn vary(&mut self, d: &mut Dice) { self.elbow = (self.w.elbow + d.between(-0.25, 0.25)).clamp(0.0, 1.0) }
    /// What the camera sees next. A hand in the air is never quite still.
    pub fn frame(&mut self, d: &mut Dice) -> Frame {
        let (p, w, size) = (self.s.p, self.w, self.s.p.near_size());
        let shake = |k: usize, slow: f32, fast: f32| slow * (2.6 * self.t + self.shake[k]).sin() + fast * (47.0 * self.t + self.shake[k + 3]).sin();
        let far = (p.side() * self.at.0 / w.forearm).atan().to_degrees();
        self.along = (self.along.0 + self.elbow * (far - self.was), self.along.1 + 0.7 * (1.0 - self.elbow) * (far - self.was));
        self.was = far;
        // Back in the middle it's as it was, however it got there.
        if self.open { self.along = (self.w.elbow * far, 0.7 * (1.0 - self.w.elbow) * far) }
        let (yaw, lean) = (w.yaw + p.side() * self.turn + self.along.0 + shake(0, 0.25, 0.12), w.lean + self.along.1);
        let at = (self.base.0 + (self.at.0 + shake(1, 0.008, 0.002)) * size, self.base.1 + (self.at.1 + shake(2, 0.008, 0.002)) * size);
        let ring = h3::pinch();
        let spec = if self.open { Script::spec(FLAT, h3::THUMB_OUT, [-lean, -8.0, yaw]) } else { Script::spec(ring.fingers, ring.thumb, [-lean, -8.0, yaw]) };
        let mut f = self.s.see(&mut self.seeing, self.t, at, &spec, size, false, true, d);
        if let Some((v, _)) = f.hands.first_mut() { for (k, near) in [17, 9].into_iter().zip(self.touch) { bring_over(v, k, near) } }
        self.t += 1.0 / 30.0 * d.between(0.92, 1.08);
        f
    }
}
