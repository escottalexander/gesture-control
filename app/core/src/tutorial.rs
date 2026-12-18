//! A walk through the basic gestures: each step shows how, then waits until it sees you do it.
use crate::config::{ClickFinger, Config, Gesture, ScrollWith};
use crate::demo::{self, Basic, Demo};
use crate::recognizer::Event;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step { TurnOn, Cursor, Click, RightClick, Scroll, Gesture(Gesture), TurnOff }

/// The everyday gestures, in the order they're taught.
const GESTURES: [Gesture; 8] = [Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown,
                                Gesture::Chin, Gesture::ThumbsUp, Gesture::ThumbsDown, Gesture::BothPalms];

/// The steps for your setup: anything switched off is left out.
pub fn steps(config: &Config) -> Vec<Step> {
    let c = &config.controls;
    let mut v = vec![Step::TurnOn, Step::Cursor];
    if config.click_finger != ClickFinger::Off { v.push(Step::Click) }
    if c.right_click { v.push(Step::RightClick) }
    if c.scroll_with != ScrollWith::Off { v.push(Step::Scroll) }
    v.extend(GESTURES.iter().filter(|g| !config.is_control(**g) && !config.tweak(**g).off).map(|g| Step::Gesture(*g)));
    if c.curl_off { v.push(Step::TurnOff) }
    v
}

impl Step {
    pub fn title(self, config: &Config) -> String {
        match self {
            Step::TurnOn => "Turn gestures on".into(),
            Step::Cursor => "Move the cursor".into(),
            Step::Click => "Click".into(),
            Step::RightClick => "Right click".into(),
            Step::Scroll => "Scroll".into(),
            Step::Gesture(g) => crate::controller::capital(&config.gesture_name(g)),
            Step::TurnOff => "Turn gestures off".into(),
        }
    }
    /// Gestures are on for every step but the first.
    pub fn starts_awake(self) -> bool { self != Step::TurnOn }
    /// Seeing this means the step is done.
    pub fn done_by(self, e: &Event) -> bool {
        match self {
            Step::TurnOn => *e == Event::Wake,
            Step::Cursor => *e == Event::Grab,
            Step::Click => matches!(e, Event::Click(_)),
            Step::RightClick => *e == Event::RightClick,
            Step::Scroll => matches!(e, Event::Scroll(_) | Event::ScrollBy(_)),
            Step::Gesture(g) => *e == Event::Do(g),
            Step::TurnOff => *e == Event::Sleep,
        }
    }
    /// How to do it. The built-in demonstrations show the usual way; your own setup may differ.
    pub fn demo(self, config: &Config, t: f32) -> Demo {
        let c = &config.controls;
        match self {
            Step::TurnOn => match c.turn_on {
                None => demo::basic(Basic::TurnOn, t),
                Some(g) => demo::gesture(g, config.custom(custom_id(g)).or(config.version_of(g)), t),
            },
            Step::Cursor => match c.cursor {
                None => demo::basic(Basic::Cursor, t),
                Some(g) => demo::gesture(g, config.custom(custom_id(g)).or(config.version_of(g)), t),
            },
            Step::Click => demo::basic(Basic::Click(config.click_finger), t),
            Step::RightClick => demo::basic(Basic::RightClick, t),
            Step::Scroll => demo::basic(Basic::Scroll(c.scroll_with), t),
            Step::Gesture(g) => demo::gesture(g, config.version_of(g), t),
            Step::TurnOff => demo::basic(Basic::TurnOff, t),
        }
    }
}

fn custom_id(g: Gesture) -> u32 { if let Gesture::Custom(id) = g { id } else { u32::MAX } }
