//! Turns 21 MediaPipe hand landmarks into a named pose.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pose { None, Palm, Fist, Thumb, Pinch, One, Two, Three, Four }

impl Pose {
    pub fn label(self) -> &'static str {
        match self {
            Pose::None => "unclear",
            Pose::Palm => "palm",
            Pose::Fist => "fist",
            Pose::Thumb => "thumbs up",
            Pose::Pinch => "pinch",
            Pose::One => "one finger",
            Pose::Two => "two fingers",
            Pose::Three => "three fingers",
            Pose::Four => "four fingers",
        }
    }
    /// The thumb often looks tucked in mid-swipe, so four fingers counts as an open hand too.
    pub fn is_open(self) -> bool { matches!(self, Pose::Palm | Pose::Four) }
}

pub type Point = (f32, f32);
const WRIST: usize = 0;
const THUMB_IP: usize = 3;
const THUMB_TIP: usize = 4;
const INDEX_MCP: usize = 5;
const INDEX_TIP: usize = 8;
const MIDDLE_MCP: usize = 9;
const PINKY_MCP: usize = 17;
/// (middle joint, tip) for index, middle, ring and little finger.
const FINGERS: [(usize, usize); 4] = [(6, 8), (10, 12), (14, 16), (18, 20)];

pub const BONES: [(usize, usize); 21] = [
    (0, 1), (1, 2), (2, 3), (3, 4), (0, 5), (5, 6), (6, 7), (7, 8), (5, 9), (9, 10), (10, 11),
    (11, 12), (9, 13), (13, 14), (14, 15), (15, 16), (13, 17), (17, 18), (18, 19), (19, 20), (0, 17),
];

/// Points are in units of image height, mirrored so +x is the user's right. +y is down.
#[derive(Clone, Debug)]
pub struct Hand {
    pub pts: [Point; 21],
    pub scale: f32,
    pub pose: Pose,
    pub aspect: f32,
}

pub fn dist(a: Point, b: Point) -> f32 { (a.0 - b.0).hypot(a.1 - b.1) }

impl Hand {
    /// `landmarks` are normalized 0..1 and come from an unmirrored camera image.
    pub fn new(landmarks: &[Point; 21], aspect: f32, was_pinching: bool) -> Hand {
        let pts = landmarks.map(|(x, y)| ((1.0 - x) * aspect, y));
        // The larger of palm length and stretched palm width, so tilting the hand matters less.
        let scale = dist(pts[WRIST], pts[MIDDLE_MCP])
            .max(1.3 * dist(pts[INDEX_MCP], pts[PINKY_MCP]))
            .max(1e-6);
        Hand { pose: classify(&pts, scale, was_pinching), pts, scale, aspect }
    }

    /// Palm base points barely move when the fingers bend, unlike the fingertips.
    pub fn center(&self) -> Point {
        let ids = [WRIST, INDEX_MCP, MIDDLE_MCP, PINKY_MCP];
        let sum = ids.iter().fold((0.0, 0.0), |s, &i| (s.0 + self.pts[i].0, s.1 + self.pts[i].1));
        (sum.0 / 4.0, sum.1 / 4.0)
    }
}

fn classify(p: &[Point; 21], scale: f32, was_pinching: bool) -> Pose {
    let wrist = p[WRIST];
    let reach = |i: usize| dist(p[i], wrist);
    let extended = FINGERS.map(|(pip, tip)| reach(tip) > 1.12 * reach(pip));
    let curled = FINGERS.map(|(pip, tip)| reach(tip) < reach(pip));

    // In a fist the thumb also sits near the index tip, but that tip is tucked in by the palm.
    let gap = dist(p[THUMB_TIP], p[INDEX_TIP]) / scale;
    if gap < (if was_pinching { 0.42 } else { 0.27 }) && reach(INDEX_TIP) / scale > 1.1 {
        return Pose::Pinch;
    }
    if curled.iter().all(|&c| c) {
        let knuckles = [5, 9, 13, 17].iter().map(|&i| p[i].1).fold(f32::MAX, f32::min);
        let raised = (knuckles - p[THUMB_TIP].1) / scale > 0.35;
        return if raised && p[THUMB_TIP].1 < p[THUMB_IP].1 { Pose::Thumb } else { Pose::Fist };
    }
    if p[MIDDLE_MCP].1 >= wrist.1 {
        return Pose::None; // upside down
    }
    match extended {
        [true, true, true, true] => {
            if dist(p[THUMB_TIP], p[INDEX_MCP]) / scale > 0.55 { Pose::Palm } else { Pose::Four }
        }
        [true, false, false, false] => Pose::One,
        [true, true, false, false] => Pose::Two,
        [true, true, true, false] => Pose::Three,
        _ => Pose::None,
    }
}

/// Follow the hand we were already following; otherwise take the biggest, which is the nearest.
pub fn choose_hand(hands: &[[Point; 21]], aspect: f32, previous: Option<&Hand>) -> Option<Hand> {
    let pinching = previous.is_some_and(|h| h.pose == Pose::Pinch);
    let mut hands: Vec<Hand> = hands.iter().map(|l| Hand::new(l, aspect, pinching)).collect();
    if let Some(prev) = previous {
        let away = |h: &Hand| dist(h.center(), prev.center());
        hands.sort_by(|a, b| away(a).total_cmp(&away(b)));
        if hands.first().is_some_and(|h| away(h) < 1.5 * prev.scale) {
            return Some(hands.swap_remove(0));
        }
    }
    hands.into_iter().max_by(|a, b| a.scale.total_cmp(&b.scale))
}
