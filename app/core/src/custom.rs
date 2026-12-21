//! Gestures you make yourself: recorded by example, then recognized by how close you come to them.
use crate::controller::{Sound, State, View};
use crate::poses::{Face, Hand, Point, Pose, Scene};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Parts { OneHand, TwoHands, Face, HandAndFace }
impl Parts {
    pub const ALL: [Parts; 4] = [Parts::OneHand, Parts::TwoHands, Parts::Face, Parts::HandAndFace];
    pub fn name(self) -> &'static str {
        match self { Parts::OneHand => "One hand", Parts::TwoHands => "Two hands", Parts::Face => "Face",
                     Parts::HandAndFace => "Hand and face" }
    }
    fn need(self) -> &'static str {
        match self { Parts::OneHand => "your hand", Parts::TwoHands => "both hands", Parts::Face => "your face",
                     Parts::HandAndFace => "your hand and face" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind { Hold, Move }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Custom {
    pub id: u32,
    pub name: String,
    pub parts: Parts,
    pub kind: Kind,
    /// Movements: how long it takes.
    pub seconds: f64,
    /// How far from an example still counts.
    pub limit: f32,
    /// One per try. A pose's features, or a movement's path.
    pub samples: Vec<Vec<f32>>,
    /// Your face at rest, for expressions.
    pub rest: Vec<f32>,
    /// The average hand shape during a movement.
    pub shape: Vec<f32>,
    /// Your way of doing a built-in gesture, which it then stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<crate::config::Gesture>,
}

/// Points along a movement's path.
const STEPS: usize = 24;
/// Expressions must change at least this much (of 1) to be usable.
const FACE_CHANGE: f32 = 0.2;

fn shape(h: &Hand) -> Vec<f32> {
    let c = h.center();
    h.pts.iter().flat_map(|p| [(p.0 - c.0) / h.scale, (p.1 - c.1) / h.scale]).collect()
}
fn by_side(s: &Scene) -> Option<(&Hand, &Hand)> {
    let (a, b) = (s.hand.as_ref()?, s.other.as_ref()?);
    Some(if a.center().0 <= b.center().0 { (a, b) } else { (b, a) })
}
fn face_features(f: &Face) -> Vec<f32> {
    f.expressions.iter().skip(1).copied().chain([f.turn(), 3.0 * f.nod(), 2.0 * f.tilt()]).collect()
}
fn near_face(p: Point, f: &Face) -> [f32; 2] { let n = f.nose(); [(p.0 - n.0) / f.height, (p.1 - n.1) / f.height] }

fn features(s: &Scene, parts: Parts) -> Option<Vec<f32>> {
    Some(match parts {
        Parts::OneHand => shape(s.hand.as_ref()?),
        Parts::TwoHands => {
            let (a, b) = by_side(s)?;
            let (p, q, size) = (a.center(), b.center(), (a.scale + b.scale) / 2.0);
            let mut v = shape(a);
            v.extend(shape(b));
            v.extend([(q.0 - p.0) / size, (q.1 - p.1) / size]);
            v
        }
        Parts::Face => face_features(s.face.as_ref()?),
        Parts::HandAndFace => {
            let (h, f) = (s.hand.as_ref()?, s.face.as_ref()?);
            let mut v = shape(h);
            v.extend(near_face(h.center(), f));
            v.extend(near_face(h.pts[8], f));
            v
        }
    })
}

/// Typical distance between matching points, or the weighted distance of where the hands are if that's more.
fn pose_distance(parts: Parts, a: &[f32], b: &[f32]) -> f32 {
    let (points, weight) = match parts { Parts::OneHand => (42, 0.0), Parts::TwoHands => (84, 0.3), _ => (42, 0.8) };
    if a.len() != b.len() || a.len() < points { return f32::MAX }
    let gap = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>();
    // Each hand on its own, so one that matches well can't hide one that doesn't.
    let shapes = a[..points].chunks(42).zip(b[..points].chunks(42)).map(|(a, b)| (gap(a, b) / 21.0).sqrt());
    let places = a[points..].chunks(2).zip(b[points..].chunks(2)).map(|(a, b)| weight * gap(a, b).sqrt());
    shapes.chain(places).fold(0.0, f32::max)
}

fn median(mut v: Vec<f32>) -> f32 { v.sort_by(f32::total_cmp); if v.is_empty() { 0.0 } else { v[v.len() / 2] } }
fn medians(rows: &[Vec<f32>]) -> Vec<f32> {
    (0..rows.first().map_or(0, Vec::len)).map(|i| median(rows.iter().filter_map(|r| r.get(i).copied()).collect())).collect()
}

// ---- movements ----
#[derive(Clone, Debug)]
pub struct Snap { pub t: f64, pub scene: Scene }

fn place(s: &Scene, parts: Parts, size: f32) -> Option<Vec<f32>> {
    Some(match parts {
        Parts::OneHand => { let c = s.hand.as_ref()?.center(); vec![c.0 / size, c.1 / size] }
        Parts::TwoHands => { let (a, b) = by_side(s)?; let (p, q) = (a.center(), b.center());
                             vec![p.0 / size, p.1 / size, q.0 / size, q.1 / size] }
        Parts::Face => { let f = s.face.as_ref()?; vec![f.turn(), 3.0 * f.nod(), 2.0 * f.tilt()] }
        Parts::HandAndFace => near_face(s.hand.as_ref()?.center(), s.face.as_ref()?).to_vec(),
    })
}
fn places(snaps: &[&Snap], parts: Parts) -> Vec<(f64, Vec<f32>)> {
    let size = median(snaps.iter().filter_map(|s| s.scene.hand.as_ref().map(|h| h.scale)).collect()).max(1e-3);
    snaps.iter().filter_map(|s| Some((s.t, place(&s.scene, parts, size)?))).collect()
}
/// The hand often vanishes for a moment, crossing your face especially. Gaps this long are filled
/// in along a straight line; at the very start or end, a little less.
const MISSING: f64 = 0.6;
const MISSING_END: f64 = 0.3;
/// Evenly spaced points along the way, centred on their average. `None` if too much is missing.
fn resample(p: &[(f64, Vec<f32>)], from: f64, to: f64) -> Option<Vec<f32>> {
    let d = p.first()?.1.len();
    if p.len() < 5 || p[0].0 > from + MISSING_END || p.last()?.0 < to - MISSING_END { return None }
    if p.windows(2).any(|w| w[1].0 - w[0].0 > MISSING) { return None }
    let mut out = Vec::with_capacity(STEPS * d);
    let mut i = 0;
    for k in 0..STEPS {
        let t = from + (to - from) * k as f64 / (STEPS - 1) as f64;
        while i + 2 < p.len() && p[i + 1].0 < t { i += 1 }
        let (a, b) = (&p[i], &p[i + 1]);
        let f = ((t - a.0) / (b.0 - a.0).max(1e-6)).clamp(0.0, 1.0) as f32;
        out.extend((0..d).map(|j| a.1[j] + (b.1[j] - a.1[j]) * f));
    }
    for j in 0..d {
        let mean = out.iter().skip(j).step_by(d).sum::<f32>() / STEPS as f32;
        out.iter_mut().skip(j).step_by(d).for_each(|v| *v -= mean);
    }
    Some(out)
}
fn rms(v: impl Iterator<Item = f32>) -> f32 { (v.map(|x| x * x).sum::<f32>() / STEPS as f32).sqrt() }
fn extent(path: &[f32]) -> f32 { rms(path.iter().copied()) }
fn path_distance(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() { return f32::MAX }
    rms(a.iter().zip(b).map(|(x, y)| x - y)) / extent(b).max(1e-4)
}
fn average_shape(snaps: &[&Snap]) -> Vec<f32> {
    let all: Vec<_> = snaps.iter().filter_map(|s| s.scene.hand.as_ref().map(shape)).collect();
    medians(&all)
}
fn smallest(kind_parts: Parts) -> f32 { if kind_parts == Parts::Face { 0.08 } else { 0.3 } }

impl Custom {
    /// Below 1 is a match, and smaller is closer. For held gestures.
    pub fn pose_score(&self, s: &Scene) -> Option<f32> {
        if self.kind != Kind::Hold { return None }
        let now = features(s, self.parts)?;
        if self.parts != Parts::Face {
            let d = self.samples.iter().map(|x| pose_distance(self.parts, &now, x)).min_by(f32::total_cmp)?;
            return Some(d / self.limit);
        }
        // Every part of the face that clearly moved in the examples must be most of the way there.
        let goal = medians(&self.samples);
        if goal.len() != now.len() || self.rest.len() != now.len() { return None }
        let change: Vec<f32> = goal.iter().zip(&self.rest).map(|(g, r)| g - r).collect();
        let most = change.iter().fold(0.0f32, |m, c| m.max(c.abs()));
        if most < FACE_CHANGE { return None }
        let reached = (0..now.len()).filter(|&i| change[i].abs() >= 0.6 * most)
            .map(|i| (now[i] - self.rest[i]) / change[i]).fold(f32::MAX, f32::min);
        Some((1.0 - reached.min(1.0)) / self.limit)
    }

    /// Whether the last moments, ending now, look like this movement.
    pub fn move_score(&self, snaps: &VecDeque<Snap>) -> Option<f32> {
        if self.kind != Kind::Move { return None }
        let now = snaps.back()?.t;
        [0.7, 1.0, 1.4].into_iter().filter_map(|speed| {
            let from = now - self.seconds * speed;
            let window: Vec<&Snap> = snaps.iter().filter(|s| s.t >= from - 0.02).collect();
            let path = resample(&places(&window, self.parts), from, now)?;
            if !self.shape.is_empty() && pose_distance(Parts::OneHand, &average_shape(&window), &self.shape) > 0.4 { return None }
            let d = self.samples.iter().filter(|s| (0.6..1.7).contains(&(extent(&path) / extent(s).max(1e-4))))
                .map(|s| path_distance(&path, s)).min_by(f32::total_cmp)?;
            Some(d / self.limit)
        }).min_by(f32::total_cmp)
    }

    /// How close the present is, whichever kind it is: under 1 counts.
    pub fn score(&self, scene: &Scene, recent: &VecDeque<Snap>) -> Option<f32> {
        match self.kind { Kind::Hold => self.pose_score(scene), Kind::Move => self.move_score(recent) }
    }
}

// ---- recording ----
pub const TRIES: usize = 3;

/// One go at the gesture: what was seen, and what was kept of it.
#[derive(Clone, Debug)]
pub struct Try {
    sample: Vec<f32>,
    duration: f64,
    shape: Option<Vec<f32>>,
    pose: Option<Pose>,
    /// Everything seen during the try, for replaying it, and when each frame was.
    pub clip: Vec<Scene>,
    pub times: Vec<f64>,
    /// The frames of `clip` that make up the gesture; the still parts before and after are cut.
    pub kept: (usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase { Rest, Ready, Capture, Done }

/// Walks you through doing a gesture a few times.
#[derive(Clone)]
pub struct Recorder {
    name: String,
    parts: Parts,
    kind: Kind,
    phase: Phase,
    until: Option<f64>,
    /// Seconds until the next step, for the countdown.
    left: f64,
    ticks: u8,
    snaps: Vec<Snap>,
    tries: Vec<Try>,
    rest: Vec<f32>,
    message: String,
    pub replaces: Option<crate::config::Gesture>,
}

impl Recorder {
    pub fn new(name: &str, parts: Parts, kind: Kind) -> Recorder {
        Recorder { name: name.into(), parts, kind, phase: Phase::Rest, until: None, left: 0.0, ticks: 0, snaps: vec![], tries: vec![],
                   rest: vec![], message: "Look at the screen and relax".into(), replaces: None }
    }
    pub fn done(&self) -> bool { self.phase == Phase::Done }
    pub fn count(&self) -> usize { self.tries.len() }
    pub fn tries(&self) -> &[Try] { &self.tries }
    pub fn name(&self) -> &str { &self.name }
    pub fn parts(&self) -> Parts { self.parts }
    pub fn kind(&self) -> Kind { self.kind }
    /// What the person is being asked to do right now.
    pub fn prompt(&self) -> String { let v = self.view(); format!("{}. {}", v.title, v.message) }
    /// Throws away one try and records another in its place.
    pub fn redo(&mut self, i: usize) {
        if i < self.tries.len() { self.tries.remove(i); }
        (self.phase, self.until, self.ticks) = (Phase::Ready, None, 0);
        self.message = "Once more".into();
    }

    pub fn update(&mut self, scene: &Scene, now: f64) -> Option<Sound> {
        let length = match (self.phase, self.kind) {
            (Phase::Done, _) => return None,
            (Phase::Rest, _) => 3.0,
            (Phase::Ready, _) => 1.8,
            (Phase::Capture, Kind::Hold) => 1.0,
            (Phase::Capture, Kind::Move) => 2.5,
        };
        let until = *self.until.get_or_insert(now + length);
        self.left = until - now;
        if matches!(self.phase, Phase::Rest | Phase::Capture) { self.snaps.push(Snap { t: now, scene: scene.clone() }) }
        // A tick each second of the countdown, so you needn't watch the screen.
        if self.phase == Phase::Ready && self.left < length - 0.6 * (self.ticks + 1) as f64 && self.ticks < 2 {
            self.ticks += 1;
            return Some(Sound::Select);
        }
        if now < until { return None }
        (self.until, self.ticks) = (None, 0);
        let snaps = std::mem::take(&mut self.snaps);
        match self.phase {
            Phase::Rest => {
                let faces: Vec<_> = snaps.iter().filter_map(|s| s.scene.face.as_ref().map(face_features)).collect();
                self.rest = medians(&faces);
                if self.parts == Parts::Face && faces.len() * 2 < snaps.len() {
                    self.message = "I can't see your face. Look at the screen and relax".into();
                    return Some(Sound::Error);
                }
                self.phase = Phase::Ready;
                Some(Sound::Select)
            }
            Phase::Ready => { self.phase = Phase::Capture; Some(Sound::Wake) }
            Phase::Capture => {
                let result = match self.kind { Kind::Hold => self.take_pose(&snaps), Kind::Move => self.take_move(&snaps) };
                self.phase = if self.tries.len() >= TRIES { Phase::Done } else { Phase::Ready };
                match result {
                    Ok(()) => { self.message = format!("{} of {TRIES} done", self.tries.len()); Some(Sound::Sent) }
                    Err(e) => { self.message = format!("{e}. Try that one again"); Some(Sound::Error) }
                }
            }
            Phase::Done => None,
        }
    }

    fn take_pose(&mut self, snaps: &[Snap]) -> Result<(), String> {
        let seen: Vec<_> = snaps.iter().filter_map(|s| features(&s.scene, self.parts)).collect();
        if seen.len() * 2 < snaps.len() || seen.is_empty() { return Err(format!("I couldn't see {}", self.parts.need())) }
        let sample = medians(&seen);
        if self.parts == Parts::Face {
            let most = sample.iter().zip(&self.rest).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            if most < FACE_CHANGE { return Err("Your face barely changed. Make it bigger".into()) }
        }
        let poses: Vec<Pose> = snaps.iter().filter_map(|s| s.scene.hand.as_ref().map(|h| h.pose)).collect();
        let pose = poses.iter().find(|p| poses.iter().filter(|q| q == p).count() * 2 > poses.len()).copied();
        let clip: Vec<Scene> = snaps.iter().map(|s| s.scene.clone()).collect();
        let kept = (0, clip.len().saturating_sub(1));
        let times = snaps.iter().map(|s| s.t).collect();
        self.tries.push(Try { sample, duration: 0.0, shape: None, pose, clip, times, kept });
        Ok(())
    }

    fn take_move(&mut self, snaps: &[Snap]) -> Result<(), String> {
        let all: Vec<&Snap> = snaps.iter().collect();
        let p = places(&all, self.parts);
        if p.len() * 2 < snaps.len() { return Err(format!("I lost sight of {} too often", self.parts.need())) }
        let away = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>().sqrt();
        // Cut off the still parts before and after.
        let far = p.iter().map(|x| away(&x.1, &p[0].1)).fold(0.0, f32::max);
        let first = p.iter().position(|x| away(&x.1, &p[0].1) > 0.12 * far).unwrap_or(0).saturating_sub(1);
        let end = &p[p.len() - 1].1;
        let last = p.iter().rposition(|x| away(&x.1, end) > 0.12 * far).map_or(0, |i| (i + 1).min(p.len() - 1));
        if last <= first || p[last].0 - p[first].0 < 0.25 { return Err("I didn't see a movement".into()) }
        let (from, to) = (p[first].0, p[last].0);
        let path = resample(&p[first..=last], from, to).ok_or("I lost track partway, for over half a second")?;
        if extent(&path) < smallest(self.parts) { return Err("That was too small to tell from fidgeting".into()) }
        let shape = (self.parts != Parts::Face).then(|| {
            let inside: Vec<&Snap> = snaps.iter().filter(|s| s.t >= from && s.t <= to).collect();
            average_shape(&inside)
        });
        let clip: Vec<Scene> = snaps.iter().map(|s| s.scene.clone()).collect();
        let index = |t: f64| snaps.iter().position(|s| s.t >= t).unwrap_or(snaps.len().saturating_sub(1));
        let kept = (index(from), index(to));
        let times = snaps.iter().map(|s| s.t).collect();
        self.tries.push(Try { sample: path, duration: to - from, shape, pose: None, clip, times, kept });
        Ok(())
    }

    /// Keeps only frames `from` to `to` of a try, counted from 0, and learns the gesture from those.
    pub fn trim(&mut self, i: usize, from: usize, to: usize) -> Result<(), String> {
        let (kind, parts) = (self.kind, self.parts);
        let t = self.tries.get_mut(i).ok_or("There's no such try")?;
        if from >= to || to >= t.clip.len() { return Err(format!("Frames must run from 0 to {}, start before end", t.clip.len().saturating_sub(1))) }
        let snaps: Vec<Snap> = (from..=to).map(|k| Snap { t: t.times[k], scene: t.clip[k].clone() }).collect();
        match kind {
            Kind::Hold => {
                let seen: Vec<_> = snaps.iter().filter_map(|s| features(&s.scene, parts)).collect();
                if seen.len() * 2 < snaps.len() || seen.is_empty() { return Err(format!("Too few of those frames show {}", parts.need())) }
                t.sample = medians(&seen);
            }
            Kind::Move => {
                let all: Vec<&Snap> = snaps.iter().collect();
                let (a, b) = (t.times[from], t.times[to]);
                if b - a < 0.25 { return Err("That's too short for a movement".into()) }
                let path = resample(&places(&all, parts), a, b).ok_or("Too much of that part is missing")?;
                if extent(&path) < smallest(parts) { return Err("That part moves too little to tell from fidgeting".into()) }
                t.sample = path;
                t.duration = b - a;
                t.shape = (parts != Parts::Face).then(|| average_shape(&all));
            }
        }
        t.kept = (from, to);
        Ok(())
    }

    /// The finished gesture, with anything worth knowing before you keep it.
    pub fn finish(&self, id: u32, others: &[Custom]) -> Option<(Custom, Vec<String>)> {
        if !self.done() { return None }
        let mut notes = vec![];
        let samples: Vec<Vec<f32>> = self.tries.iter().map(|t| t.sample.clone()).collect();
        let shapes: Vec<Vec<f32>> = self.tries.iter().filter_map(|t| t.shape.clone()).collect();
        let poses: Vec<Pose> = self.tries.iter().filter_map(|t| t.pose).collect();
        let gap = |a: &[f32], b: &[f32]| match self.kind { Kind::Hold => pose_distance(self.parts, a, b), Kind::Move => path_distance(a, b) };
        let (low, high) = match (self.kind, self.parts) { (Kind::Move, _) => (0.28, 0.42), _ => (0.17, 0.28) };
        let limit = if self.kind == Kind::Hold && self.parts == Parts::Face { 0.45 } else {
            // How far each try is from the nearest other one.
            let spread = samples.iter().enumerate().map(|(i, a)| samples.iter().enumerate().filter(|(j, _)| *j != i)
                .map(|(_, b)| gap(a, b)).fold(f32::MAX, f32::min)).fold(0.0, f32::max);
            if spread > high { notes.push("Your tries were quite different from each other, so it may be missed sometimes. Redo the odd one out.".into()) }
            (1.5 * spread).clamp(low, high)
        };
        let mut seconds: Vec<f64> = self.tries.iter().map(|t| t.duration).collect();
        seconds.sort_by(f64::total_cmp);
        let round = |v: &[f32]| v.iter().map(|x| (x * 1000.0).round() / 1000.0).collect::<Vec<f32>>();
        let c = Custom {
            id, name: self.name.clone(), parts: self.parts, kind: self.kind, seconds: seconds.get(seconds.len() / 2).copied().unwrap_or(0.0),
            limit, samples: samples.iter().map(|s| round(s)).collect(),
            rest: if self.parts == Parts::Face { round(&self.rest) } else { vec![] }, shape: round(&medians(&shapes)),
            replaces: self.replaces,
        };
        if let Some(p) = poses.iter().find(|p| **p != Pose::None && poses.iter().filter(|q| q == p).count() * 2 > TRIES)
            && self.parts != Parts::Face && self.replaces.is_none_or(|g| g.name() != p.label()) {
            notes.push(format!("This looks like \"{}\". Where both are set, yours is used.", p.label()));
        }
        if self.kind == Kind::Move && self.parts != Parts::Face && c.shape.len() == 42 {
            let open = [8, 12, 16, 20].iter().all(|&i| c.shape[2 * i].hypot(c.shape[2 * i + 1]) > 0.8);
            if open && self.replaces.is_none_or(|g| !g.is_swipe()) { notes.push("An open hand can also set off swipes. One finger or a fist would be safer.".into()) }
        }
        for o in others.iter().filter(|o| o.parts == self.parts && o.kind == self.kind 
            && !(self.replaces.is_some() && o.replaces == self.replaces)) {
            let close = match (self.kind, self.parts) {
                (Kind::Hold, Parts::Face) => {
                    let way = |c: &Custom| { let g = medians(&c.samples); g.iter().zip(&c.rest).map(|(a, b)| a - b).collect::<Vec<f32>>() };
                    let (a, b) = (way(&c), way(o));
                    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
                    dot(&a, &b) / (dot(&a, &a) * dot(&b, &b)).sqrt().max(1e-6) > 0.8
                }
                _ => c.samples.iter().any(|a| o.samples.iter().any(|b| gap(a, b) < limit.max(o.limit))),
            };
            if close { notes.push(format!("It's very close to \"{}\", so the two may get mixed up.", o.name)) }
        }
        Some((c, notes))
    }

    pub fn view(&self) -> View {
        let (state, title) = match (self.phase, self.kind) {
            (Phase::Rest, _) => (State::Asleep, "Relax"),
            (Phase::Ready, _) => (State::Busy, ["Get ready: 3", "Get ready: 2", "Get ready: 1"][(self.ticks as usize).min(2)]),
            (Phase::Capture, Kind::Hold) => (State::Recording, "Hold it"),
            (Phase::Capture, Kind::Move) => (State::Recording, "Do it now"),
            (Phase::Done, _) => (State::Awake, "Finished"),
        };
        View { state, title: title.into(), lines: vec![],
               message: if self.phase == Phase::Done { "Give it a look in the settings window".into() } else { self.message.clone() } }
    }
}
