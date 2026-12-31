//! Made-up people putting the cursor on things, watching where it goes: how long it takes and how often they have to
//! correct, by moving the hand, by turning it, and by both. cargo run --release -p gesture-core --example turning -- [people] [seed]
#[path = "../tests/moves/mod.rs"]
#[allow(dead_code)]
mod moves;
use gesture_core::{config::Config, controller::{Controller, Effect}, poses::Scene};
use moves::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum By { Hand, Turn, Both }
struct Try { seconds: f32, tries: u32, lifts: u32, hit: bool }

/// The app, and a person looking at the cursor.
struct Desk { c: Controller, scene: Scene, live: Live, cursor: (f32, f32), d: Dice }
impl Desk {
    fn step(&mut self) {
        let f = self.live.frame(&mut self.d);
        self.scene = self.scene.next(&f.raw_hands(), f.face(), f.aspect);
        let now = 100.0 + f.t;
        for ev in self.c.rec.update(&self.scene, now) { for e in self.c.on_event(ev, now) { if let Effect::MoveCursor { x, y, .. } = e { self.cursor.0 += x; self.cursor.1 += y } } }
    }
    fn wait(&mut self, seconds: f32) { let end = self.live.t + seconds; while self.live.t < end { self.step() } }
    /// Moves and turns, slow at both ends.
    fn go(&mut self, to: (f32, f32), turn: f32, seconds: f32) {
        self.live.vary(&mut self.d);
        let (t0, at, was) = (self.live.t, self.live.at, self.live.turn);
        loop {
            let f = ((self.live.t - t0) / seconds).min(1.0);
            let e = f * f * f * (10.0 - 15.0 * f + 6.0 * f * f);
            self.live.at = (at.0 + e * (to.0 - at.0), at.1 + e * (to.1 - at.1));
            self.live.turn = was + e * (turn - was);
            self.step();
            if f >= 1.0 { return }
        }
    }
}

fn aim(n: u64, seed: u64, by: By, on: bool, far: f32, wide: f32) -> Option<Try> {
    let mut d = Dice::new(seed + 7919 * n);
    let (p, w) = (Person::any(&mut d), Turner::any(&mut d));
    let mut config = Config::default();
    config.controls.turn_cursor = on;
    let mut c = Controller::new(config);
    c.rec.awake = true;
    let live = Live::new(p, w, &mut d);
    let mut desk = Desk { c, scene: Scene::default(), live, cursor: (0.0, 0.0), d };
    desk.wait(0.6);
    // Points for each palm length and each degree, as they've come to expect. They keep learning.
    let (mut hand, mut turn) = (500.0f32, 45.0f32);
    // Grab the cursor, and get used to it.
    for x in [0.5, -0.5, 0.3, 0.0] { desk.go((x, 0.0), 0.0, 0.4); desk.wait(0.2) }
    let way = if desk.d.chance(0.5) { 1.0 } else { -1.0 };
    let goal = (desk.cursor.0 + way * far, desk.cursor.1 + desk.d.between(-0.2, 0.2) * far);
    let (start, mut tries, mut lifts) = (desk.live.t, 0, 0);
    loop {
        let off = (goal.0 - desk.cursor.0, goal.1 - desk.cursor.1);
        if off.0.hypot(off.1) < 0.5 * wide {
            let t = desk.live.t;
            desk.wait(0.25);
            let hit = (goal.0 - desk.cursor.0).hypot(goal.1 - desk.cursor.1) < 0.5 * wide;
            if hit { return Some(Try { seconds: t - start, tries, lifts, hit }) }
            continue;
        }
        // As far as is comfortable: let go, bring the hand back, and pinch again, like lifting a mouse.
        if desk.live.turn.abs() > 27.0 || desk.live.at.0.abs() > 1.3 || desk.live.at.1.abs() > 1.0 {
            desk.live.open = true;
            desk.go((-0.3 * desk.live.at.0, 0.0), 0.0, 0.35);
            desk.live.open = false;
            desk.wait(0.35);
            lifts += 1;
            continue;
        }
        tries += 1;
        if desk.live.t - start > 10.0 { return Some(Try { seconds: 10.0, tries, lifts, hit: false }) }
        let share = match by { By::Hand => 0.0, By::Turn => 1.0, By::Both => if off.0.abs() > 300.0 { 0.7 } else { 0.0 } };
        let (before, at, was) = (desk.cursor, desk.live.at, desk.live.turn);
        // Nobody is exact: some 6% off, and never finer than about a millimetre or a third of a degree.
        let mut about = |x: f32, least: f32| x + (0.06 * x.abs()).hypot(if x == 0.0 { 0.0 } else { least }) * (desk.d.between(-1.0, 1.0) + desk.d.between(-1.0, 1.0) + desk.d.between(-1.0, 1.0));
        let by_turn = about(share * off.0 / turn, 0.33);
        let (dx, dy) = (about((1.0 - share) * off.0 / hand, 0.01), about(off.1 / hand, 0.01));
        let (dx, dy) = (dx.clamp(-1.5, 1.5), dy.clamp(-1.5, 1.5));
        let seconds = 0.2 + (0.2 * dx.hypot(dy).sqrt()).max(0.045 * by_turn.abs().sqrt());
        desk.go((at.0 + dx, at.1 + dy), (was + by_turn).clamp(-35.0, 35.0), seconds);
        desk.wait(0.17);
        // They notice when it goes further or less far than expected.
        let went = desk.cursor.0 - before.0;
        let learn = |k: &mut f32, by: f32, least: f32| if by.abs() > least { *k *= (went / (*k * by)).clamp(0.6, 1.6).powf(0.5) };
        if share == 1.0 { learn(&mut turn, desk.live.turn - was, 1.5) } else if share == 0.0 { learn(&mut hand, dx, 0.05) }
    }
}

fn main() {
    let arg = |i: usize, d: u64| std::env::args().nth(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (people, seed) = (arg(1, 200), arg(2, 1));
    println!("{:<26}{:>8}{:>9}{:>9}{:>9}{:>8}{:>8}{:>10}", "", "far", "wide", "half in", "90% in", "tries", "lifts", "gave up");
    for (name, by, on) in [("hand, turning off", By::Hand, false), ("hand, turning on", By::Hand, true), ("turning", By::Turn, true), ("both", By::Both, true)] {
        for (far, wide) in [(60.0, 16.0), (300.0, 24.0), (1200.0, 40.0)] {
            let v: Vec<Try> = std::thread::scope(|s| { let hs: Vec<_> = (0..8).map(|k| s.spawn(move || (0..people).filter(|n| n % 8 == k).filter_map(|n| aim(n, seed, by, on, far, wide)).collect::<Vec<_>>())).collect(); hs.into_iter().flat_map(|h| h.join().unwrap()).collect() });
            let mut t: Vec<f32> = v.iter().map(|x| x.seconds).collect();
            t.sort_by(f32::total_cmp);
            let n = v.len() as f32;
            println!("{name:<26}{far:>8.0}{wide:>9.0}{:>7.2} s{:>7.2} s{:>8.1}{:>8.1}{:>9.1}%", t[t.len() / 2], t[t.len() * 9 / 10], v.iter().map(|x| x.tries as f32).sum::<f32>() / n, v.iter().map(|x| x.lifts as f32).sum::<f32>() / n, 100.0 * v.iter().filter(|x| !x.hit).count() as f32 / n);
        }
    }
}
