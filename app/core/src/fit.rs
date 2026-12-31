//! Fits the limits to one person: they do each gesture a few times and some everyday movements, and the
//! limits move to where theirs differ. The recordings are hand positions, held only until the result
//! is worked out. What is kept is `Fit`: a few numbers.
use crate::config::{Config, Gesture, ScrollWith};
use crate::controller::{Sound, State, View, capital};
use crate::custom::Snap;
use crate::demo::{self, Basic, Demo};
use crate::poses::{Hand, Limits, Pose, Scene, dist};
use crate::recognizer::{Event, Recognizer, Stroke, pinky_gap};
use crate::turning::{TurnFit, farthest};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One swipe's own limits.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SwipeFit {
    /// Palm lengths it must travel, with the swipe distance slider at its usual place.
    pub distance: f32,
    /// How fast it must get, in palm lengths a second.
    pub speed: f32,
    /// How far the hand may lean from upright, in degrees.
    pub lean: f32,
}

/// What fits you, over the standard limits. Everything left out stays standard.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fit {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub swipes: BTreeMap<Gesture, SwipeFit>,
    /// How large your hand looks, as a share of your face, once it's held out rather than touching your face.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_front: Option<f32>,
    /// How large it looks, as a share of your face, at most, while your chin or cheek rests on it.
    /// 0 never takes a hand for resting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resting: Option<f32>,
    /// How near your little finger comes to the pinch to click, in hand sizes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub touch: Option<f32>,
    /// How far you can comfortably turn your hand to move the cursor on. 0.7 and 0.8 kept how far it tilts, as `turn`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swivel: Option<TurnFit>,
    /// For telling hand shapes apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shapes: Option<Limits>,
}
impl Fit {
    pub fn is_empty(&self) -> bool { *self == Fit::default() }
}

/// Everyday movements to do, so the limits also know what isn't a gesture.
pub const EVERYDAY: [(&str, &str); 5] = [
    ("Scratch your face", "Scratch your cheek or nose, then lower your hand."),
    ("Brush your hair", "Brush your hair back or aside once or twice, or wipe your forehead."),
    ("Reach for a drink", "Reach for a mug or anything beside you, bring it to your mouth and put it back."),
    ("Talk with your hands", "Move your hands as you do when you explain something."),
    ("Rest your chin", "Rest your chin or cheek on your hand the way you do when you read, with a finger out if that's how you do it. Stay like that and move your head a little."),
];
/// Resting on your hand, among the everyday movements.
pub const REST: Ask = Ask::Everyday(4);
/// The usual limit for how large a hand on the face looks, and how far a fitted one may go.
const RESTING: (f32, f32, f32) = (crate::recognizer::ON_FACE, 0.5, 0.66);

/// One thing to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask { Swipe(Gesture), Everyday(usize), Pinch, /** Pinching and turning to both sides. */ Turn, Click, Held(Gesture) }

const SWIPES: [Gesture; 4] = [Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown];
const HELD: [Gesture; 4] = [Gesture::Chin, Gesture::ThumbsUp, Gesture::ThumbsDown, Gesture::ThumbLeft];

/// What there is to do with this setup, swipes first. Anything switched off, or only recognized from
/// your own recording, is left out.
pub fn steps(config: &Config) -> Vec<Ask> {
    let on = |g: &Gesture| { let t = config.tweak(*g); !t.off && !t.only_mine && !config.is_control(*g) };
    let mut v: Vec<Ask> = SWIPES.into_iter().filter(on).map(Ask::Swipe).collect();
    if !v.is_empty() { v.extend((0..EVERYDAY.len()).map(Ask::Everyday).filter(|a| *a != REST)) }
    // A resting hand can look like pointing, pinching or a count, not only like a swipe.
    if !v.is_empty() || config.controls.scroll_with != ScrollWith::Off || config.controls.cursor.is_none() { v.push(REST) }
    if config.controls.cursor.is_none() {
        v.push(Ask::Pinch);
        if config.controls.turn_cursor { v.push(Ask::Turn) }
        if config.click_finger == crate::config::ClickFinger::Touch { v.push(Ask::Click) }
    }
    v.extend(HELD.into_iter().filter(on).map(Ask::Held));
    v
}

impl Ask {
    pub fn title(self) -> String {
        match self {
            Ask::Swipe(g) | Ask::Held(g) => capital(&g.name()),
            Ask::Everyday(i) => EVERYDAY[i].0.into(),
            Ask::Pinch => "Pinch".into(),
            Ask::Turn => "Turn your hand".into(),
            Ask::Click => "Click".into(),
        }
    }
    pub fn how(self) -> &'static str {
        match self {
            Ask::Swipe(Gesture::SwipeLeft | Gesture::SwipeRight) => "Swipe with an open hand, the way that feels natural to you. Do one at each high beep.",
            Ask::Swipe(_) => "Hold your hand level, palm to the floor, and swipe the way that feels natural to you. Do one at each high beep.",
            Ask::Everyday(i) => EVERYDAY[i].1,
            Ask::Pinch => "Pinch thumb and index finger together and keep them there until the next beep.",
            Ask::Turn => "Pinch and hold your hand the way you usually do. Then turn it to the right around an upright pole, like a swivel chair, as far as feels easy, and back, and the same to the left. Keep pinching.",
            Ask::Click => "Pinch, then touch your little finger to the pinch and take it away again.",
            Ask::Held(Gesture::Chin) => "Put one finger on your chin and keep it there until the next beep.",
            Ask::Held(_) => "Hold it, as you would to use it, until the next beep.",
        }
    }
    /// How many good ones are needed.
    pub fn tries(self) -> usize { match self { Ask::Swipe(_) => 3, REST => 2, Ask::Everyday(_) => 1, _ => 2 } }
    pub fn is_gesture(self) -> bool { !matches!(self, Ask::Everyday(_)) }
    /// The longest one go lasts, in seconds. Swipes end sooner, once seen.
    fn seconds(self) -> f64 { match self { Ask::Swipe(_) => 3.0, Ask::Everyday(_) | Ask::Turn => 5.0, Ask::Click => 2.5, _ => 1.4 } }
    pub fn demo(self, config: &Config, t: f32) -> Option<Demo> {
        let mut d = match self {
            Ask::Swipe(g) | Ask::Held(g) => demo::gesture(g, None, t),
            Ask::Everyday(_) => return None,
            Ask::Pinch => demo::basic(Basic::Cursor, t),
            Ask::Turn => demo::basic(Basic::Turn, t),
            Ask::Click => demo::basic(Basic::Click(config.click_finger), t),
        };
        d.caption = self.how().into();
        Some(d)
    }
}

/// One go: what was seen, and which thing it was for.
#[derive(Clone)]
struct Go { ask: Ask, clip: Vec<Snap>, stroke: Stroke }

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase { Ready, Capture, Done }

/// Walks you through it, one thing at a time.
pub struct Fitting {
    config: Config,
    steps: Vec<Ask>,
    step: usize,
    phase: Phase,
    until: Option<f64>,
    ticks: u8,
    first: bool,
    clip: Vec<Snap>,
    goes: Vec<Go>,
    /// Goes in a row that couldn't be used, and what was given up on because of it.
    failed: u32,
    gave_up: Option<Ask>,
    /// What went wrong with the last go, if anything did.
    problem: Option<String>,
    /// When the swipe being recorded had gone its way.
    seen_at: Option<f64>,
    /// Doing one step over: finished after it.
    only: bool,
    probe: Option<Recognizer>,
}

/// A turn to each side has to be at least this large, in degrees, to learn from.
const TURN_LEAST: f32 = 15.0;
/// After this many bad goes in a row, it moves on rather than ask for ever.
const GIVE_UP: u32 = 4;
/// Countdown before the first go at something, and between goes.
const READY: f64 = 2.4;
const AGAIN: f64 = 1.1;

impl Fitting {
    pub fn new(config: &Config) -> Fitting {
        let steps = steps(config);
        let phase = if steps.is_empty() { Phase::Done } else { Phase::Ready };
        Fitting { config: config.clone(), steps, step: 0, phase, until: None, ticks: 0, first: true, clip: vec![], goes: vec![], failed: 0, gave_up: None, problem: None, seen_at: None, only: false, probe: None }
    }
    /// Only this one thing. Everything recorded before stays as it is.
    pub fn just(config: &Config, ask: Ask) -> Fitting {
        let mut f = Fitting::new(config);
        if let Some(i) = f.steps.iter().position(|a| *a == ask) { f.redo(i) }
        f
    }
    pub fn done(&self) -> bool { self.phase == Phase::Done }
    /// The next go is the first at this step, so it's counted down.
    pub fn first(&self) -> bool { self.first }
    pub fn capturing(&self) -> bool { self.phase == Phase::Capture }
    pub fn steps(&self) -> &[Ask] { &self.steps }
    pub fn step(&self) -> usize { self.step }
    pub fn ask(&self) -> Option<Ask> { self.steps.get(self.step).copied().filter(|_| !self.done()) }
    /// Good goes at this step so far.
    pub fn count(&self) -> usize { self.ask().map_or(0, |a| self.goes.iter().filter(|g| g.ask == a).count()) }
    pub fn count_of(&self, a: Ask) -> usize { self.goes.iter().filter(|g| g.ask == a).count() }
    pub fn problem(&self) -> Option<&str> { self.problem.as_deref() }
    /// Something just left as it was, because it couldn't be recorded.
    pub fn gave_up(&self) -> Option<Ask> { self.gave_up }

    fn go_to(&mut self, step: usize) {
        (self.step, self.until, self.ticks, self.first, self.seen_at, self.probe) = (step, None, 0, true, None, None);
        self.clip.clear();
        (self.problem, self.failed, self.gave_up) = (None, 0, None);
        self.phase = if step >= self.steps.len() { Phase::Done } else { Phase::Ready };
    }
    fn next(&mut self) { self.go_to(if self.only { self.steps.len() } else { self.step + 1 }) }
    /// Leaves this one's limits as they are and goes on.
    pub fn skip(&mut self) { if let Some(a) = self.ask() { self.goes.retain(|g| g.ask != a); self.next() } }
    /// Does one step over from the start.
    pub fn redo(&mut self, step: usize) {
        let Some(&a) = self.steps.get(step) else { return };
        self.goes.retain(|g| g.ask != a);
        self.only = true;
        self.go_to(step);
    }
    /// Enough: works out the result from what there is.
    pub fn stop_here(&mut self) {
        if let Some(a) = self.ask() && self.count() < a.tries() { self.goes.retain(|g| g.ask != a) }
        self.go_to(self.steps.len());
    }

    pub fn update(&mut self, scene: &Scene, now: f64) -> Option<Sound> {
        let ask = self.ask()?;
        match self.phase {
            Phase::Done => None,
            Phase::Ready => {
                let length = if self.first { READY } else { AGAIN };
                let until = *self.until.get_or_insert(now + length);
                if self.first && until - now < length - 0.7 * (self.ticks + 1) as f64 && self.ticks < 2 { self.ticks += 1; return Some(Sound::Select) }
                if now < until { return None }
                (self.phase, self.until, self.ticks, self.seen_at) = (Phase::Capture, None, 0, None);
                self.clip.clear();
                self.probe = Some(probe(&self.config));
                Some(Sound::Wake)
            }
            Phase::Capture => {
                let until = *self.until.get_or_insert(now + ask.seconds());
                self.clip.push(Snap { t: now, scene: scene.clone() });
                if let Ask::Swipe(g) = ask && let Some(p) = self.probe.as_mut() {
                    p.update(scene, now);
                    let s = p.stroke_of(g);
                    // It went somewhere and has come to a stop, or gone out of view.
                    if meant(g, &s) && s.distance > 0.7 && s.speed > 3.0 { self.seen_at.get_or_insert(now); }
                    let over = self.seen_at.is_some_and(|t| now - t > 0.7);
                    if now < until && !over { return None }
                } else if now < until { return None }
                let clip = std::mem::take(&mut self.clip);
                (self.until, self.first, self.phase) = (None, false, Phase::Ready);
                match self.look_over(ask, &clip) {
                    Ok(stroke) => {
                        (self.problem, self.failed, self.gave_up) = (None, 0, None);
                        self.goes.push(Go { ask, clip, stroke });
                        if self.count() >= ask.tries() && !self.odd_one_out(ask) { self.next() }
                        Some(Sound::Sent)
                    }
                    Err(e) => {
                        self.failed += 1;
                        if self.failed >= GIVE_UP { self.skip(); self.gave_up = Some(ask) } else { self.problem = Some(e) }
                        Some(Sound::Error)
                    }
                }
            }
        }
    }

    /// Whether a go can be used, and if not, what to do differently.
    fn look_over(&self, ask: Ask, clip: &[Snap]) -> Result<Stroke, String> {
        let seen: Vec<&Hand> = clip.iter().filter_map(|s| s.scene.hand.as_ref()).collect();
        let share = seen.len() as f32 / clip.len().max(1) as f32;
        if clip.len() < 12 { return Err("The camera sent too few pictures. Is something else using it?".into()) }
        match ask {
            Ask::Swipe(g) => {
                if seen.len() < 6 { return Err("I couldn't see your hand. Raise it into the picture first".into()) }
                let (s, at) = main_stroke(&self.config, clip, g);
                let (back, before) = main_stroke(&self.config, clip, opposite(g));
                let (way, other) = (g.name().replace("swipe ", ""), opposite(g).name().replace("swipe ", ""));
                let upright = matches!(g, Gesture::SwipeLeft | Gesture::SwipeRight);
                // The other way first, open and quicker, and this way only to come back. Winding up is with a loose hand.
                let turned = before < at && meant(opposite(g), &back) && back.open > 0.6 && back.distance > 1.0 && back.speed > 1.25 * s.speed;
                if s.distance < 0.7 || turned {
                    if back.distance > 1.0 && back.speed > 4.0 { return Err(format!("That went {other}. This one is {way}")) }
                    if share < 0.5 { return Err("I lost sight of your hand. Keep it inside the picture, and try more light".into()) }
                    return Err(format!("I didn't see a swipe. Move your hand about one and a half hand lengths {way}")) }
                if s.speed < 3.5 { return Err("That was too slow to tell from moving your hand about. Make it quicker".into()) }
                if s.shaped < 0.6 {
                    return Err(if upright { "Your hand was level. For left and right, keep your fingers up" } else { "Your hand was upright. For up and down, hold it level, palm to the floor" }.into())
                }
                if s.open < 0.5 && upright { return Err("Your hand looked closed. Keep it open while you swipe".into()) }
                Ok(s)
            }
            REST => {
                if !clip.iter().any(|s| s.scene.face.is_some()) { return Err("I couldn't see your face. Look at the screen".into()) }
                if on_face(clip).len() * 3 < clip.len() { return Err("I didn't see your hand at your face. Rest your chin or cheek on it, where the camera sees both".into()) }
                Ok(Stroke::default())
            }
            Ask::Everyday(_) => if share < 0.15 { Err("Your hand never came into view. Do it where the camera can see you".into()) } else { Ok(Stroke::default()) },
            Ask::Turn => {
                if share < 0.5 { return Err("I couldn't see your hand for most of that. Keep it inside the picture".into()) }
                let Some(t) = farthest(seen.iter().copied()) else { return Err("Your thumb and index finger came apart. Keep pinching while you turn".into()) };
                if t.inward < TURN_LEAST || t.outward < TURN_LEAST { return Err("I need to see it turn both ways. Hold it still for a moment, then turn it left and right around an upright pole".into()) }
                Ok(Stroke::default())
            }
            Ask::Pinch | Ask::Click | Ask::Held(_) => {
                if share < 0.5 { return Err("I couldn't see your hand for most of that. Keep it inside the picture".into()) }
                if ask == Ask::Held(Gesture::Chin) && !clip.iter().any(|s| s.scene.face.is_some()) { return Err("I couldn't see your face. Look at the screen".into()) }
                let got = measure(ask, clip).is_some_and(|m| reachable(ask, m));
                if got { Ok(Stroke::default()) } else {
                    Err(match ask {
                        Ask::Pinch => "Your thumb and index finger didn't look joined. Turn your hand so the camera sees the pinch",
                        Ask::Click => "Your little finger didn't reach the pinch. Bring it right to your fingertips, once",
                        Ask::Held(Gesture::Chin) => "I didn't see one finger on your chin. Point with only your index finger",
                        _ => "That didn't look like it. Curl your fingers and keep your thumb well out",
                    }.into())
                }
            }
        }
    }

    /// Drops a swipe quite unlike the others, to be done again. Only once, so it can't go on for ever.
    fn odd_one_out(&mut self, ask: Ask) -> bool {
        let Ask::Swipe(_) = ask else { return false };
        if self.problem.is_some() || self.first { return false }
        let mine: Vec<usize> = (0..self.goes.len()).filter(|&i| self.goes[i].ask == ask).collect();
        let size = |i: usize| self.goes[i].stroke.distance * self.goes[i].stroke.speed;
        let mut sorted: Vec<f32> = mine.iter().map(|&i| size(i)).collect();
        sorted.sort_by(f32::total_cmp);
        let usual = sorted[sorted.len() / 2];
        let Some(&odd) = mine.iter().find(|&&i| size(i) < 0.3 * usual) else { return false };
        self.goes.remove(odd);
        self.problem = Some("One was much smaller than the others, so I left it out. One more like the rest".into());
        true
    }

    /// The limits that fit, once done. Never worse on what was recorded than the standard ones.
    pub fn outcome(&self) -> Outcome { outcome(&self.config, &self.goes) }

    pub fn view(&self) -> View {
        let Some(a) = self.ask() else { return View { state: State::Awake, title: "Finished".into(), lines: vec![], message: "See the settings window".into() } };
        let (state, title) = match self.phase {
            Phase::Capture => (State::Recording, format!("{} now", a.title())),
            _ => (State::Busy, a.title()),
        };
        let count = if a.tries() > 1 { format!("{} of {} done", self.count(), a.tries()) } else { a.how().into() };
        View { state, title, lines: vec![], message: self.problem.clone().unwrap_or(count) }
    }
}

fn opposite(g: Gesture) -> Gesture {
    match g { Gesture::SwipeLeft => Gesture::SwipeRight, Gesture::SwipeRight => Gesture::SwipeLeft, Gesture::SwipeUp => Gesture::SwipeDown, _ => Gesture::SwipeUp }
}

/// A recognizer that follows the hand but never swipes, to measure with.
fn probe(config: &Config) -> Recognizer {
    let mut r = Recognizer::new(config.timing.clone(), config.motion.clone());
    r.motion.swipe_distance = 1000.0;
    r.controls = config.controls.clone();
    r.controls.modifier = crate::config::Modifier::Off;
    (r.awake, r.keep_awake, r.pause_when_away) = (true, true, false);
    r
}

/// Raising the hand to get ready also goes up, and lowering it after goes down: neither is the swipe.
fn meant(g: Gesture, s: &Stroke) -> bool {
    let upright = matches!(g, Gesture::SwipeLeft | Gesture::SwipeRight);
    s.shaped >= 0.6 && !s.arriving && (upright || s.sideways <= 0.5) && s.distance < 3.0
}
/// The swipe in a recording: the farthest quick movement that way, if possible with the hand held right.
fn main_stroke(config: &Config, clip: &[Snap], g: Gesture) -> (Stroke, f64) {
    let mut r = probe(config);
    let (mut best, mut at) = (Stroke::default(), 0.0);
    for s in clip {
        r.update(&s.scene, s.t);
        let now = r.stroke_of(g);
        let (is, was) = (meant(g, &now), meant(g, &best));
        if now.speed > 2.0 && (is && !was && now.distance > 0.5 || is == was && now.distance > best.distance) { (best, at) = (now, s.t) }
    }
    (best, at)
}

/// The one number that matters for a held shape: how close the fingers came, or how far the thumb stuck out.
fn measure(ask: Ask, clip: &[Snap]) -> Option<f32> {
    let mut v: Vec<f32> = clip.iter().filter_map(|s| {
        let h = s.scene.hand.as_ref()?;
        match ask {
            Ask::Pinch => Some(h.pinch_gap()),
            Ask::Click => Some(pinky_gap(h)),
            Ask::Held(Gesture::Chin) => { let f = s.scene.face.as_ref()?; h.pointing_out().then(|| dist(h.pts[8], f.chin()) / f.height) }
            Ask::Held(g) => h.thumb_out(g),
            _ => None,
        }
    }).collect();
    if v.len() * 3 < clip.len() { return None }
    v.sort_by(f32::total_cmp);
    // Once, briefly, for a click; for most of the time otherwise.
    Some(match ask {
        Ask::Click => v[v.len() / 12],
        Ask::Held(g) if g != Gesture::Chin => v[v.len() * 3 / 10],
        _ => v[v.len() * 7 / 10],
    })
}
/// How large the hand looks beside the face, for every moment it touches it.
fn on_face(clip: &[Snap]) -> Vec<f32> {
    clip.iter().filter_map(|s| { let (h, f) = (s.scene.hand.as_ref()?, s.scene.face.as_ref()?.head()); f.meets(h, crate::recognizer::ROOM).then(|| h.scale / f.height) }).collect()
}
/// Whether a measurement could be that gesture at all, however loosely.
fn reachable(ask: Ask, m: f32) -> bool {
    match ask {
        Ask::Pinch => m < 0.36 / 1.2,
        Ask::Click => m < 0.42 / 1.15,
        Ask::Held(Gesture::Chin) => m < 0.38 / 1.25,
        Ask::Held(_) => m > 0.2 / 0.7,
        _ => true,
    }
}

/// How the recorded swipes and everyday movements came out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Score { pub swipes: usize, pub caught: usize, pub everyday: usize, /** Everyday movements taken for a swipe. */ pub fooled: usize }

/// What came of it, to look over before it's kept.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub fit: Fit,
    /// The same recordings with the standard limits, and with these.
    pub standard: Score,
    pub fitted: Score,
    /// What was fitted, in words: the limit, the standard one, and yours.
    pub lines: Vec<(String, String, String)>,
}

fn replay(config: &Config, fit: &Fit, clip: &[Snap]) -> Vec<Event> {
    let mut r = Recognizer::new(config.timing.clone(), config.motion.clone());
    (r.awake, r.keep_awake, r.pause_when_away) = (true, true, false);
    (r.controls, r.tweaks, r.fit) = (config.controls.clone(), config.tweaks.clone(), fit.clone());
    clip.iter().flat_map(|s| r.update(&s.scene, s.t)).collect()
}
fn score(config: &Config, fit: &Fit, goes: &[Go]) -> Score {
    let mut s = Score::default();
    for g in goes {
        let did = replay(config, fit, &g.clip);
        match g.ask {
            Ask::Swipe(want) => { s.swipes += 1; s.caught += did.contains(&Event::Do(want)) as usize }
            // A finger on the chin is a gesture of its own, and near enough to this that it may count.
            REST => { s.everyday += 1; s.fooled += did.iter().any(|e| matches!(e, Event::Scroll(_) | Event::Grab | Event::Click(_) | Event::RightClick) || matches!(e, Event::Do(g) if *g != Gesture::Chin)) as usize }
            Ask::Everyday(_) => { s.everyday += 1; s.fooled += did.iter().any(|e| matches!(e, Event::Do(g) if g.is_swipe())) as usize }
            _ => {}
        }
    }
    s
}

fn outcome(config: &Config, goes: &[Go]) -> Outcome {
    let m = &config.motion;
    let mut fit = Fit::default();
    // What each swipe can bear: a bit easier than the weakest one recorded.
    let usual = |g: Gesture| SwipeFit { distance: m.swipe_need(g) / m.distance_scale(), speed: m.swipe_speed, lean: m.swipe_lean };
    let of = |g: Gesture| goes.iter().filter(move |x| x.ask == Ask::Swipe(g)).map(|x| x.stroke);
    let least = |v: &mut dyn Iterator<Item = f32>| v.fold(f32::MAX, f32::min);
    for g in SWIPES {
        if of(g).count() < 2 { continue }
        let u = usual(g);
        let (far, fast) = (least(&mut of(g).map(|s| s.distance)), least(&mut of(g).map(|s| s.speed)));
        let lean = of(g).map(|s| s.lean).fold(0.0, f32::max);
        fit.swipes.insert(g, SwipeFit {
            // Only ever shorter here: longer would make you wait for it. Everyday movements may still call for it below.
            distance: (0.6 * far).clamp(0.7 * u.distance, u.distance),
            speed: (0.6 * fast).clamp(3.5, 9.0),
            lean: (lean + 14.0).clamp(24.0, 45.0),
        });
    }
    // How large the hand looks touching the face, against how large it looks swiping.
    let mut sizes: Vec<f32> = goes.iter().filter(|x| matches!(x.ask, Ask::Swipe(Gesture::SwipeLeft | Gesture::SwipeRight))).map(|x| x.stroke.size).filter(|s| *s > 0.0).collect();
    sizes.sort_by(f32::total_cmp);
    let mut touching: Vec<f32> = goes.iter().filter(|x| matches!(x.ask, Ask::Everyday(0 | 1))).flat_map(|x| x.clip.iter()).filter_map(|s| {
        let (h, f) = (s.scene.hand.as_ref()?, s.scene.face.as_ref()?);
        let c = ((f.pts[10].0 + f.chin().0) / 2.0, (f.pts[10].1 + f.chin().1) / 2.0);
        (dist(h.pts[12], c) < 0.6 * f.height).then_some(h.scale / f.height)
    }).collect();
    touching.sort_by(f32::total_cmp);
    if let Some(&swiping) = sizes.first() {
        let ceiling = 0.97 * swiping;
        let at_face = touching.get(touching.len() * 9 / 10).filter(|_| touching.len() >= 10).map(|t| 1.04 * t);
        fit.in_front = Some(at_face.unwrap_or(m.swipe_in_front).min(ceiling.max(0.45)).clamp(0.4, 0.95));
    }

    // And resting on it: most of what was seen of that has to stay below the limit.
    let mut resting: Vec<f32> = goes.iter().filter(|x| x.ask == REST).flat_map(|x| on_face(&x.clip)).collect();
    resting.sort_by(f32::total_cmp);
    if !resting.is_empty() {
        // Your swipes are held out in front, so never as far as that.
        let ceiling = sizes.first().map_or(RESTING.2, |s| 0.95 * s);
        fit.resting = Some((1.05 * resting[resting.len() * 9 / 10]).min(ceiling).clamp(RESTING.1, RESTING.2));
    }
    let resting = fit.resting;

    let mut best = score(config, &fit, goes);
    // Where everyday movements still pass for swipes, ask for more, as long as every recorded swipe still counts.
    for _ in 0..6 {
        if best.fooled == 0 { break }
        let mut tried: Vec<(Score, Fit)> = vec![];
        for g in SWIPES.into_iter().filter(|g| fit.swipes.contains_key(g)) {
            let (far, fast) = (least(&mut of(g).map(|s| s.distance)), least(&mut of(g).map(|s| s.speed)));
            for (more_distance, more_speed) in [(1.0, 1.15), (1.15, 1.0), (1.15, 1.15)] {
                let mut f = fit.clone();
                let s = f.swipes.get_mut(&g).unwrap();
                s.speed = (s.speed * more_speed).min((0.75 * fast).max(s.speed));
                s.distance = (s.distance * more_distance).min((0.65 * far).max(s.distance)).min(1.5 * usual(g).distance);
                if f != fit { tried.push((score(config, &f, goes), f)) }
            }
        }
        let Some((s, f)) = tried.into_iter().filter(|(s, _)| s.caught >= best.caught).min_by_key(|(s, _)| s.fooled) else { break };
        if s.fooled > best.fooled { break }
        (best, fit) = (s, f);
    }
    // Never worse than standard: neither on swipes nor on the rest.
    let standard = score(config, &Fit::default(), goes);
    if best.caught < standard.caught || best.fooled > standard.fooled {
        // That may be the swipes' doing, or the resting hand's.
        fit = Fit { resting, ..Fit::default() };
        best = score(config, &fit, goes);
        if best.caught < standard.caught || best.fooled > standard.fooled { (fit, best) = (Fit::default(), standard) }
    }

    // Held shapes, only where yours need more room than the standard limits give.
    let normal = Limits::default();
    let mut shapes = normal;
    let all = |ask: Ask| goes.iter().filter(|x| x.ask == ask).filter_map(|x| measure(ask, &x.clip)).collect::<Vec<_>>();
    let widest = |ask: Ask| all(ask).into_iter().reduce(f32::max);
    if let Some(v) = widest(Ask::Pinch) { shapes.pinch = (1.2 * v).clamp(normal.pinch, 0.36) }
    if let Some(v) = widest(Ask::Held(Gesture::Chin)) { shapes.chin = (1.25 * v).clamp(normal.chin, 0.38) }
    for (g, limit) in [(Gesture::ThumbsUp, &mut shapes.thumb_up), (Gesture::ThumbsDown, &mut shapes.thumb_down), (Gesture::ThumbLeft, &mut shapes.thumb_left)] {
        if let Some(v) = all(Ask::Held(g)).into_iter().reduce(f32::min) { *limit = (0.7 * v).clamp(0.2, *limit) }
    }
    if shapes != normal {
        // Looser shapes mustn't show up in your everyday movements either.
        let shows = |l: Limits| goes.iter().filter(|x| matches!(x.ask, Ask::Everyday(_))).flat_map(|x| x.clip.iter())
            .filter(|s| s.scene.hand.as_ref().is_some_and(|h| matches!(h.again(&l, Pose::None).pose, Pose::Pinch | Pose::Thumb | Pose::ThumbDown | Pose::ThumbLeft))).count();
        if shows(shapes) <= shows(normal) + 8 { fit.shapes = Some(shapes) }
    }
    let touch = crate::recognizer::TOUCH;
    if let Some(v) = widest(Ask::Click) && 1.15 * v > touch { fit.touch = Some((1.15 * v).min(0.42)) }

    // Full speed a little before as far as feels easy. The least of the goes, so it's always within reach.
    let turns: Vec<TurnFit> = goes.iter().filter(|x| x.ask == Ask::Turn).filter_map(|x| farthest(x.clip.iter().filter_map(|s| s.scene.hand.as_ref()))).collect();
    if !turns.is_empty() {
        let far = |of: fn(&TurnFit) -> f32| (0.85 * turns.iter().map(of).fold(f32::MAX, f32::min)).clamp(20.0, 50.0).round();
        fit.swivel = Some(TurnFit { inward: far(|t| t.inward), outward: far(|t| t.outward) });
    }

    // Anything not recorded this time stays as it was.
    let did = |a: Ask| goes.iter().any(|x| x.ask == a);
    let was = &config.fit;
    for (g, s) in &was.swipes { if !did(Ask::Swipe(*g)) { fit.swipes.insert(*g, *s); } }
    if !did(Ask::Swipe(Gesture::SwipeLeft)) && !did(Ask::Swipe(Gesture::SwipeRight)) { fit.in_front = was.in_front }
    if !did(Ask::Click) { fit.touch = was.touch }
    if !did(REST) { fit.resting = was.resting }
    if !did(Ask::Turn) { fit.swivel = was.swivel }
    if let Some(old) = was.shapes {
        let mut l = fit.shapes.unwrap_or(normal);
        if !did(Ask::Pinch) { l.pinch = old.pinch }
        if !did(Ask::Held(Gesture::Chin)) { l.chin = old.chin }
        if !did(Ask::Held(Gesture::ThumbsUp)) { l.thumb_up = old.thumb_up }
        if !did(Ask::Held(Gesture::ThumbsDown)) { l.thumb_down = old.thumb_down }
        if !did(Ask::Held(Gesture::ThumbLeft)) { l.thumb_left = old.thumb_left }
        fit.shapes = (l != normal).then_some(l);
    }

    // Short numbers, so the settings file reads well.
    let round = |v: &mut f32| *v = (*v * 100.0).round() / 100.0;
    for s in fit.swipes.values_mut() { round(&mut s.distance); round(&mut s.speed); round(&mut s.lean) }
    if let Some(v) = fit.in_front.as_mut() { round(v) }
    if let Some(v) = fit.touch.as_mut() { round(v) }
    if let Some(v) = fit.resting.as_mut() { round(v) }
    if let Some(l) = fit.shapes.as_mut() { for v in [&mut l.pinch, &mut l.chin, &mut l.thumb_up, &mut l.thumb_down, &mut l.thumb_left] { round(v) } }
    let lines = describe(config, &fit);
    Outcome { fitted: best, standard, lines, fit }
}

/// The fitted limits in words: what, the standard limit, and yours. The same ones are left out.
pub fn describe(config: &Config, fit: &Fit) -> Vec<(String, String, String)> {
    let m = &config.motion;
    let mut v = vec![];
    let mut add = |what: String, a: f32, b: f32, digits: usize, unit: &str| if (a - b).abs() > 0.004 { v.push((what, format!("{a:.digits$}{unit}"), format!("{b:.digits$}{unit}"))) };
    for (g, s) in &fit.swipes {
        let name = capital(&g.name());
        add(format!("{name}: how far"), m.swipe_need(*g) / m.distance_scale(), s.distance, 2, " palms");
        add(format!("{name}: how fast"), m.swipe_speed, s.speed, 1, " palms/s");
        if matches!(g, Gesture::SwipeLeft | Gesture::SwipeRight) { add(format!("{name}: how far it may lean"), m.swipe_lean, s.lean, 0, "\u{b0}") }
    }
    if let Some(x) = fit.in_front { add("Hand held out, compared with your face".into(), 100.0 * m.swipe_in_front, 100.0 * x, 0, "%") }
    if let Some(x) = fit.resting { add("Hand resting on your face, at most this large beside it".into(), 100.0 * RESTING.0, 100.0 * x, 0, "%") }
    let (n, l) = (Limits::default(), fit.shapes.unwrap_or_default());
    add("Pinch: gap between fingertips".into(), n.pinch, l.pinch, 2, " hands");
    if let Some(t) = fit.swivel {
        let n = TurnFit::default();
        add("Turning towards your body: full speed at".into(), n.inward, t.inward, 0, "\u{b0}");
        add("Turning away from your body: full speed at".into(), n.outward, t.outward, 0, "\u{b0}");
    }
    if let Some(t) = fit.touch { add("Click: gap to your little finger".into(), crate::recognizer::TOUCH, t, 2, " hands") }
    add("Finger on chin: how near".into(), n.chin, l.chin, 2, " faces");
    for (what, a, b) in [("Thumbs up", n.thumb_up, l.thumb_up), ("Thumbs down", n.thumb_down, l.thumb_down), ("Thumb left", n.thumb_left, l.thumb_left)] { add(format!("{what}: how far out"), a, b, 2, " hands") }
    v
}
