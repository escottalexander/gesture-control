//! Turns 21 MediaPipe hand landmarks into a named pose.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pose { None, Palm, Fist, Thumb, ThumbDown, /** A fist with the thumb pointing to your left. */ ThumbLeft, Pinch,
    /** All fingertips together on the thumb. Not a gesture: kept apart so it isn't read as a pinch. */ Bunch,
    One, Two, /** Index and little finger up. */ RockOn, /** One finger touching the chin. */ Chin }

impl Pose {
    pub fn label(self) -> &'static str {
        match self {
            Pose::None => "unclear",
            Pose::Palm => "palm",
            Pose::Fist => "fist",
            Pose::Thumb => "thumbs up",
            Pose::ThumbDown => "thumbs down",
            Pose::ThumbLeft => "thumb left",
            Pose::RockOn => "rock on",
            Pose::Chin => "finger on chin",
            Pose::Pinch => "pinch",
            Pose::Bunch => "fingertips together",
            Pose::One => "one finger",
            Pose::Two => "two fingers",
        }
    }
    pub fn is_open(self) -> bool { self == Pose::Palm }
}

pub type Point = (f32, f32);
/// A point of a hand as the tracker gives it: across, down, and how far behind the wrist.
pub type Landmark = (f32, f32, f32);
const WRIST: usize = 0;
const THUMB_IP: usize = 3;
const THUMB_TIP: usize = 4;
const INDEX_MCP: usize = 5;
const INDEX_TIP: usize = 8;
const MIDDLE_MCP: usize = 9;
const PINKY_MCP: usize = 17;
/// (middle joint, tip) for index, middle, ring and little finger.
const FINGERS: [(usize, usize); 4] = [(6, 8), (10, 12), (14, 16), (18, 20)];
/// Pointing, the little finger often drifts partly out of its curl: up to this far, compared with
/// its middle joint, it still counts as curled. Rock on needs it out farther, so the two never overlap.
const LOOSE_LITTLE: f32 = 1.2;

pub const BONES: [(usize, usize); 21] = [
    (0, 1), (1, 2), (2, 3), (3, 4), (0, 5), (5, 6), (6, 7), (7, 8), (5, 9), (9, 10), (10, 11),
    (11, 12), (9, 13), (13, 14), (14, 15), (15, 16), (13, 17), (17, 18), (18, 19), (19, 20), (0, 17),
];

/// Points are in units of image height, mirrored so +x is the user's right. +y is down.
#[derive(Clone, Debug)]
pub struct Hand {
    pub pts: [Point; 21],
    /// How far behind the wrist each point is, in the same units, as the tracker guesses it. All 0 if it isn't known.
    pub depth: [f32; 21],
    pub scale: f32,
    pub pose: Pose,
    pub aspect: f32,
}

/// Where one hand shape ends and another begins. Lengths are in hand sizes; the chin's is in face heights.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Limits {
    /// Thumb and index tips this close are a pinch.
    pub pinch: f32,
    /// A fingertip this near the chin is on it.
    pub chin: f32,
    /// How far the thumb sticks out of the fist.
    pub thumb_up: f32, pub thumb_down: f32, pub thumb_left: f32,
}
impl Default for Limits { fn default() -> Self { Limits { pinch: 0.27, chin: 0.25, thumb_up: 0.35, thumb_down: 0.3, thumb_left: 0.35 } } }

pub fn dist(a: Point, b: Point) -> f32 { (a.0 - b.0).hypot(a.1 - b.1) }

impl Hand {
    /// `landmarks` are normalized 0..1 (depth by the width) and come from an unmirrored camera image.
    /// `before` is this hand's pose a moment ago, so a pose holds on a little more loosely once showing.
    pub fn new(landmarks: &[Landmark; 21], aspect: f32, before: Pose) -> Hand { Hand::with(landmarks, aspect, before, &Limits::default()) }
    pub fn with(landmarks: &[Landmark; 21], aspect: f32, before: Pose, limits: &Limits) -> Hand {
        let pts = landmarks.map(|(x, y, _)| ((1.0 - x) * aspect, y));
        // The larger of palm length and stretched palm width, so tilting the hand matters less.
        let scale = dist(pts[WRIST], pts[MIDDLE_MCP])
            .max(1.3 * dist(pts[INDEX_MCP], pts[PINKY_MCP]))
            .max(1e-6);
        Hand { pose: classify(&pts, scale, before, limits), pts, depth: landmarks.map(|l| l.2 * aspect), scale, aspect }
    }
    /// The same hand by other limits.
    pub fn again(&self, limits: &Limits, before: Pose) -> Hand { Hand { pose: classify(&self.pts, self.scale, before, limits), ..self.clone() } }
    /// Between the tips of thumb and index finger, in hand sizes.
    pub fn pinch_gap(&self) -> f32 { dist(self.pts[THUMB_TIP], self.pts[INDEX_TIP]) / self.scale }
    /// Only the index finger out, seen from any side.
    pub fn pointing_out(&self) -> bool {
        let reach = |i: usize| dist(self.pts[i], self.pts[WRIST]);
        reach(INDEX_TIP) > 1.12 * [12, 16, 20].into_iter().map(reach).fold(0.0, f32::max) && reach(INDEX_TIP) > reach(INDEX_MCP)
    }
    /// How far the thumb sticks out of a fist the way this gesture has it, in hand sizes. `None` if it isn't a fist.
    pub fn thumb_out(&self, g: crate::config::Gesture) -> Option<f32> {
        use crate::config::Gesture as G;
        let p = &self.pts;
        let reach = |i: usize| dist(p[i], p[WRIST]);
        if !FINGERS.iter().all(|&(pip, tip)| reach(tip) < reach(pip)) { return None }
        let of = |f: fn(f32, f32) -> f32, from: f32, x: bool| [5, 9, 13, 17].iter().map(|&i| if x { p[i].0 } else { p[i].1 }).fold(from, f);
        Some(match g {
            G::ThumbsUp => of(f32::min, f32::MAX, false) - p[THUMB_TIP].1,
            G::ThumbsDown => p[THUMB_TIP].1 - of(f32::max, f32::MIN, false).max(p[WRIST].1),
            G::ThumbLeft => of(f32::min, f32::MAX, true) - p[THUMB_TIP].0,
            _ => return None,
        } / self.scale)
    }

    /// Palm base points barely move when the fingers bend, unlike the fingertips.
    /// Fingers pointing up and the palm facing the camera, not tilted over or turned edge-on.
    pub fn upright_and_flat(&self) -> bool {
        let (w, k) = (self.pts[WRIST], self.pts[MIDDLE_MCP]);
        let length = dist(w, k).max(1e-6);
        let width = dist(self.pts[INDEX_MCP], self.pts[PINKY_MCP]);
        let lean = (k.0 - w.0).abs().atan2(w.1 - k.1).to_degrees(); // 0 when pointing straight up
        width / length >= 0.42 && lean <= 35.0
    }
    /// Held up on purpose: flat to the camera, with both the palm and the fingers close to vertical.
    /// A hand on its way to your face leans or turns more than this.
    pub fn raised_straight(&self) -> bool {
        let lean = |a: Point, b: Point| (b.0 - a.0).abs().atan2(a.1 - b.1).to_degrees();
        let (w, k, tip) = (self.pts[WRIST], self.pts[MIDDLE_MCP], self.pts[12]);
        self.upright_and_flat() && lean(w, k) <= 25.0 && lean(k, tip) <= 25.0
    }
    /// Palm towards the floor: fingers pointing sideways, or towards the camera so the palm
    /// looks short and wide. Upright hands stay well inside both limits, even mid-swipe.
    pub fn level(&self) -> bool {
        let (w, k) = (self.pts[WRIST], self.pts[MIDDLE_MCP]);
        let length = dist(w, k).max(1e-6);
        let width = dist(self.pts[INDEX_MCP], self.pts[PINKY_MCP]);
        let lean = (k.0 - w.0).abs().atan2(w.1 - k.1).to_degrees();
        width / length > 1.1 || lean > 60.0
    }
    /// How far the palm leans from straight up, in degrees.
    pub fn lean(&self) -> f32 { let (w, k) = (self.pts[WRIST], self.pts[MIDDLE_MCP]); (k.0 - w.0).abs().atan2(w.1 - k.1).to_degrees() }
    /// Partly out of the picture, or right by its edge.
    pub fn at_edge(&self) -> bool { self.pts.iter().any(|p| p.0 < 0.02 * self.aspect || p.0 > 0.98 * self.aspect || p.1 > 0.96) }
    /// Fingers pointing across the picture, rather than up or at the camera.
    pub fn sideways(&self) -> bool {
        let (w, k) = (self.pts[WRIST], self.pts[MIDDLE_MCP]);
        self.lean() > 60.0 && dist(self.pts[INDEX_MCP], self.pts[PINKY_MCP]) < 1.1 * dist(w, k)
    }
    /// Every finger curled, if not quite as tightly as a fist.
    pub fn nearly_fist(&self) -> bool {
        let reach = |i: usize| dist(self.pts[i], self.pts[WRIST]);
        FINGERS.iter().all(|&(pip, tip)| reach(tip) < 1.06 * reach(pip))
    }
    /// The index finger pointing, the middle and ring fingers curled: how far it leans, in palm
    /// lengths from knuckle to tip, down positive. About 0 is straight at the screen. The little
    /// finger often drifts out a bit, so it only has to be loosely curled. Tilted down, the index
    /// foreshortens towards the wrist, so its tip only has to stay clear of a fist. A finger aimed
    /// straight at the camera is too short to read its lean steadily, so it doesn't count.
    pub fn pointing(&self) -> Option<f32> {
        let reach = |i: usize| dist(self.pts[i], self.pts[WRIST]);
        let curled = [(10, 12, 1.05), (14, 16, 1.05), (18, 20, LOOSE_LITTLE)].iter().all(|&(pip, tip, k)| reach(tip) < k * reach(pip));
        let palm = dist(self.pts[WRIST], self.pts[MIDDLE_MCP]).max(1e-6);
        let showing = dist(self.pts[INDEX_MCP], self.pts[INDEX_TIP]) / palm > 0.4;
        (curled && showing && reach(INDEX_TIP) > 0.8 * reach(6)).then(|| (self.pts[INDEX_TIP].1 - self.pts[INDEX_MCP].1) / palm)
    }
    pub fn center(&self) -> Point {
        let ids = [WRIST, INDEX_MCP, MIDDLE_MCP, PINKY_MCP];
        let sum = ids.iter().fold((0.0, 0.0), |s, &i| (s.0 + self.pts[i].0, s.1 + self.pts[i].1));
        (sum.0 / 4.0, sum.1 / 4.0)
    }
}

fn classify(p: &[Point; 21], scale: f32, before: Pose, limits: &Limits) -> Pose {
    let wrist = p[WRIST];
    let reach = |i: usize| dist(p[i], wrist);
    let extended = FINGERS.map(|(pip, tip)| reach(tip) > 1.12 * reach(pip));
    let curled = FINGERS.map(|(pip, tip)| reach(tip) < reach(pip));

    // Every fingertip gathered on the thumb, held up rather than tucked into the palm. From a pinch it
    // has to be tighter, since clicking brings a finger or two over to the pinch.
    let farthest = FINGERS.iter().map(|&(_, tip)| dist(p[tip], p[THUMB_TIP])).fold(0.0, f32::max) / scale;
    let raised = FINGERS.iter().all(|&(_, tip)| reach(tip) / scale > 0.95);
    let limit = match before { Pose::Bunch => 0.45, Pose::Pinch => 0.22, _ => 0.32 };
    if raised && farthest < limit {
        return Pose::Bunch;
    }
    // In a fist the thumb also sits near the index tip, but that tip is tucked in by the palm.
    // Held a while, the fingers arch over and the pinch comes in nearer the wrist: still a pinch,
    // unless the other fingers have curled right up into a fist.
    let gap = dist(p[THUMB_TIP], p[INDEX_TIP]) / scale;
    let out = reach(INDEX_TIP) / scale;
    let fisted = curled[1..].iter().all(|&c| c);
    let held = before == Pose::Pinch && out > 0.75 && !fisted;
    if gap < (if before == Pose::Pinch { limits.pinch + 0.15 } else { limits.pinch }) && (out > 1.1 || held) {
        return Pose::Pinch;
    }
    if curled.iter().all(|&c| c) {
        let knuckles = [5, 9, 13, 17].iter().map(|&i| p[i].1).fold(f32::MAX, f32::min);
        let lowest = [5, 9, 13, 17].iter().map(|&i| p[i].1).fold(f32::MIN, f32::max);
        if (p[THUMB_TIP].1 - lowest.max(wrist.1)) / scale > limits.thumb_down && p[THUMB_TIP].1 > p[THUMB_IP].1 { return Pose::ThumbDown }
        // Pointing left, level: well past the knuckles that way, and more across than up or down.
        let left = [5, 9, 13, 17].iter().map(|&i| p[i].0).fold(f32::MAX, f32::min);
        let (dx, dy) = (p[THUMB_TIP].0 - p[THUMB_IP].0, p[THUMB_TIP].1 - p[THUMB_IP].1);
        if (left - p[THUMB_TIP].0) / scale > limits.thumb_left && dx < 0.0 && dy.abs() < 0.7 * dx.abs() { return Pose::ThumbLeft }
        let raised = (knuckles - p[THUMB_TIP].1) / scale > limits.thumb_up;
        return if raised && p[THUMB_TIP].1 < p[THUMB_IP].1 { Pose::Thumb } else { Pose::Fist };
    }
    if p[MIDDLE_MCP].1 >= wrist.1 {
        return Pose::None; // upside down
    }
    match extended {
        // Thumb out or tucked alongside: mid-swipe it often looks tucked.
        [true, true, true, true] => Pose::Palm,
        [true, false, false, false] => Pose::One,
        [true, true, false, false] => Pose::Two,
        [true, false, false, true] if reach(20) > LOOSE_LITTLE * reach(18) => Pose::RockOn,
        [true, false, false, true] => Pose::One,
        _ => Pose::None,
    }
}

/// The face, from MediaPipe's 478 points and 52 expression scores. Mirrored like the hands.
#[derive(Clone, Debug)]
pub struct Face {
    pub pts: Vec<Point>,
    /// How strongly each expression shows, 0 to 1. The first is "neutral".
    pub expressions: Vec<f32>,
    pub aspect: f32,
    /// Forehead to chin.
    pub height: f32,
}

const FOREHEAD: usize = 10;
const CHIN: usize = 152;
const NOSE: usize = 1;
const CHEEKS: (usize, usize) = (234, 454);
const EYES: (usize, usize) = (33, 263);
/// Points around the edge of the face, the eyes and the mouth, for drawing.
const OVAL: &[usize] = &[10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377, 152, 148, 176, 149, 150,
    136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109, 10];
// "Right" and "left" are yours, as MediaPipe's expressions name them.
const RIGHT_BROW: &[usize] = &[46, 53, 52, 65, 55, 107, 66, 105, 63, 70, 46];
const LEFT_BROW: &[usize] = &[276, 283, 282, 295, 285, 336, 296, 334, 293, 300, 276];
const RIGHT_EYE: &[usize] = &[33, 246, 161, 160, 159, 158, 157, 173, 133, 155, 154, 153, 145, 144, 163, 7, 33];
const LEFT_EYE: &[usize] = &[263, 466, 388, 387, 386, 385, 384, 398, 362, 382, 381, 380, 374, 373, 390, 249, 263];
const RIGHT_IRIS: &[usize] = &[469, 470, 471, 472, 469];
const LEFT_IRIS: &[usize] = &[474, 475, 476, 477, 474];
const NOSE_LINE: &[usize] = &[168, 6, 197, 195, 5, 4, 2];
const NOSTRILS: &[usize] = &[98, 97, 2, 326, 327];
const OUTER_LIPS: &[usize] = &[61, 185, 40, 39, 37, 0, 267, 269, 270, 409, 291, 375, 321, 405, 314, 17, 84, 181, 91, 146, 61];
const INNER_LIPS: &[usize] = &[78, 191, 80, 81, 82, 13, 312, 311, 310, 415, 308, 324, 318, 402, 317, 14, 87, 178, 88, 95, 78];
/// Outlines of the face and its features, for drawing.
pub const FACE_LINES: [&[usize]; 11] = [OVAL, RIGHT_BROW, LEFT_BROW, RIGHT_EYE, LEFT_EYE, RIGHT_IRIS, LEFT_IRIS, NOSE_LINE, NOSTRILS, OUTER_LIPS, INNER_LIPS];
/// MediaPipe's expressions, by number, that move each outline.
const MOVES: [(&[usize], &[usize]); 9] = [
    (RIGHT_BROW, &[2, 3, 5]), (LEFT_BROW, &[1, 3, 4]),
    (RIGHT_EYE, &[10, 20, 22]), (LEFT_EYE, &[9, 19, 21]),
    (OUTER_LIPS, &[25, 30, 31, 32, 33, 38, 39, 44, 45]), (INNER_LIPS, &[25, 32, 38, 44, 45]),
    (NOSE_LINE, &[50, 51]), (NOSTRILS, &[50, 51]), (OVAL, &[6, 23, 24, 26]),
];
/// An expression this strong counts as showing.
const SHOWING: f32 = 0.45;

impl Face {
    pub fn new(landmarks: &[Point], expressions: Vec<f32>, aspect: f32) -> Option<Face> {
        if landmarks.len() < 468 { return None }
        let pts: Vec<Point> = landmarks.iter().map(|(x, y)| ((1.0 - x) * aspect, *y)).collect();
        let height = dist(pts[FOREHEAD], pts[CHIN]);
        (height > 0.01).then_some(Face { pts, expressions, aspect, height })
    }
    pub fn nose(&self) -> Point { self.pts[NOSE] }
    pub fn head(&self) -> Head {
        let (a, b) = (self.pts[FOREHEAD], self.pts[CHIN]);
        Head { middle: ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), up: ((a.0 - b.0) / self.height, (a.1 - b.1) / self.height), height: self.height }
    }
    /// Each outline, and whether an expression is moving it, so a raised eyebrow or a smile stands out.
    pub fn outlines(&self) -> Vec<(&'static [usize], bool)> {
        let strong = |ids: &[usize]| ids.iter().any(|&i| self.expressions.get(i).is_some_and(|v| *v > SHOWING));
        FACE_LINES.iter().filter(|l| l.iter().all(|&i| i < self.pts.len()))
            .map(|&l| (l, MOVES.iter().any(|(m, ids)| *m == l && strong(ids)))).collect()
    }
    pub fn chin(&self) -> Point { self.pts[CHIN] }
    /// How far the head is turned: 0 is straight at the camera, around 1 is sideways.
    pub fn turn(&self) -> f32 {
        let (a, b) = (self.pts[CHEEKS.0], self.pts[CHEEKS.1]);
        (self.pts[NOSE].0 - (a.0 + b.0) / 2.0) / (dist(a, b) / 2.0).max(1e-4)
    }
    pub fn nod(&self) -> f32 {
        let eyes = (self.pts[EYES.0].1 + self.pts[EYES.1].1) / 2.0;
        (self.pts[NOSE].1 - eyes) / self.height
    }
    pub fn tilt(&self) -> f32 {
        let (mut a, mut b) = (self.pts[EYES.0], self.pts[EYES.1]);
        if a.0 > b.0 { std::mem::swap(&mut a, &mut b) }
        (b.1 - a.1).atan2(b.0 - a.0)
    }
}

/// Where the head is and how it leans, for telling whether a hand rests on it.
#[derive(Clone, Copy, Debug)]
pub struct Head { pub middle: Point, /** From chin to forehead, one long. */ pub up: Point, pub height: f32 }
impl Head {
    /// Some part of the hand is over the head, or within `room` of it, in face heights. It may still be held out
    /// in front of it. The head is rounder at the temples and jaw than the face's outline, and has ears.
    pub fn meets(&self, h: &Hand, room: f32) -> bool {
        h.pts.iter().any(|p| {
            let q = ((p.0 - self.middle.0) / self.height, (p.1 - self.middle.1) / self.height);
            let (along, across) = (q.0 * self.up.0 + q.1 * self.up.1, q.0 * self.up.1 - q.1 * self.up.0);
            (along / (0.5 + room)).abs().powi(3) + (across / (0.4 + room)).abs().powi(3) < 1.0
        })
    }
}

/// Everything seen in one camera frame.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// The hand being followed.
    pub hand: Option<Hand>,
    pub other: Option<Hand>,
    pub face: Option<Face>,
    /// How this person's hand shapes are told apart.
    pub limits: Limits,
    hand_gone: u8,
    face_gone: u8,
}

/// Frames a lost hand keeps its place, so the other one doesn't take over during a blur.
const HAND_PATIENCE: u8 = 6;
/// A hand in front of the face can hide it for a moment.
const FACE_PATIENCE: u8 = 15;

impl Scene {
    pub fn next(&self, hands: &[[Landmark; 21]], face: Option<Face>, aspect: f32) -> Scene {
        let mut found: Vec<Hand> = vec![];
        for l in hands {
            let mut h = Hand::with(l, aspect, Pose::None, &self.limits);
            let before = [&self.hand, &self.other].into_iter().flatten().min_by(|a, b|
                dist(a.center(), h.center()).total_cmp(&dist(b.center(), h.center())));
            if let Some(b) = before.filter(|b| matches!(b.pose, Pose::Pinch | Pose::Bunch) && dist(b.center(), h.center()) < 1.5 * h.scale) {
                h = Hand::with(l, aspect, b.pose, &self.limits);
            }
            // MediaPipe sometimes reports one hand twice.
            if !found.iter().any(|f| dist(f.center(), h.center()) < 0.5 * f.scale) { found.push(h) }
        }
        let mut s = Scene { limits: self.limits, ..Scene::default() };
        match face {
            Some(f) => s.face = Some(f),
            None if self.face_gone < FACE_PATIENCE => (s.face, s.face_gone) = (self.face.clone(), self.face_gone + 1),
            None => {}
        }
        if let Some(f) = &s.face {
            for h in &mut found {
                let was = [&self.hand, &self.other].into_iter().flatten()
                    .any(|b| b.pose == Pose::Chin && dist(b.center(), h.center()) < 1.5 * h.scale);
                if points_at_chin(h, f, was, &self.limits) { h.pose = Pose::Chin }
            }
        }

        // Follow the hand we were already following; otherwise take the biggest, which is the nearest.
        let near = |found: &[Hand], prev: &Hand| found.iter().enumerate()
            .map(|(i, h)| (i, dist(h.center(), prev.center()))).filter(|(_, d)| *d < 1.5 * prev.scale)
            .min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
        let biggest = |found: &[Hand]| (0..found.len()).max_by(|&a, &b| found[a].scale.total_cmp(&found[b].scale));
        let main = match &self.hand {
            Some(prev) => near(&found, prev).or_else(|| match &self.other {
                // Only the other hand is left: wait a little before switching to it.
                Some(o) if near(&found, o).is_some() && found.len() == 1 => None,
                _ => biggest(&found),
            }),
            None if self.hand_gone > 0 && self.hand_gone < HAND_PATIENCE && found.len() == 1
                && self.other.as_ref().is_some_and(|o| near(&found, o).is_some()) => None,
            None => biggest(&found),
        };
        match main {
            Some(i) => {
                s.hand = Some(found.swap_remove(i));
                s.other = found.into_iter().max_by(|a, b| a.scale.total_cmp(&b.scale));
            }
            None => {
                s.other = found.pop();
                if s.other.is_some() { s.hand_gone = self.hand_gone + 1 }
            }
        }
        if s.other.as_ref().is_some_and(|o| o.pose == Pose::Chin)
            && s.hand.as_ref().is_none_or(|h| !matches!(h.pose, Pose::Chin | Pose::Pinch)) {
            std::mem::swap(&mut s.hand, &mut s.other);
        }
        s
    }
    pub fn of_hand(hand: Option<Hand>) -> Scene { Scene { hand, ..Scene::default() } }
}

/// The finger is often foreshortened here, so this is looser than the one-finger pose.
fn points_at_chin(h: &Hand, f: &Face, was: bool, limits: &Limits) -> bool {
    if !matches!(h.pose, Pose::One | Pose::None | Pose::Chin) { return false }
    h.pointing_out() && dist(h.pts[INDEX_TIP], f.chin()) < (if was { limits.chin + 0.15 } else { limits.chin }) * f.height
}
