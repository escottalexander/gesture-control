//! Plays made-up swipes and everyday movements through the recognizer and counts what it gets wrong.
//! cargo run --release -p gesture-core --example measure [-- how-many seed]
#[path = "../tests/moves/mod.rs"]
mod moves;
use gesture_core::config::{Config, Gesture};
use gesture_core::controller::Controller;
use gesture_core::poses::Scene;
use gesture_core::recognizer::Event;
use std::collections::BTreeMap;

/// What was recognized, and when. Gestures are on, as they would be at your desk.
fn play(t: &moves::Trial, config: &Config) -> Vec<(f64, Gesture)> {
    let mut c = Controller::new(config.clone());
    c.rec.awake = true;
    let (mut scene, mut out) = (Scene::default(), vec![]);
    for f in &t.frames {
        scene = scene.next(&f.raw_hands(), f.face(), f.aspect);
        for e in c.rec.update(&scene, 100.0 + f.t) { if let Event::Do(g) = e { out.push((f.t, g)) } }
    }
    out
}

fn main() {
    let mut args = std::env::args().skip(1).filter(|a| !a.starts_with("--")).map(|a| a.parse::<u64>().expect("a number"));
    let (each, seed) = (args.next().unwrap_or(200) as usize, args.next().unwrap_or(1));
    let mut config = Config::default();
    if let Ok(v) = std::env::var("M") { for kv in v.split(',') { let (k, v) = kv.split_once('=').unwrap(); let v: f32 = v.parse().unwrap(); match k { "front" => config.motion.swipe_in_front = v, "speed" => config.motion.swipe_speed = v, "quick" => config.motion.swipe_quick = v, "lean" => config.motion.swipe_lean = v, _ => panic!() } } }
    #[derive(Default)]
    struct Row { n: usize, right: usize, wrong: usize, swiped: usize, other: usize, late: Vec<f64>, did: BTreeMap<String, usize> }
    let mut rows: BTreeMap<&str, Row> = BTreeMap::new();
    for t in moves::everyone(seed, each) {
        let did = play(&t, &config);
        let r = rows.entry(t.kind).or_default();
        r.n += 1;
        let swipes: Vec<_> = did.iter().filter(|(_, g)| g.is_swipe()).collect();
        if let Some(want) = t.want.first() {
            if let Some((at, _)) = swipes.iter().find(|(_, g)| g == want) { r.right += 1; r.late.push(at - t.onset as f64) }
            if swipes.iter().any(|(_, g)| g != want) { r.wrong += 1 }
        } else if !swipes.is_empty() { r.swiped += 1 }
        if did.iter().any(|(_, g)| !g.is_swipe()) { r.other += 1 }
        for (_, g) in &did { *r.did.entry(g.name()).or_default() += 1 }
    }
    let pct = |a: usize, n: usize| 100.0 * a as f64 / n.max(1) as f64;
    println!("{:<26}{:>8}{:>10}{:>10}", "Swipes", "missed", "wrong way", "after (s)");
    for (k, _) in moves::SWIPES { let r = rows.get_mut(k).unwrap(); r.late.sort_by(f64::total_cmp);
        println!("{k:<26}{:>7.1}%{:>9.1}%{:>10.2}", pct(r.n - r.right, r.n), pct(r.wrong, r.n), r.late.get(r.late.len() / 2).unwrap_or(&f64::NAN)) }
    println!("\n{:<26}{:>8}{:>10}", "Everyday movements", "swiped", "other");
    let (mut n, mut bad) = (0, 0);
    for k in moves::EVERYDAY { let r = &rows[k]; n += r.n; bad += r.swiped; println!("{k:<26}{:>7.1}%{:>9.1}%  {:?}", pct(r.swiped, r.n), pct(r.other, r.n), r.did) }
    println!("{:<26}{:>7.1}%", "all", pct(bad, n));
    if std::env::var("M").is_ok() { eprintln!("{} | missed {:?} | {:?}", std::env::var("M").unwrap(), moves::SWIPES.map(|(k, _)| pct(rows[k].n - rows[k].right, rows[k].n)), moves::EVERYDAY.map(|k| pct(rows[k].swiped, rows[k].n))) }
}
