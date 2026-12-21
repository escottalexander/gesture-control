//! A jointed 3D hand for the how-to drawings, so each pose has a believable shape: real bone
//! lengths, fingers that curl at their joints, a thumb that reaches where it should, and the whole
//! hand turned the way you'd hold it. Points follow MediaPipe's 21-landmark order.
//!
//! The hand is a right hand seen as in a mirror. In its own frame the wrist is at the origin, the
//! fingers point up (+y), the little finger is towards +x and the palm faces the viewer (+z).
//! Lengths are in palm lengths.

pub type V3 = [f32; 3];

fn add(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn mul(a: V3, k: f32) -> V3 { [a[0] * k, a[1] * k, a[2] * k] }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn len(a: V3) -> f32 { dot(a, a).sqrt() }
fn unit(a: V3) -> V3 { mul(a, 1.0 / len(a).max(1e-6)) }
fn mix(a: V3, b: V3, f: f32) -> V3 { add(a, mul(sub(b, a), f)) }

/// Knuckles (MCP joints), index to little finger. The palm cups a little towards the little finger.
const KNUCKLES: [V3; 4] = [[-0.33, 0.90, 0.0], [-0.11, 0.97, 0.0], [0.10, 0.93, 0.02], [0.28, 0.82, 0.06]];
/// Each finger's bones, nearest the palm first.
const BONES: [[f32; 3]; 4] = [[0.36, 0.22, 0.18], [0.39, 0.25, 0.19], [0.36, 0.24, 0.18], [0.28, 0.18, 0.16]];
/// How far each finger fans out from straight up, in degrees, towards the little finger.
const FAN: [f32; 4] = [-9.0, -2.0, 5.0, 13.0];
const THUMB_BASE: V3 = [-0.17, 0.2, 0.04];
const THUMB_BONES: [f32; 3] = [0.38, 0.29, 0.24];

/// Where the thumb goes.
#[derive(Clone, Copy, Debug)]
pub enum Thumb {
    /// Pointing along this direction, bent at its two outer joints by these angles (degrees).
    Point(V3, f32, f32),
    /// Its tip on a point of a finger: (finger 0-3, joint 0-3 from knuckle to tip), nudged by an offset.
    On(usize, usize, V3),
    /// Its tip where all the fingertips meet.
    Gather,
}

/// A pose: how bent each finger is, how spread, where the thumb goes, and how the hand is turned.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    /// Bend at each finger's three joints, in degrees. Positive curls towards the palm.
    pub fingers: [[f32; 3]; 4],
    /// 1 is the natural fan; 0 keeps them together; below 0 draws them in.
    pub spread: f32,
    pub thumb: Thumb,
    /// Turns applied in order after posing: (axis 0=x 1=y 2=z, degrees).
    pub turn: [(usize, f32); 3],
}

pub const STRAIGHT: [f32; 3] = [0.0, 0.0, 0.0];
pub const CURLED: [f32; 3] = [88.0, 100.0, 62.0];
pub const RELAXED: [f32; 3] = [28.0, 38.0, 20.0];
const FACE_ON: [(usize, f32); 3] = [(0, 0.0), (1, 0.0), (2, 0.0)];
/// The thumb held out to the side, a little forward.
pub const THUMB_OUT: Thumb = Thumb::Point([-0.72, 0.6, 0.35], 8.0, 6.0);
/// The thumb lying across the middle bones of the first two curled fingers, as in a fist.
pub const THUMB_ACROSS: Thumb = Thumb::On(1, 2, [-0.05, 0.03, 0.09]);

impl Spec {
    pub const fn new(fingers: [[f32; 3]; 4], spread: f32, thumb: Thumb) -> Spec { Spec { fingers, spread, thumb, turn: FACE_ON } }
    pub const fn turned(mut self, turn: [(usize, f32); 3]) -> Spec { self.turn = turn; self }
    /// The same pose with one finger bent differently.
    pub const fn with_finger(mut self, finger: usize, bend: [f32; 3]) -> Spec { self.fingers[finger] = bend; self }
}

pub fn palm() -> Spec { Spec::new([STRAIGHT; 4], 1.0, THUMB_OUT) }
pub fn fist() -> Spec { Spec::new([CURLED; 4], 0.2, THUMB_ACROSS) }
/// `up` lists which fingers are raised, index first.
pub fn fingers_up(up: [bool; 4]) -> Spec {
    let f = up.map(|u| if u { STRAIGHT } else { CURLED });
    // With fingers raised, the thumb holds down the first curled one.
    let first_down = up.iter().position(|u| !u).unwrap_or(3);
    Spec::new(f, 0.6, Thumb::On(first_down, 2, [-0.04, 0.02, 0.09]))
}
/// Thumb and index tips together in a ring, the other fingers up; turned a little so the ring shows.
pub fn pinch() -> Spec {
    Spec::new([[40.0, 60.0, 40.0], [20.0, 25.0, 15.0], [18.0, 22.0, 12.0], [15.0, 20.0, 10.0]], 0.9, Thumb::On(0, 3, [0.0, 0.0, 0.02])).turned(PINCH_VIEW)
}
pub const PINCH_VIEW: [(usize, f32); 3] = [(1, -25.0), (0, -8.0), (2, 0.0)];
/// Every fingertip on the thumb's tip, like a closed beak; seen from the side.
pub fn bunch() -> Spec {
    Spec::new([[18.0, 40.0, 16.0], [16.0, 36.0, 14.0], [20.0, 36.0, 14.0], [26.0, 36.0, 14.0]], -1.6, Thumb::Gather).turned([(1, -70.0), (0, 0.0), (2, 0.0)])
}
pub fn thumbs_up() -> Spec {
    // A fist turned on its side, knuckles towards you, thumb up; seen a little from the side.
    Spec::new([CURLED; 4], 0.2, Thumb::Point([-1.0, 0.25, 0.15], 0.0, 0.0)).turned([(2, -90.0), (1, -65.0), (0, -12.0)])
}
pub fn thumbs_down() -> Spec {
    Spec::new([CURLED; 4], 0.2, Thumb::Point([-1.0, 0.25, 0.15], 0.0, 0.0)).turned([(2, 90.0), (1, 65.0), (0, 12.0)])
}
/// A fist, palm to you, the thumb pointing straight out to your left.
pub fn thumb_left() -> Spec { Spec::new([CURLED; 4], 0.2, Thumb::Point([-1.0, -0.05, 0.2], 0.0, 0.0)) }
/// Palm to the floor, fingers pointing ahead and to the left, seen from a little above.
pub fn level() -> Spec { Spec::new([[6.0, 4.0, 2.0]; 4], 0.7, Thumb::Point([-0.5, 0.8, 0.1], 5.0, 5.0)).turned([(0, -78.0), (1, 38.0), (0, 24.0)]) }

/// Blends two poses: joint angles and turns move smoothly; the thumb glides between its places.
pub fn blend(a: &Spec, b: &Spec, f: f32) -> [V3; 21] {
    let f = f.clamp(0.0, 1.0);
    let lerp = |x: f32, y: f32| x + (y - x) * f;
    let fingers = std::array::from_fn(|i| std::array::from_fn(|j| lerp(a.fingers[i][j], b.fingers[i][j])));
    let spread = lerp(a.spread, b.spread);
    let (pa, pb) = (pose(a), pose(b));
    let mut p = finger_points(&fingers, spread);
    for k in 1..5 { p[k] = mix(pa[k], pb[k], f) }
    // Keep a thumb that touches a finger touching it while the finger moves.
    if let (Thumb::On(fi, j, off), true) = (b.thumb, f > 0.999) { let t = add(p[5 + 4 * fi + j], off); p[1..5].copy_from_slice(&thumb_reach(t)) }
    let turn: [(usize, f32); 3] = std::array::from_fn(|i| (b.turn[i].0, lerp(a.turn[i].1, b.turn[i].1)));
    // Turns only blend sensibly about the same axes.
    let turn = if (0..3).all(|i| a.turn[i].0 == b.turn[i].0) { turn } else if f < 0.5 { a.turn } else { b.turn };
    p.map(|q| rotate(q, &turn))
}

/// A pose's 21 points, turned.
pub fn pose(s: &Spec) -> [V3; 21] {
    let mut p = finger_points(&s.fingers, s.spread);
    let thumb = match s.thumb {
        Thumb::Point(dir, a, b) => thumb_chain(unit(dir), a, b),
        Thumb::On(f, j, off) => thumb_reach(add(p[5 + 4 * f + j], off)),
        Thumb::Gather => {
            let tips = [8, 12, 16, 20].map(|i| p[i]);
            let mid = mul(tips.iter().fold([0.0; 3], |s, t| add(s, *t)), 0.25);
            thumb_reach(add(mid, [-0.02, -0.02, 0.05]))
        }
    };
    p[1..5].copy_from_slice(&thumb);
    p.map(|q| rotate(q, &s.turn))
}

fn finger_points(bend: &[[f32; 3]; 4], spread: f32) -> [V3; 21] {
    let mut p = [[0.0f32; 3]; 21];
    for i in 0..4 {
        let fan = (FAN[i] * spread).to_radians();
        let axis = [fan.sin(), fan.cos(), 0.0];
        let mut at = KNUCKLES[i];
        p[5 + 4 * i] = at;
        let mut angle = 0.0f32;
        for j in 0..3 {
            angle += bend[i][j].to_radians();
            let dir = add(mul(axis, angle.cos()), mul([0.0, 0.0, 1.0], angle.sin()));
            at = add(at, mul(dir, BONES[i][j]));
            p[6 + 4 * i + j] = at;
        }
    }
    p
}

/// The thumb from its base along `dir`, bent towards the palm at its two outer joints.
fn thumb_chain(dir: V3, a: f32, b: f32) -> [V3; 4] {
    // It bends towards the palm and the little finger.
    let towards = unit(sub([0.6, 0.0, 0.8], mul(dir, dot([0.6, 0.0, 0.8], dir))));
    let bent = |deg: f32| { let r = deg.to_radians(); add(mul(dir, r.cos()), mul(towards, r.sin())) };
    let mcp = add(THUMB_BASE, mul(dir, THUMB_BONES[0]));
    let ip = add(mcp, mul(bent(a), THUMB_BONES[1]));
    let tip = add(ip, mul(bent(a + b), THUMB_BONES[2]));
    [THUMB_BASE, mcp, ip, tip]
}

/// The thumb with its tip on `target`: its first bone heads that way, the other two bend to reach.
fn thumb_reach(target: V3) -> [V3; 4] {
    let toward = unit(sub(target, THUMB_BASE));
    let first = unit(mix(unit([-0.55, 0.55, 0.6]), toward, 0.45));
    let mcp = add(THUMB_BASE, mul(first, THUMB_BONES[0]));
    let (p, d) = (THUMB_BONES[1], THUMB_BONES[2]);
    let gap = sub(target, mcp);
    let dist = len(gap).clamp((p - d).abs() + 1e-3, p + d - 1e-3);
    let u = unit(gap);
    let tip = add(mcp, mul(u, dist));
    // The middle joint bulges away from the palm, out to the thumb's side.
    let out = [-0.7, 0.1, 0.7];
    let v = unit(sub(out, mul(u, dot(out, u))));
    let along = (p * p - d * d + dist * dist) / (2.0 * dist);
    let ip = add(add(mcp, mul(u, along)), mul(v, (p * p - along * along).max(0.0).sqrt()));
    [THUMB_BASE, mcp, ip, tip]
}

fn rotate(p: V3, turn: &[(usize, f32); 3]) -> V3 {
    // Turn about the middle of the palm, so the hand stays in place.
    let c = [0.0, 0.5, 0.0];
    let mut q = sub(p, c);
    for &(axis, deg) in turn {
        let (s, k) = deg.to_radians().sin_cos();
        q = match axis {
            0 => [q[0], q[1] * k - q[2] * s, q[1] * s + q[2] * k],
            1 => [q[0] * k + q[2] * s, q[1], -q[0] * s + q[2] * k],
            _ => [q[0] * k - q[1] * s, q[0] * s + q[1] * k, q[2]],
        };
    }
    add(q, c)
}

/// Seen from the front: (x, y) with y down, around the palm's middle, plus how near each point is.
pub fn project(p: &[V3; 21]) -> ([(f32, f32); 21], [f32; 21]) {
    (p.map(|q| (q[0], 0.5 - q[1])), p.map(|q| q[2]))
}

/// A hand placed in the drawing box: 0 to 1 across, with each point's nearness.
#[derive(Clone, Debug)]
pub struct Solid { pub pts: [(f32, f32); 21], pub depth: [f32; 21], /** Palm length in box units. */ pub size: f32 }

/// What to draw, back to front: the palm, then each finger as one thick line.
pub enum Mark { Palm(Vec<(f32, f32)>), Finger(Vec<(f32, f32)>, /** width, box units */ f32, /** 0 far to 1 near */ f32) }

const CHAINS: [[usize; 4]; 5] = [[1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 11, 12], [13, 14, 15, 16], [17, 18, 19, 20]];

impl Solid {
    pub fn new(p: &[V3; 21], at: (f32, f32), size: f32, mirror: bool) -> Solid {
        let (pts, depth) = project(p);
        let flip = if mirror { -1.0 } else { 1.0 };
        Solid { pts: pts.map(|(x, y)| (at.0 + flip * x * size, at.1 + y * size)), depth, size }
    }
    /// Moves the hand so the middle of everything drawn is at `at`.
    pub fn centred(mut self, at: (f32, f32)) -> Solid {
        let (x0, x1, y0, y1) = self.pts.iter().fold((f32::MAX, f32::MIN, f32::MAX, f32::MIN), |(a, b, c, d), p| (a.min(p.0), b.max(p.0), c.min(p.1), d.max(p.1)));
        let (dx, dy) = (at.0 - (x0 + x1) / 2.0, at.1 - (y0 + y1) / 2.0);
        for p in &mut self.pts { *p = (p.0 + dx, p.1 + dy) }
        self
    }
    pub fn marks(&self) -> Vec<Mark> {
        let (lo, hi) = self.depth.iter().fold((f32::MAX, f32::MIN), |(a, b), d| (a.min(*d), b.max(*d)));
        let near = |d: f32| if hi - lo < 1e-4 { 1.0 } else { (d - lo) / (hi - lo) };
        let p = &self.pts;
        let at = |i: usize, j: usize, f: f32| (p[i].0 + (p[j].0 - p[i].0) * f, p[i].1 + (p[j].1 - p[i].1) * f);
        // The heel of the hand on the little finger's side, which has no point of its own.
        let (base, side) = (at(0, 17, 0.3), (p[17].0 - p[5].0, p[17].1 - p[5].1));
        let heel = (base.0 + 0.3 * side.0, base.1 + 0.3 * side.1);
        let mut items: Vec<(f32, Mark)> = vec![];
        let palm_depth = [0, 1, 5, 9, 13, 17].iter().map(|&i| self.depth[i]).sum::<f32>() / 6.0;
        items.push((palm_depth - 0.02, Mark::Palm(vec![p[0], at(0, 1, 0.6), p[1], p[2], p[5], p[9], p[13], p[17], heel])));
        for (n, chain) in CHAINS.iter().enumerate() {
            let w = self.size * if n == 0 { 0.16 } else if n == 4 { 0.12 } else { 0.145 };
            let d = chain[1..].iter().map(|&i| self.depth[i]).sum::<f32>() / 3.0;
            items.push((d, Mark::Finger(chain.iter().map(|&i| p[i]).collect(), w, near(d))));
        }
        items.sort_by(|a, b| a.0.total_cmp(&b.0));
        items.into_iter().map(|x| x.1).collect()
    }
}
