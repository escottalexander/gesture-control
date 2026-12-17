//! Turns a stream of hands into gesture events. Time is passed in, so it is easy to test.
use crate::config::{Gesture, Motion, Timing};
use crate::poses::{Hand, Point, Pose, dist};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event { Wake, Sleep, Pinch, Fist, Do(Gesture), Scroll(f32) }

/// A pose may flicker this long without losing its hold.
const GRACE: f64 = 0.12;
/// Fast swipes blur an open hand, so it may be unreadable for longer.
const BLUR_GRACE: f64 = 0.25;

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
}

pub struct Recognizer {
    pub timing: Timing,
    pub motion: Motion,
    pub awake: bool,
    /// Trials and "Try it" never fall asleep.
    pub keep_awake: bool,
    /// Finger counts that scroll in the current app instead of firing once.
    pub scrolling: Vec<Gesture>,
    recording_since: Option<f64>,
    last_activity: f64,
    t: Track,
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

fn finger_gesture(pose: Pose) -> Option<Gesture> {
    Some(match pose {
        Pose::One => Gesture::One,
        Pose::Two => Gesture::Two,
        Pose::Three => Gesture::Three,
        Pose::Four => Gesture::Four,
        _ => return None,
    })
}

impl Recognizer {
    pub fn new(timing: Timing, motion: Motion) -> Self {
        Recognizer { timing, motion, awake: false, keep_awake: false, scrolling: vec![], recording_since: None,
                     last_activity: 0.0, t: Track::default(), blocked: BTreeMap::new() }
    }

    /// While recording, only pinch and fist count.
    pub fn set_recording(&mut self, on: bool, now: f64) {
        self.recording_since = on.then_some(now);
        self.last_activity = now;
    }

    pub fn stay_awake(&mut self, now: f64) { self.awake = true; self.last_activity = now; }

    pub fn update(&mut self, hand: Option<&Hand>, now: f64) -> Vec<Event> {
        let mut events = vec![];
        match hand {
            // Lowering your hand out of view must never finish a downward swipe.
            None => if self.t.last_hand.is_some_and(|t| now - t > 0.15) { self.t = Track::default() },
            Some(hand) => {
                self.t.last_hand = Some(now);
                self.track_pose(hand.pose, now);
                events.extend(self.held_pose(hand, now));
                if self.awake && self.recording_since.is_none() {
                    events.extend(self.swipe(hand, now));
                    events.extend(self.scroll(hand, now));
                }
            }
        }
        if !events.is_empty() { self.last_activity = now }
        if self.awake && self.recording_since.is_none() && !self.keep_awake
            && now - self.last_activity > self.timing.awake_for {
            self.awake = false;
            events.push(Event::Sleep);
        }
        events
    }

    fn track_pose(&mut self, pose: Pose, now: f64) {
        let t = &mut self.t;
        let current = t.pose.unwrap_or(Pose::None);
        let grace = if pose == Pose::None && current.is_open() { BLUR_GRACE } else { GRACE };
        if t.pose == Some(pose) {
            t.seen = now;
        } else if current == Pose::None || now - t.seen > grace {
            (t.pose, t.since, t.seen, t.fired) = (Some(pose), now, now, false);
        }
    }

    fn held_pose(&mut self, hand: &Hand, now: f64) -> Option<Event> {
        let held = now - self.t.since;
        if self.t.fired || self.t.pose != Some(hand.pose) { return None }
        let tm = &self.timing;
        let event = if let Some(since) = self.recording_since {
            match hand.pose {
                Pose::Pinch if held >= tm.pinch_hold && now - since >= tm.min_recording => Event::Pinch,
                Pose::Fist if held >= tm.fist_hold => Event::Fist,
                _ => return None,
            }
        } else if !self.awake {
            let hold = tm.wake_hold;
            // Check stillness every frame: it needs the recent positions, not just this one.
            if hand.pose == Pose::Palm && self.is_still(hand, now) && held >= hold {
                self.awake = true;
                Event::Wake
            } else { return None }
        } else {
            match hand.pose {
                Pose::Pinch if held >= tm.pinch_hold => Event::Pinch,
                Pose::Fist if held >= tm.fist_hold => Event::Fist,
                Pose::Thumb if held >= tm.thumb_hold => Event::Do(Gesture::ThumbsUp),
                p => match finger_gesture(p) {
                    Some(g) if held >= tm.count_hold && !self.scrolling.contains(&g) => Event::Do(g),
                    _ => return None,
                },
            }
        };
        self.t.fired = true;
        Some(event)
    }

    fn remember(&mut self, hand: &Hand, now: f64) {
        self.t.trail.push_back((now, hand.center()));
        while self.t.trail.front().is_some_and(|s| now - s.0 > self.motion.swipe_window) { self.t.trail.pop_front(); }
    }

    fn is_still(&mut self, hand: &Hand, now: f64) -> bool {
        self.remember(hand, now);
        let spread = |f: fn(&Point) -> f32| {
            let v = self.t.trail.iter().map(|s| f(&s.1));
            v.clone().fold(f32::MIN, f32::max) - v.fold(f32::MAX, f32::min)
        };
        spread(|p| p.0).max(spread(|p| p.1)) < 0.5 * hand.scale
    }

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
            self.t.trail.clear();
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
        self.blocked.insert(opposite(g), now + self.motion.swipe_cooldown); // the hand coming back
        Some(Event::Do(g))
    }

    /// Works like a joystick: hold your hand above where you started to scroll up.
    fn scroll(&mut self, hand: &Hand, now: f64) -> Option<Event> {
        let on = self.t.pose.and_then(finger_gesture).is_some_and(|g| self.scrolling.contains(&g));
        if !on { self.t.scroll_anchor = None; return None }
        if now - self.t.since < self.timing.scroll_hold { return None }
        let y = hand.center().1;
        let offset = (*self.t.scroll_anchor.get_or_insert(y) - y) / hand.scale;
        let past = offset.abs() - self.motion.scroll_deadzone;
        if past <= 0.0 { self.last_activity = now; return None }
        Some(Event::Scroll(past * offset.signum()))
    }
}
