//! Holding the cursor with made-up hands: how often ordinary movement passes for turning the hand, and how well
//! turning it works. cargo run --release -p gesture-core --example turning -- [people] [seed]
#[path = "../tests/moves/mod.rs"]
#[allow(dead_code)]
mod moves;
use gesture_core::{config::Config, controller::Controller, poses::Scene, recognizer::Event};
use moves::*;

/// How often it clicked.
fn clicks(h: &Held, config: &Config) -> usize {
    let mut c = Controller::new(config.clone());
    c.rec.awake = true;
    let mut scene = Scene::default();
    h.frames.iter().map(|f| { scene = scene.next(&f.raw_hands(), f.face(), f.aspect); c.rec.update(&scene, 100.0 + f.t).iter().filter(|e| matches!(e, Event::Click(_))).count() }).sum()
}

/// Every `Turn` and `Move` sideways, in screen points, and when.
fn play(h: &Held, config: &Config) -> Vec<(f32, bool, f32)> {
    let mut c = Controller::new(config.clone());
    c.rec.awake = true;
    let (mut scene, mut out) = (Scene::default(), vec![]);
    for f in &h.frames {
        scene = scene.next(&f.raw_hands(), f.face(), f.aspect);
        for e in c.rec.update(&scene, 100.0 + f.t) {
            match e {
                Event::Turn(v) => out.push((f.t as f32, true, v * config.motion.turn_speed)),
                Event::Move(x, y) => out.push((f.t as f32, false, x * config.motion.cursor_speed * (x.hypot(y) / 0.06).clamp(0.5, 2.5))),
                _ => {}
            }
        }
    }
    out
}

fn main() {
    let arg = |i: usize, d: u64| std::env::args().nth(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (people, seed) = (arg(1, 200), arg(2, 1));
    let config = Config::default();
    let who = |n: u64, k: usize| { let mut d = Dice::new(seed + 1000 * n + k as u64); (Person::any(&mut d), Turner::any(&mut d), d) };
    println!("{:<18}{:>10}{:>14}{:>16}", "Ordinary", "people", "times a min", "points a min");
    for (k, kind) in ORDINARY.into_iter().enumerate() {
        let (mut some, mut times, mut points, mut minutes) = (0, 0, 0.0, 0.0);
        for n in 0..people {
            let (p, w, mut d) = who(n, k);
            let h = cursor(p, w, kind, &mut d);
            let v: Vec<_> = play(&h, &config).into_iter().filter(|e| e.1).collect();
            some += !v.is_empty() as usize;
            times += v.iter().enumerate().filter(|(i, e)| *i == 0 || e.0 - v[i - 1].0 > 0.3).count();
            points += v.iter().map(|e| e.2.abs()).sum::<f32>();
            minutes += (h.frames.last().unwrap().t as f32 - h.from) / 60.0;
        }
        println!("{kind:<18}{:>9.1}%{:>14.2}{:>16.0}", 100.0 * some as f32 / people as f32, times as f32 / minutes, points / minutes);
    }
    // Ordinary pointing has to come out just as before.
    let before = { let mut c = config.clone(); c.controls.turn_cursor = false; c };
    let (mut same, mut clean, mut clicked) = (0, 0, (0, 0));
    for (k, kind) in ORDINARY.into_iter().enumerate() { for n in 0..people {
        let (p, w, mut d) = who(n, k);
        let h = cursor(p, w, kind, &mut d);
        let (a, b) = (play(&h, &config), play(&h, &before));
        clicked = (clicked.0 + clicks(&h, &config), clicked.1 + clicks(&h, &before));
        if !a.iter().any(|e| e.1) { clean += 1; same += (a == b) as usize }
    } }
    println!("Without a turn, the cursor went exactly as with turning off in {same} of {clean} recordings. Clicks: {} with it, {} without.", clicked.0, clicked.1);
    println!("\n{:<18}{:>8}{:>10}{:>10}{:>12}{:>14}{:>14}{:>12}{:>12}{:>10}{:>8}", "Meant", "missed", "half by", "95% by", "points/s", "stops: half", "95%", "wrong way", "slip: half", "95%", "clicks");
    for (k, kind) in TURNS.into_iter().enumerate() {
        let mut clicked = 0;
        let (mut missed, mut wrong, mut late, mut rate, mut over, mut slip) = (0, 0, vec![], vec![], vec![], vec![]);
        for n in 0..people {
            let (p, w, mut d) = who(n, k + 10);
            let h = cursor(p, w, kind, &mut d);
            let all = play(&h, &config);
            clicked += clicks(&h, &config);
            let (from, back, level, way) = h.turns[0];
            // What the hand itself moved the cursor by, there and back.
            slip.push(all.iter().filter(|e| !e.1 && e.0 >= from && e.0 < level + 0.5).map(|e| e.2).sum::<f32>().abs());
            let v: Vec<_> = all.into_iter().filter(|e| e.1).collect();
            let mine: Vec<_> = v.iter().filter(|e| e.0 >= from && e.2 * way > 0.0).collect();
            wrong += v.iter().any(|e| e.2 * way < 0.0) as usize;
            let Some(first) = mine.first() else { missed += 1; continue };
            late.push(first.0 - from);
            rate.push(mine.iter().filter(|e| e.0 > first.0 + 0.3 && e.0 < back).map(|e| e.2.abs() * 30.0).fold(0.0, f32::max));
            // How long it still goes once the hand turns back.
            over.push(mine.iter().map(|e| e.0 - back).fold(0.0, f32::max));
        }
        for v in [&mut late, &mut rate, &mut over, &mut slip] { v.sort_by(f32::total_cmp) }
        let at = |v: &Vec<f32>, q: f32| v.get(((v.len() as f32 - 1.0) * q) as usize).copied().unwrap_or(0.0);
        println!("{kind:<18}{:>7.1}%{:>8.2} s{:>8.2} s{:>12.0}{:>12.2} s{:>12.2} s{:>11.1}%{:>12.0}{:>10.0}{:>8}", 100.0 * missed as f32 / people as f32, at(&late, 0.5), at(&late, 0.95), at(&rate, 0.5), at(&over, 0.5), at(&over, 0.95), 100.0 * wrong as f32 / people as f32, at(&slip, 0.5), at(&slip, 0.95), clicked);
    }
}
