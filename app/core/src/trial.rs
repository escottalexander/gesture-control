//! Guided tests: how often each gesture works, how long it takes, and how often it misfires.
use crate::config::Gesture;
use crate::controller::{Sound, State, View, capital};
use crate::recognizer::Event;
use std::{collections::BTreeMap, io::Write, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Method { Fingers, Swipes, EachGesture }
impl Method {
    pub const ALL: [Method; 3] = [Method::Fingers, Method::Swipes, Method::EachGesture];
    pub fn name(self) -> &'static str {
        match self { Method::Fingers => "Pick by fingers", Method::Swipes => "Pick by swiping",
                     Method::EachGesture => "Each gesture" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Want { Pick { start: usize, target: usize }, Event(Event), ScrollUp, ScrollDown }

#[derive(Clone, Debug)]
struct Try { method: Method, prompt: String, want: Want }

#[derive(Clone, Debug, PartialEq)]
pub struct Row { pub label: String, pub method: String, pub prompt: String, pub got: String, pub hit: bool, pub seconds: f64 }

/// Small repeatable generator, so this doesn't need a whole random-number package.
pub struct Rng(pub u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn event_name(e: Event) -> String {
    match e {
        Event::Do(g) => g.name().into(),
        Event::Scroll(v) => if v > 0.0 { "scroll up".into() } else { "scroll down".into() },
        Event::Click(_) => "quick pinch".into(), Event::Fist => "fist".into(),
        Event::Wake => "palm".into(), Event::Sleep => "palm then fist".into(),
        Event::Grab | Event::Move(..) | Event::Release => "cursor".into(),
        Event::DragStart | Event::DragEnd => "drag".into(), Event::Zoom(_) => "zoom".into(),
        Event::End(g) => format!("end of {}", g.name()),
    }
}

fn build(method: Method, n: usize, rng: &mut Rng) -> Vec<Try> {
    if method != Method::EachGesture {
        let how = if method == Method::Fingers { "fingers" } else { "swipes" };
        let mut start = 1;
        return (0..n).map(|_| {
            let target = [1, 2, 3, 4].into_iter().filter(|t| *t != start).nth(rng.below(3)).unwrap();
            let t = Try { method, prompt: format!("Pick {target} with {how}, then touch your chin"), want: Want::Pick { start, target } };
            start = target;
            t
        }).collect();
    }
    let go = |g| Want::Event(Event::Do(g));
    let all = [("Swipe left", go(Gesture::SwipeLeft)), ("Swipe right", go(Gesture::SwipeRight)),
               ("Swipe up, then hold still", go(Gesture::SwipeUp)), ("Swipe down, then hold still", go(Gesture::SwipeDown)),
               ("Two fingers: scroll up", Want::ScrollUp), ("Two fingers: scroll down", Want::ScrollDown),
               ("Hold up one finger", go(Gesture::One)), ("Hold up three fingers", go(Gesture::Three)),
               ("Thumbs up and hold", go(Gesture::ThumbsUp)), ("Thumbs down and hold", go(Gesture::ThumbsDown)),
               ("Finger on your chin", go(Gesture::Chin)), ("Quick pinch", Want::Event(Event::Click(1))), ("Pinch, then flick your ring finger", Want::Event(Event::Click(1))),
               ("Pinch and move", Want::Event(Event::Grab)), ("Both palms", go(Gesture::BothPalms)),
               ("Open palm, then curl into a fist", Want::Event(Event::Sleep))];
    let mut out = vec![];
    while out.len() < n {
        // Shuffle whole rounds, so every gesture comes up about equally often.
        let mut round = all.to_vec();
        for i in (1..round.len()).rev() { round.swap(i, rng.below(i + 1)) }
        out.extend(round.into_iter().map(|(p, want)| Try { method, prompt: p.into(), want }));
    }
    out.truncate(n);
    out
}

const REST: f64 = 1.5;
const TIMEOUT: f64 = 12.0;

pub struct Trial {
    label: String,
    tries: Vec<Try>,
    index: usize,
    started: Option<f64>,
    rest_until: Option<f64>,
    picked: usize,
    message: String,
    pub rows: Vec<Row>,
    pub done: bool,
}

impl Trial {
    pub fn new(label: &str, methods: &[Method], each: usize, mut rng: Rng) -> Trial {
        let tries = methods.iter().flat_map(|m| build(*m, each, &mut rng)).collect();
        Trial { label: label.into(), tries, index: 0, started: None, rest_until: None, picked: 1,
                message: "Get your hand in view".into(), rows: vec![], done: false }
    }
    /// Which finger counts should scroll right now.
    pub fn scrolling(&self) -> Vec<Gesture> {
        match self.tries.get(self.index) { Some(t) if t.method == Method::EachGesture => vec![Gesture::Two], _ => vec![] }
    }
    pub fn tick(&mut self, now: f64) -> Option<Sound> {
        if self.done { return None }
        let rest = *self.rest_until.get_or_insert(now + 4.0);
        match self.started {
            Some(start) if now - start > TIMEOUT => Some(self.finish("nothing".into(), false, now)),
            None if now >= rest => {
                let Some(t) = self.tries.get(self.index) else {
                    self.done = true;
                    self.message = format!("{} of {} worked", self.rows.iter().filter(|r| r.hit).count(), self.rows.len());
                    return Some(Sound::Ready);
                };
                if let Want::Pick { start, .. } = t.want { self.picked = start }
                self.started = Some(now);
                self.message = format!("{} of {}", self.index + 1, self.tries.len());
                Some(Sound::Select)
            }
            _ => None,
        }
    }
    pub fn on_event(&mut self, e: Event, now: f64) -> Option<Sound> {
        if self.started.is_none() || matches!(e, Event::Wake | Event::End(_) | Event::Move(..) | Event::Release | Event::DragStart | Event::DragEnd) { return None }
        let t = self.tries[self.index].clone();
        let hit = match t.want {
            Want::Pick { target, .. } => {
                let count = [Gesture::One, Gesture::Two, Gesture::Three, Gesture::Four];
                match e {
                    Event::Do(Gesture::Chin) => return Some(self.finish(format!("session {}", self.picked), self.picked == target, now)),
                    Event::Do(Gesture::SwipeRight) if t.method == Method::Swipes => self.picked = self.picked % 4 + 1,
                    Event::Do(Gesture::SwipeLeft) if t.method == Method::Swipes => self.picked = (self.picked + 2) % 4 + 1,
                    Event::Do(g) if t.method == Method::Fingers =>
                        if let Some(i) = count.iter().position(|c| *c == g) { self.picked = i + 1 },
                    _ => {}
                }
                return None;
            }
            Want::Event(Event::Click(_)) => matches!(e, Event::Click(_)),
            Want::Event(w) => w == e,
            Want::ScrollUp => matches!(e, Event::Scroll(v) if v > 0.0),
            Want::ScrollDown => matches!(e, Event::Scroll(v) if v < 0.0),
        };
        Some(self.finish(event_name(e), hit, now))
    }
    fn finish(&mut self, got: String, hit: bool, now: f64) -> Sound {
        let t = &self.tries[self.index];
        self.message = if hit { "Got it".into() } else { format!("Missed: saw {got}") };
        self.rows.push(Row { label: self.label.clone(), method: t.method.name().into(), prompt: t.prompt.clone(), got, hit,
                             seconds: now - self.started.unwrap_or(now) });
        self.index += 1;
        (self.started, self.rest_until) = (None, Some(now + REST));
        if hit { Sound::Sent } else { Sound::Error }
    }
    pub fn view(&self) -> View {
        let current = self.started.and_then(|_| self.tries.get(self.index));
        let lines = match current.map(|t| t.want) {
            Some(Want::Pick { .. }) => (1..=4).map(|n| (format!("Session {n}"), n == self.picked)).collect(),
            _ => vec![],
        };
        let title = current.map_or(if self.done { "Finished" } else { "Relax" }.into(), |t| t.prompt.clone());
        View { state: if current.is_some() { State::Awake } else { State::Asleep }, title, lines, transcript: None,
               message: self.message.clone() }
    }
}

/// Do anything except gesture. Everything it recognizes is a mistake.
pub struct IdleTest { label: String, seconds: f64, start: Option<f64>, left: f64, seen: BTreeMap<String, usize>, pub done: bool }

impl IdleTest {
    pub fn new(label: &str, seconds: f64) -> Self {
        IdleTest { label: label.into(), seconds, start: None, left: seconds, seen: BTreeMap::new(), done: false }
    }
    fn total(&self) -> usize { self.seen.values().sum() }
    /// Returns the result once, when time is up.
    pub fn tick(&mut self, now: f64) -> Option<Row> {
        if self.done { return None }
        self.left = (self.seconds - (now - *self.start.get_or_insert(now))).max(0.0);
        if self.left > 0.0 { return None }
        self.done = true;
        let what = self.seen.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", ");
        let got = if what.is_empty() { "None".into() } else { format!("{} ({what})", self.total()) };
        Some(Row { label: self.label.clone(), method: ACCIDENTS.into(), prompt: format!("{:.0} min", self.seconds / 60.0), got,
                   hit: self.seen.is_empty(), seconds: self.seconds })
    }
    pub fn on_event(&mut self, e: Event) {
        if !matches!(e, Event::Wake | Event::End(_) | Event::Move(..) | Event::Release | Event::DragEnd | Event::Scroll(_)) {
            *self.seen.entry(event_name(e)).or_default() += 1;
        }
    }
    pub fn view(&self) -> View {
        View { state: State::Asleep, title: if self.done { "Finished" } else { "Just walk normally" }.into(), lines: vec![],
               transcript: None, message: format!("{:.0}s left, {} accidental so far", self.left, self.total()) }
    }
}
const ACCIDENTS: &str = "Accidental gestures";

// ---- results file: tab-separated, one try per line ----
pub fn save(rows: &[Row], time: &str, path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)? }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    for r in rows {
        let clean = |s: &str| s.replace(['\t', '\n'], " ");
        writeln!(f, "{time}\t{}\t{}\t{}\t{}\t{}\t{:.2}", clean(&r.label), r.method, r.prompt, r.got, r.hit as u8, r.seconds)?;
    }
    Ok(())
}

pub fn load(path: &Path) -> Vec<Row> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| {
        let c: Vec<&str> = l.split('\t').collect();
        let [_, label, method, prompt, got, hit, seconds] = c[..] else { return None };
        Some(Row { label: label.into(), method: method.into(), prompt: prompt.into(), got: got.into(),
                   hit: hit == "1", seconds: seconds.parse().ok()? })
    }).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Summary { pub method: String, pub label: String, pub result: String, pub time: String, pub misses: Vec<String> }

pub fn summarize(rows: &[Row]) -> Vec<Summary> {
    let mut groups: BTreeMap<(&str, &str), Vec<&Row>> = BTreeMap::new();
    for r in rows { groups.entry((&r.method, &r.label)).or_default().push(r) }
    groups.into_iter().map(|((method, label), rows)| {
        if method == ACCIDENTS || method == "False wake-ups" {
            let last = rows.last().unwrap();
            return Summary { method: method.into(), label: label.into(), result: last.got.clone(), time: last.prompt.clone(), misses: vec![] };
        }
        let mut times: Vec<f64> = rows.iter().filter(|r| r.hit).map(|r| r.seconds).collect();
        times.sort_by(f64::total_cmp);
        let hits = times.len();
        let median = (hits > 0).then(|| (times[hits / 2] + times[(hits - 1) / 2]) / 2.0);
        let mut missed: BTreeMap<String, usize> = BTreeMap::new();
        for r in rows.iter().filter(|r| !r.hit) { *missed.entry(format!("{}: saw {}", capital(&r.prompt), r.got)).or_default() += 1 }
        let mut missed: Vec<_> = missed.into_iter().collect();
        missed.sort_by_key(|m| std::cmp::Reverse(m.1));
        Summary { method: method.into(), label: label.into(),
                  result: format!("{hits} of {} ({:.0}%)", rows.len(), 100.0 * hits as f64 / rows.len() as f64),
                  time: median.map_or("-".into(), |m| format!("{m:.1}s")),
                  misses: missed.into_iter().take(3).map(|(m, n)| if n > 1 { format!("{m} ({n} times)") } else { m }).collect() }
    }).collect()
}
