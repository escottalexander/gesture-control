//! Turns a stream of camera frames into gesture events. Time is passed in, so it is easy to test.
use crate::config::{ClickFinger, Gesture, Motion, Timing};
use crate::custom::{Custom, Kind, Snap};
use crate::poses::{Hand, Point, Pose, Scene, dist};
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
    Scroll(f32),
    /// A pinch took hold of the cursor, moved it (in palm lengths), and let go.
    Grab,
    Move(f32, f32),
    Release,
    /// A quick pinch. 2 is a double click.
    Click(u8),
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
const CLICK_WITHIN: f64 = 0.45;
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
    trail: VecDeque<(f64, Point)>,
    still_since: Option<f64>,
    settled: bool,
    pending_vertical: Option<Gesture>,
    scroll_anchor: Option<f32>,
    last_hand: Option<f64>,
    /// A fist seen while the finger was just on the chin: when it began and where.
    chin_fist: Option<(f64, Point)>,
}

enum Two { Deciding { hands: (Point, Point) }, Drag, Zoom { gap: f32 }, Ignored }

/// A finger flicked while pinching: bent and straightened, or the other way round.
struct Flick { usual: f32, since: Option<f64>, most: f32, frames: u8 }

struct Pinching { flick: Option<Flick>, since: f64, seen: f64, at: Point, /** Palm length when it began. */ size: f32, smooth: Smooth, moved: bool, used: bool, two: Option<Two>, two_seen: f64 }

/// Steadies slow movement and keeps up with fast movement (the "one euro" filter).
struct Smooth { at: Point, speed: Point, t: f64 }
impl Smooth {
    fn new(at: Point, t: f64) -> Self { Smooth { at, speed: (0.0, 0.0), t } }
    /// Positions are in palm lengths.
    fn next(&mut self, p: Point, t: f64) -> Point {
        let dt = (t - self.t).max(1e-3) as f32;
        self.t = t;
        let alpha = |cutoff: f32| { let r = std::f32::consts::TAU * cutoff * dt; r / (r + 1.0) };
        let step = |at: &mut f32, speed: &mut f32, p: f32| {
            *speed += alpha(1.0) * ((p - *at) / dt - *speed);
            *at += alpha(1.2 + 1.5 * speed.abs()) * (p - *at);
        };
        step(&mut self.at.0, &mut self.speed.0, p.0);
        step(&mut self.at.1, &mut self.speed.1, p.1);
        self.at
    }
}

#[derive(Default)]
struct Held { gesture: Option<Gesture>, since: f64, seen: f64, fired: bool }

pub struct Recognizer {
    pub timing: Timing,
    pub motion: Motion,
    pub awake: bool,
    /// Trials and "Try it" never fall asleep.
    pub keep_awake: bool,
    /// Finger counts that scroll in the current app instead of firing once.
    pub scrolling: Vec<Gesture>,
    /// Your own gestures that do something in the current app.
    pub customs: Vec<Custom>,
    /// Gestures that start and finish dictation, so they still work during it.
    pub toggles: Vec<Gesture>,
    pub pause_when_away: bool,
    pub click_finger: ClickFinger,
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
}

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
    let (knuckle, tip) = match f { ClickFinger::Off => return None, ClickFinger::Middle => (9, 12), ClickFinger::Ring => (13, 16), ClickFinger::Little => (17, 20) };
    Some(dist(h.pts[tip], h.pts[0]) / dist(h.pts[knuckle], h.pts[0]).max(1e-4))
}

fn pose_gesture(pose: Pose) -> Option<Gesture> {
    Some(match pose {
        Pose::One => Gesture::One,
        Pose::Two => Gesture::Two,
        Pose::Three => Gesture::Three,
        Pose::Four => Gesture::Four,
        Pose::Thumb => Gesture::ThumbsUp,
        Pose::ThumbDown => Gesture::ThumbsDown,
        Pose::Chin => Gesture::Chin,
        _ => return None,
    })
}

impl Held {
    /// Fires once the gesture has been there for `hold`, and again when it has gone.
    fn update(&mut self, now_seen: Option<Gesture>, hold: f64, now: f64, events: &mut Vec<Event>) {
        if now_seen.is_some() && now_seen == self.gesture {
            self.seen = now;
        } else if self.gesture.is_none() || now - self.seen > 0.25 {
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
        Recognizer { timing, motion, awake: false, keep_awake: false, scrolling: vec![], customs: vec![], toggles: vec![],
                     pause_when_away: true, click_finger: ClickFinger::Ring, paused: false, recording: false, can_discard: false, t: Track::default(),
                     palm_ready: None, pinch: None, last_click: None, own: Held::default(), both: Held::default(),
                     recent: VecDeque::new(), last_turn: 0.0, away_since: None, blocked: BTreeMap::new() }
    }

    /// While dictating, only the end of the gesture, a fist, and start/finish gestures count.
    pub fn set_recording(&mut self, on: bool) { self.recording = on }

    /// Forget everything in progress. Anything being held is the caller's to let go of.
    pub fn reset(&mut self) {
        (self.t, self.pinch, self.palm_ready, self.paused, self.away_since) = (Track::default(), None, None, false, None);
        (self.own, self.both) = (Held::default(), Held::default());
        self.recent.clear();
    }

    pub fn update(&mut self, scene: &Scene, now: f64) -> Vec<Event> {
        let mut events = vec![];
        self.notice_away(scene, now);
        let empty = Scene::default();
        let scene = if self.paused { &empty } else { scene };

        self.recent.push_back(Snap { t: now, scene: scene.clone() });
        while self.recent.front().is_some_and(|s| now - s.t > 3.6) { self.recent.pop_front(); }

        // Your own gestures come first: while one is showing, the built-in ones are quiet.
        let busy = !self.awake || self.pinch.is_some();
        let own = if busy { None } else { self.own_pose(scene) };
        self.own.update(own, self.timing.count_hold, now, &mut events);
        if !busy && !self.recording && let Some(g) = self.own_movement() { events.push(Event::Do(g)); self.recent.clear() }
        let open = |h: &Option<Hand>| h.as_ref().is_some_and(|h| h.pose.is_open());
        let both_open = open(&scene.hand) && open(&scene.other);
        let both = (!busy && !self.recording && own.is_none() && both_open).then_some(Gesture::BothPalms);
        self.both.update(both, self.timing.count_hold, now, &mut events);
        let quiet = own.is_some() || (both_open && self.awake);

        match &scene.hand {
            None => {
                let patience = if self.t.pose == Some(Pose::Chin) { 0.8 } else { 0.25 };
                // Lowering your hand out of view must never finish a downward swipe.
                if self.t.last_hand.is_none_or(|t| now - t > patience) || self.paused {
                    self.end_pose(&mut events);
                    self.t = Track::default();
                    self.let_go(None, &mut events);
                } else if self.t.last_hand.is_some_and(|t| now - t > 0.15) {
                    self.t.trail.clear();
                    (self.t.pending_vertical, self.t.settled, self.t.still_since) = (None, false, None);
                }
            }
            Some(hand) => {
                self.t.last_hand = Some(now);
                self.track_pose(hand, now, &mut events);
                events.extend(self.held_pose(hand, quiet, now));
                if self.awake && !self.recording {
                    self.cursor(hand, scene.other.as_ref(), now, &mut events);
                    if self.pinch.is_none() && !quiet {
                        events.extend(self.swipe(hand, now));
                        events.extend(self.scroll(hand, now));
                    }
                }
            }
        }
        events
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

    // ---- your own ----
    fn own_pose(&self, scene: &Scene) -> Option<Gesture> {
        self.customs.iter().filter(|c| !self.recording || self.toggles.contains(&Gesture::Custom(c.id)) || self.own.gesture == Some(Gesture::Custom(c.id)))
            .filter_map(|c| {
                // A little more forgiving once it has started, so it doesn't flicker.
                let limit = if self.own.gesture == Some(Gesture::Custom(c.id)) { 1.25 } else { 1.0 };
                c.pose_score(scene).filter(|s| *s < limit).map(|s| (s, Gesture::Custom(c.id)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }
    fn own_movement(&self) -> Option<Gesture> {
        self.customs.iter().filter(|c| c.kind == Kind::Move)
            .filter_map(|c| c.move_score(&self.recent).filter(|s| *s < 1.0).map(|s| (s, Gesture::Custom(c.id))))
            .min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }

    // ---- held poses ----
    fn end_pose(&mut self, events: &mut Vec<Event>) {
        if self.t.fired && let Some(g) = self.t.pose.and_then(pose_gesture)
            && !self.scrolling.contains(&g) { events.push(Event::End(g)) }
        self.t.fired = false;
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
            if !matches!(pose, Pose::Palm | Pose::Four | Pose::Fist | Pose::None) { self.palm_ready = None }
            (self.t.pose, self.t.since, self.t.seen, self.t.fired) = (Some(pose), now, now, discarded);
            self.t.chin_fist = None;
        }
    }

    fn held_pose(&mut self, hand: &Hand, quiet: bool, now: f64) -> Option<Event> {
        if self.t.pose != Some(hand.pose) { return None }
        if matches!(hand.pose, Pose::Palm | Pose::Fist) { self.remember(hand, now) }
        let held = now - self.t.since;
        let watched = self.t.trail.front().map_or(0.0, |s| now - s.0);
        if hand.pose == Pose::Palm && self.is_still(hand) && held >= 0.3 && watched >= 0.25 { self.palm_ready = Some((now, hand.center())) }
        if self.t.fired { return None }
        let tm = &self.timing;
        let event = if self.recording {
            let toggle = pose_gesture(hand.pose).filter(|g| self.toggles.contains(g));
            match hand.pose {
                Pose::Fist if held >= DISCARD_HOLD && self.is_still(hand) => Event::Fist,
                Pose::Thumb | Pose::ThumbDown if toggle.is_some() && held >= tm.thumb_hold => Event::Do(toggle?),
                _ if toggle.is_some() && held >= tm.count_hold => Event::Do(toggle?),
                _ => return None,
            }
        } else if !self.awake {
            // Check stillness every frame: it needs the recent positions, not just this one.
            if hand.pose == Pose::Palm && self.is_still(hand) && held >= tm.wake_hold {
                self.awake = true;
                self.palm_ready = None;
                Event::Wake
            } else { return None }
        } else {
            match hand.pose {
                Pose::Fist if held >= tm.fist_hold => {
                    let curled = self.palm_ready.take().is_some_and(|(t, at)|
                        self.t.since - t < CURL_WINDOW && dist(at, hand.center()) < 1.2 * hand.scale);
                    if curled {
                        self.awake = self.keep_awake;
                        Event::Sleep
                    } else if self.can_discard { Event::Fist } else { self.t.fired = true; return None }
                }
                Pose::Chin if held >= tm.chin_hold => Event::Do(Gesture::Chin),
                _ if quiet => return None,
                Pose::Thumb | Pose::ThumbDown if held >= tm.thumb_hold => Event::Do(pose_gesture(hand.pose)?),
                Pose::One | Pose::Two | Pose::Three | Pose::Four => {
                    let g = pose_gesture(hand.pose)?;
                    if held < tm.count_hold || self.scrolling.contains(&g) { return None }
                    Event::Do(g)
                }
                _ => return None,
            }
        };
        self.t.fired = true;
        Some(event)
    }

    fn remember(&mut self, hand: &Hand, now: f64) {
        if self.t.trail.back().is_some_and(|s| s.0 == now) { return }
        self.t.trail.push_back((now, hand.center()));
        while self.t.trail.front().is_some_and(|s| now - s.0 > self.motion.swipe_window) { self.t.trail.pop_front(); }
    }

    fn is_still(&self, hand: &Hand) -> bool {
        let spread = |f: fn(&Point) -> f32| {
            let v = self.t.trail.iter().map(|s| f(&s.1));
            v.clone().fold(f32::MIN, f32::max) - v.fold(f32::MAX, f32::min)
        };
        spread(|p| p.0).max(spread(|p| p.1)) < 0.5 * hand.scale
    }

    // ---- the cursor ----
    fn cursor(&mut self, hand: &Hand, other: Option<&Hand>, now: f64, events: &mut Vec<Event>) {
        if self.t.pose != Some(Pose::Pinch) { self.let_go(Some((hand.pose, now)), events); return }
        if hand.pose != Pose::Pinch { return } // opening up: hold still until we're sure
        let at = hand.center();
        // One size for the whole pinch: the measured size wobbles, which would shake the cursor.
        let size = self.pinch.as_ref().map_or(hand.scale, |p| p.size);
        let in_palms = (at.0 / size, at.1 / size);
        if self.pinch.is_none() {
            if now - self.t.since < self.timing.pinch_hold { return }
            self.pinch = Some(Pinching { flick: None, since: self.t.since, seen: now, at, size, smooth: Smooth::new(in_palms, now), moved: false,
                                         used: false, two: None, two_seen: now });
        }
        let Some(p) = self.pinch.as_mut() else { return };
        p.seen = now;

        // The second hand: pulling apart zooms, moving together drags.
        match other.filter(|o| o.pose == Pose::Pinch) {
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
                    Some(Two::Drag) => None,
                };
                if let Some((a, b)) = start {
                    let first = dist(a, b);
                    if (gap - first).abs() > 0.5 * size { p.two = Some(Two::Zoom { gap: first }) }
                    else if dist(a, at) > 0.5 * size && dist(b, o.center()) > 0.3 * size {
                        events.push(Event::DragStart);
                        p.two = Some(Two::Drag);
                        p.moved = true;
                        p.smooth = Smooth::new(in_palms, now);
                    }
                    return;
                }
            }
            None if p.two.is_some() && now - p.two_seen > GRACE => {
                if matches!(p.two, Some(Two::Drag)) { events.push(Event::DragEnd) }
                // After zooming, the first hand shouldn't suddenly move the cursor.
                let after_drag = matches!(p.two, Some(Two::Drag));
                p.two = if after_drag { None } else { Some(Two::Ignored) };
                p.smooth = Smooth::new(in_palms, now);
                return;
            }
            None if p.two.is_some() && !matches!(p.two, Some(Two::Drag)) => return,
            None => {}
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
                        (p.at, p.smooth) = (at, Smooth::new(in_palms, now));
                    }
                }
            }
            let waiting = f.since.is_some();
            if clicked { p.used = true; let e = self.click(now); events.push(e); return }
            if waiting { return }
        }
        if !p.moved {
            if dist(p.at, at) < CURSOR_START * hand.scale { return }
            p.moved = true;
            p.smooth = Smooth::new(in_palms, now); // start from here, so the cursor doesn't jump
            events.push(Event::Grab);
            return;
        }
        let before = p.smooth.at;
        let after = p.smooth.next(in_palms, now);
        let (dx, dy) = (after.0 - before.0, after.1 - before.1);
        if dx.hypot(dy) > 1e-4 { events.push(Event::Move(dx, dy)) }
    }

    fn let_go(&mut self, next: Option<(Pose, f64)>, events: &mut Vec<Event>) {
        let Some(p) = self.pinch.take() else { return };
        if matches!(p.two, Some(Two::Drag)) { events.push(Event::DragEnd) }
        if p.moved { events.push(Event::Release) }
        // Curling into a fist passes through something like a pinch, so that isn't a click.
        let Some((pose, now)) = next else { return };
        if !p.moved && !p.used && p.seen - p.since < CLICK_WITHIN && pose != Pose::Fist {
            let e = self.click(now);
            events.push(e);
        }
    }
    fn click(&mut self, now: f64) -> Event {
        let double = self.last_click.is_some_and(|t| now - t < 0.9);
        self.last_click = (!double).then_some(now);
        Event::Click(if double { 2 } else { 1 })
    }

    // ---- swipes and scrolling ----
    /// Palm lengths per second over the last tenth of a second or so.
    fn speed(&self, hand: &Hand, now: f64) -> f32 {
        let first = self.t.trail.iter().find(|s| now - s.0 <= 0.12);
        match (first, self.t.trail.back()) {
            (Some(a), Some(b)) if b.0 > a.0 => dist(a.1, b.1) / hand.scale / (b.0 - a.0) as f32,
            _ => 0.0,
        }
    }

    fn swipe(&mut self, hand: &Hand, now: f64) -> Option<Event> {
        if !self.t.pose.is_some_and(Pose::is_open) {
            if self.t.pose != Some(Pose::Fist) { self.t.trail.clear() }
            (self.t.still_since, self.t.settled, self.t.pending_vertical) = (None, false, None);
            return None;
        }
        self.remember(hand, now);
        let slow = self.speed(hand, now) < 1.2;
        self.t.still_since = slow.then(|| self.t.still_since.unwrap_or(now));
        let rested = self.t.still_since.is_some_and(|s| now - s >= 0.12);

        // Up and down wait until the hand stops while still in view, because dropping your arm
        // looks exactly like a downward swipe until the hand leaves the frame.
        if let Some(g) = self.t.pending_vertical {
            if !rested { return None }
            self.t.pending_vertical = None;
            if hand.pts[0].1 > 1.0 || hand.center().1 > 0.95 {
                self.t.trail.clear();
                return None;
            }
            return self.emit_swipe(g, now);
        }
        if !self.t.settled {
            self.t.settled = rested;
            if !rested { return None }
        }
        let (x0, y0) = self.t.trail.front()?.1;
        let (x, y) = hand.center();
        let (dx, dy) = ((x - x0) / hand.scale, (y - y0) / hand.scale);
        let need = self.motion.swipe_distance;
        if dx.abs() >= need && dx.abs() > 1.6 * dy.abs() {
            return self.emit_swipe(if dx > 0.0 { Gesture::SwipeRight } else { Gesture::SwipeLeft }, now);
        }
        if dy.abs() >= need && dy.abs() > 1.6 * dx.abs() {
            let g = if dy > 0.0 { Gesture::SwipeDown } else { Gesture::SwipeUp };
            if !self.is_blocked(g, now) { self.t.pending_vertical = Some(g) }
        }
        None
    }

    fn is_blocked(&self, g: Gesture, now: f64) -> bool { self.blocked.get(&g).is_some_and(|t| now < *t) }

    fn emit_swipe(&mut self, g: Gesture, now: f64) -> Option<Event> {
        if self.is_blocked(g, now) { return None }
        self.t.trail.clear();
        (self.t.settled, self.t.still_since) = (false, None);
        self.palm_ready = None;
        self.blocked.insert(opposite(g), now + self.motion.swipe_cooldown); // the hand coming back
        Some(Event::Do(g))
    }

    /// Works like a joystick: hold your hand above where you started to scroll up.
    fn scroll(&mut self, hand: &Hand, now: f64) -> Option<Event> {
        let on = self.t.pose.and_then(pose_gesture).is_some_and(|g| self.scrolling.contains(&g));
        if !on { self.t.scroll_anchor = None; return None }
        if now - self.t.since < self.timing.scroll_hold { return None }
        let y = hand.center().1;
        let offset = (*self.t.scroll_anchor.get_or_insert(y) - y) / hand.scale;
        let past = offset.abs() - self.motion.scroll_deadzone;
        if past <= 0.0 { return None }
        Some(Event::Scroll(past * offset.signum()))
    }
}
