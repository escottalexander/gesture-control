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
struct Key { t: f32, at: P, size: f32, bend: [[f32; 3]; 4], thumb: h3::Thumb, /** roll, pitch, yaw */ turn: [f32; 3], seen: bool }

pub struct Trial { pub kind: &'static str, pub want: Vec<Gesture>, /** When the first wanted sweep began. */ pub onset: f32, pub frames: Vec<Frame>, pub person: Person }

/// A movement being put together.
struct Script { p: Person, keys: Vec<Key>, t: f32, /** A shape held as it is, turns and all. */ still: Option<Spec> }

const FLAT: [[f32; 3]; 4] = [STRAIGHT; 4];
const LOOSE: [[f32; 3]; 4] = [[12.0, 16.0, 8.0], [14.0, 18.0, 10.0], [16.0, 20.0, 10.0], [16.0, 20.0, 12.0]];
const HOOKED: [[f32; 3]; 4] = [[25.0, 45.0, 25.0], [28.0, 50.0, 30.0], [30.0, 55.0, 30.0], [34.0, 55.0, 30.0]];
const POINTING: [[f32; 3]; 4] = [[8.0, 12.0, 6.0], CURLED, CURLED, CURLED];
const HALF: [[f32; 3]; 4] = [[10.0, 20.0, 10.0], [30.0, 50.0, 30.0], [55.0, 75.0, 45.0], [65.0, 80.0, 45.0]];

impl Script {
    fn new(p: Person) -> Script { Script { p, keys: vec![], t: 0.0, still: None } }
    fn spec(bend: [[f32; 3]; 4], thumb: h3::Thumb, turn: [f32; 3]) -> Spec { Spec::new(bend, 0.7, thumb).turned([(0, turn[1]), (1, turn[2]), (2, turn[0])]) }
    fn key(&mut self, after: f32, at: P, size: f32, bend: [[f32; 3]; 4], turn: [f32; 3]) -> &mut Self {
        self.t += after;
        let thumb = h3::THUMB_OUT;
        self.keys.push(Key { t: self.t, at, size, bend, thumb, turn, seen: true });
        self
    }
    /// The hand placed so that a fingertip (or other point) touches a place.
    fn touch(&mut self, after: f32, point: usize, place: P, size: f32, bend: [[f32; 3]; 4], turn: [f32; 3]) -> &mut Self {
        let (pts, _) = h3::project(&h3::pose(&Script::spec(bend, h3::THUMB_OUT, turn)));
        let side = self.p.side();
        self.key(after, (place.0 - side * pts[point].0 * size, place.1 - pts[point].1 * size), size, bend, turn)
    }
    fn hold(&mut self, seconds: f32) -> &mut Self { let mut k = *self.keys.last().unwrap(); self.t += seconds; k.t = self.t; self.keys.push(k); self }
    /// Out of view, below the picture.
    fn start_below(&mut self, x: f32, bend: [[f32; 3]; 4], turn: [f32; 3]) -> &mut Self { let s = self.p.face_size() * 1.1; self.key(0.4, (x, 1.25), s, bend, turn) }
    fn leave_below(&mut self, after: f32, x: f32) -> &mut Self { let k = *self.keys.last().unwrap(); self.key(after, (x, 1.3), k.size, LOOSE, [k.turn[0], k.turn[1] - 25.0, k.turn[2]]).hold(0.7) }

    fn frames(&self, d: &mut Dice) -> Vec<Frame> {
        let ease = |f: f32| f * f * f * (10.0 - 15.0 * f + 6.0 * f * f); // how arms move: slow, fast, slow
        let (mut out, mut t, mut lost, mut drift) = (vec![], 0.0f32, 0, (0.0f32, 0.0f32));
        let mut before: Option<P> = None;
        let sway = (d.between(0.0, 6.0), d.between(0.0, 6.0));
        while t < self.t {
            let i = self.keys.iter().position(|k| k.t > t).unwrap_or(self.keys.len() - 1).max(1);
            let (a, b) = (&self.keys[i - 1], &self.keys[i]);
            let f = ease(((t - a.t) / (b.t - a.t).max(1e-3)).clamp(0.0, 1.0));
            let mix = |x: f32, y: f32| x + (y - x) * f;
            let spec = Script::spec(std::array::from_fn(|n| std::array::from_fn(|j| mix(a.bend[n][j], b.bend[n][j]))), a.thumb, std::array::from_fn(|n| mix(a.turn[n], b.turn[n])));
            let spec = self.still.unwrap_or(spec);
            let size = mix(a.size, b.size);
            // Nobody holds perfectly still.
            let at = (mix(a.at.0, b.at.0) + 0.004 * (1.7 * t + sway.0).sin(), mix(a.at.1, b.at.1) + 0.004 * (2.3 * t + sway.1).sin());
            let speed = before.map_or(0.0, |q: P| (at.0 - q.0).hypot(at.1 - q.1) * 30.0 / size);
            before = Some(at);
            let pose = h3::pose(&spec);
            let (pts, depth) = h3::project(&pose);
            let side = self.p.side();
            // The tracker's own wander, which lasts a few frames, and each point's jitter, worse when blurred.
            drift = (0.8 * drift.0 + 0.006 * d.bell(), 0.8 * drift.1 + 0.006 * d.bell());
            let rough = 0.008 + 0.0028 * speed.min(12.0);
            let centre = (self.p.head.0, self.p.head.1);
            let over_face = (at.0 - centre.0).abs() < 0.45 * self.p.face && (at.1 - centre.1).abs() < 0.65 * self.p.face;
            // Skin over skin, and blur, lose the hand for a few frames.
            if lost > 0 { lost -= 1 } else if d.chance(if over_face { 0.05 } else { 0.0 } + 0.004 * (speed - 6.0).clamp(0.0, 6.0)) { lost = 1 + (d.between(0.0, 4.0)) as i32 }
            let blur = if speed > 5.0 { d.between(0.0, 0.10) } else { 0.0 }; // fast fingers look shorter
            let mut raw = vec![];
            for k in 0..21 {
                let near = 1.0 / (1.0 - 0.12 * depth[k]);
                let shorten = if [7, 8, 11, 12, 15, 16, 19, 20].contains(&k) { 1.0 - blur } else { 1.0 };
                let x = at.0 + side * (pts[k].0 * near * shorten + drift.0 + rough * d.bell()) * size;
                let y = at.1 + (pts[k].1 * near * shorten + drift.1 + rough * d.bell()) * size;
                raw.extend([1.0 - x / ASPECT, y]);
            }
            let visible = (0..21).filter(|k| (-0.02..1.02).contains(&raw[2 * k]) && (-0.02..1.05).contains(&raw[2 * k + 1])).count();
            let hands = if visible >= 13 && lost == 0 && a.seen { vec![(raw, false)] } else { vec![] };
            out.push(Frame { t: t as f64, aspect: ASPECT, hands, face: Some(self.face(t, sway)) });
            t += 1.0 / 30.0 * d.between(0.92, 1.08);
        }
        out
    }
    fn face(&self, t: f32, sway: P) -> (Vec<f32>, Vec<f32>) {
        let (p, h) = (&self.p, self.p.face);
        let c = (p.head.0 + 0.006 * (0.9 * t + sway.0).sin(), p.head.1 + 0.004 * (1.3 * t + sway.1).sin());
        let mut v: Vec<P> = vec![c; 478];
        for (i, x, y) in [(10, 0.0, -0.5), (152, 0.0, 0.5), (234, -0.38, 0.0), (454, 0.38, 0.0), (33, -0.2, -0.12), (263, 0.2, -0.12), (1, 0.0, 0.06)] { v[i] = (c.0 + x * h, c.1 + y * h) }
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
            let turn = [-d.between(0.0, 75.0), d.between(-40.0, 10.0), d.between(-60.0, 30.0)];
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
            let turn = [-d.between(20.0, 70.0), d.between(-40.0, 0.0), d.between(-40.0, 40.0)];
            s.start_below(home, LOOSE, [0.0, -30.0, 0.0]);
            s.touch(up, 8, p.on_face(0.02, 0.08), fs, HALF, turn);
            for k in 0..(3 + d.between(0.0, 5.0) as i32) { s.touch(d.between(0.1, 0.18), 8, p.on_face(if k % 2 == 0 { 0.08 } else { -0.04 }, 0.08), fs, HALF, turn); }
        }
        "brushing hair back" => {
            // Open fingers from the forehead over the top of the head.
            let turn = [-d.between(0.0, 65.0), d.between(-15.0, 30.0), d.between(-40.0, 30.0)];
            s.start_below(home, LOOSE, [0.0, -20.0, 0.0]);
            for n in 0..(1 + d.between(0.0, 2.5) as i32) {
                s.touch(if n == 0 { up } else { d.between(0.25, 0.4) }, 12, p.on_face(d.between(-0.1, 0.2), -0.42), fs, LOOSE, turn);
                s.hold(d.between(0.0, 0.12));
                s.touch(d.between(0.25, 0.6), 12, p.on_face(d.between(0.3, 0.7), -d.between(0.75, 1.0)), fs * 0.92, LOOSE, [turn[0] - 25.0, 20.0, turn[2]]);
            }
        }
        "brushing hair aside" => {
            // Sweeping a fringe across the forehead, or hair away from the cheek and over the shoulder.
            let turn = [-d.between(-10.0, 60.0), d.between(-20.0, 10.0), d.between(-45.0, 30.0)];
            let y = d.between(-0.5, 0.2);
            s.start_below(home, LOOSE, [0.0, -20.0, 0.0]);
            for n in 0..(1 + d.between(0.0, 2.5) as i32) {
                s.touch(if n == 0 { up } else { d.between(0.2, 0.4) }, 12, p.on_face(d.between(-0.35, -0.05), y), fs, LOOSE, turn);
                s.hold(d.between(0.0, 0.1));
                s.touch(d.between(0.2, 0.5), 12, p.on_face(d.between(0.5, 1.0), y + d.between(-0.1, 0.35)), fs, LOOSE, [turn[0] - 30.0, turn[1], turn[2] - 20.0]);
            }
        }
        "adjusting glasses" => {
            let turn = [-d.between(0.0, 50.0), d.between(-30.0, 5.0), d.between(-60.0, 10.0)];
            let bend = if d.chance(0.5) { HALF } else { HOOKED };
            let spot = if d.chance(0.5) { (0.02, -0.08) } else { (0.36, -0.12) };
            s.start_below(home, LOOSE, [0.0, -30.0, 0.0]);
            s.touch(up, 8, p.on_face(spot.0, spot.1), fs, bend, turn).hold(d.between(0.05, 0.3));
            s.touch(0.18, 8, p.on_face(spot.0, spot.1 - 0.07), fs, bend, turn).hold(d.between(0.1, 0.5));
        }
        "wiping the face" => {
            // An open palm down or across the face, or wiping an eye.
            let turn = [-d.between(0.0, 50.0), d.between(-20.0, 15.0), d.between(-30.0, 30.0)];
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
            let turn = [-d.between(0.0, 40.0), d.between(-15.0, 15.0), d.between(-60.0, 30.0)];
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
            let turn = [-d.between(0.0, 25.0), d.between(-20.0, 10.0), -d.between(20.0, 70.0)];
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
    s.keys.push(Key { t: 0.0, at, size, bend: spec.fingers, thumb: spec.thumb, turn: [0.0; 3], seen: true });
    s.t = 0.0;
    s.hold(seconds);
    s.frames(d)
}
