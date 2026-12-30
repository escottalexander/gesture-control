//! Real swipes against everyday movements, by many made-up people. The limits here are what version
//! 0.5.2 managed on the same movements, or better, so neither side slips back.
mod moves;
use gesture_core::{config::{Config, Gesture}, controller::Controller, poses::Scene, recognizer::Event};
use std::collections::BTreeMap;

fn swipes(t: &moves::Trial, config: &Config) -> Vec<(f64, Gesture)> {
    let mut c = Controller::new(config.clone());
    c.rec.awake = true;
    let (mut scene, mut out) = (Scene::default(), vec![]);
    for f in &t.frames {
        scene = scene.next(&f.raw_hands(), f.face(), f.aspect);
        for e in c.rec.update(&scene, 100.0 + f.t) { if let Event::Do(g) = e && g.is_swipe() { out.push((f.t, g)) } }
    }
    out
}

/// People the limits weren't chosen on.
const STRANGERS: u64 = 500_000;

#[test]
fn real_swipes_count_and_everyday_movements_dont() {
    let config = Config::default();
    let (mut missed, mut wrong, mut bad, mut late): (BTreeMap<&str, usize>, usize, BTreeMap<&str, usize>, Vec<f64>) = Default::default();
    const EACH: usize = 100;
    for t in moves::everyone(STRANGERS, EACH) {
        let did = swipes(&t, &config);
        match t.want.first() {
            Some(want) => {
                match did.iter().find(|(_, g)| g == want) { Some((at, _)) => late.push(at - t.onset as f64), None => *missed.entry(t.kind).or_default() += 1 }
                wrong += did.iter().any(|(_, g)| g != want) as usize;
            }
            None => *bad.entry(t.kind).or_default() += !did.is_empty() as usize,
        }
    }
    late.sort_by(f64::total_cmp);
    // 0.5.2 missed 18 of these 400 and got 33 wrong; it swiped at 361 of the 1200 everyday movements.
    assert!(missed.values().sum::<usize>() <= 14, "missed {missed:?}");
    assert!(wrong <= 4, "{wrong} went the wrong way");
    assert!(late[late.len() / 2] < 0.22, "half took over {:.2} s", late[late.len() / 2]);
    assert!(bad.values().sum::<usize>() <= 150, "swiped at {bad:?}");
    for quiet in ["scratching the face", "scratching the nose", "adjusting glasses", "resting the chin", "touching the ear", "drinking", "brushing hair back"] {
        assert!(bad[quiet] <= 4, "swiped at {bad:?}");
    }
}
