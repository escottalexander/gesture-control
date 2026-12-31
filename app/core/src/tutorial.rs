//! A walk through the basic gestures: each step shows how, then waits until it sees you do it.
use crate::config::{ClickFinger, Config, Gesture, ScrollWith};
use crate::demo::{self, Basic, Demo};
use crate::practice::Task;
use crate::recognizer::Event;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step { TurnOn, Cursor, Click, RightClick, Scroll, Gesture(Gesture), TurnOff }

/// The everyday gestures, in the order they're taught.
const GESTURES: [Gesture; 10] = [Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown,
                                Gesture::Chin, Gesture::ThumbsUp, Gesture::ThumbsDown, Gesture::ThumbLeft, Gesture::RockOn, Gesture::BothPalms];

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
    /// What to practise on. Pointer steps are finished there, by reaching or clicking things.
    pub fn task(self) -> Task {
        match self {
            Step::TurnOn | Step::TurnOff => Task::Light,
            Step::Cursor => Task::Reach,
            Step::Click => Task::Press,
            Step::RightClick => Task::Menu,
            Step::Scroll => Task::Scroll,
            Step::Gesture(_) => Task::Act,
        }
    }
    /// Finished in the practice area rather than by one gesture being seen.
    pub fn practised(self) -> bool { matches!(self.task(), Task::Reach | Task::Press | Task::Menu | Task::Scroll) }
    /// What just happened, shown once the step is done.
    pub fn complete(self, config: &Config) -> String {
        match self {
            Step::TurnOn => "Gestures are on. Raise your hand like that whenever you want them.".into(),
            Step::Cursor => if config.controls.turn_cursor { "You moved the cursor with your hand. Turning your hand to one side, as if around an upright pole, moves it further that way." } else { "You moved the cursor with your hand." }.into(),
            Step::Click => "You clicked by pinching.".into(),
            Step::RightClick => "You right clicked and opened the file's menu.".into(),
            Step::Scroll => "You scrolled to the bottom of the page.".into(),
            Step::Gesture(g) => {
                let name = crate::controller::capital(&config.gesture_name(g));
                match config.action("", g) {
                    Some(a) if crate::practice::leaves(a) => format!("{name} will {}. Practice only names it, so you stay here.", crate::controller::describe(a)),
                    Some(a) if *a != crate::config::Action::Nothing => format!("{name} did: {}.", crate::controller::describe(a)),
                    _ => format!("{name} was seen. It doesn't do anything yet: pick an action below."),
                }
            }
            Step::TurnOff => "Gestures are off. They stay off until you turn them on again.".into(),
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
            Step::Scroll => matches!(e, Event::Scroll(_)),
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
