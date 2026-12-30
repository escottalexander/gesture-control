//! Holding the cursor and tilting the hand like a dial, by made-up people: it moves the cursor on when it's meant,
//! stops at once, and leaves ordinary pointing, clicking, dragging and zooming alone.
mod moves;
use gesture_core::config::Config;
use gesture_core::controller::Controller;
use gesture_core::poses::Scene;
use gesture_core::recognizer::Event;
use moves::*;

fn play(h: &Held, on: bool) -> Vec<(f32, Event)> {
    let mut config = Config::default();
    config.controls.turn_cursor = on;
    let mut c = Controller::new(config);
    c.rec.awake = true;
    let (mut s, mut out) = (Scene::default(), vec![]);
    for f in &h.frames { s = s.next(&f.raw_hands(), f.face(), f.aspect); out.extend(c.rec.update(&s, 100.0 + f.t).into_iter().map(|e| (f.t as f32, e))) }
    out
}
fn who(n: u64) -> (Person, Tilter, Dice) { let mut d = Dice::new(3_000_000 + 997 * n); (Person::any(&mut d), Tilter::any(&mut d), d) }
fn turn(e: &(f32, Event)) -> Option<f32> { if let Event::Turn(v) = e.1 { Some(v) } else { None } }

#[test]
fn tilting_moves_the_cursor_that_way_until_the_hand_turns_back() {
    for kind in TILTS {
        let (mut missed, mut wrong, mut stops) = (0, 0, vec![]);
        for n in 0..100 {
            let (p, w, mut d) = who(n);
            let h = cursor(p, w, kind, &mut d);
            let (from, back, _, way) = h.tilts[0];
            let v: Vec<(f32, f32)> = play(&h, true).iter().filter_map(|e| Some((e.0, turn(e)?))).collect();
            missed += !v.iter().any(|(t, x)| *t >= from && *t < back && x * way > 0.0) as usize;
            wrong += v.iter().any(|(_, x)| x * way < 0.0) as usize;
            stops.push(v.iter().map(|(t, _)| t - back).fold(0.0, f32::max));
        }
        stops.sort_by(f32::total_cmp);
        // Tilting before the arm has got there is hard to tell from the arm's own swing. Then nothing happens, rather than the wrong thing.
        let most = if kind == "tilt on the way" { 25 } else { 5 };
        assert!(missed <= most && wrong <= 2 && stops[94] < 0.2, "{kind}: missed {missed}, wrong way {wrong}, stops {}", stops[94]);
    }
}

#[test]
fn ordinary_pointing_and_clicking_stay_as_they_were() {
    let (mut tilted, mut changed, mut seconds, mut clicks) = (0, 0, 0.0, (0, 0));
    for kind in ORDINARY {
        for n in 0..60 {
            let (p, w, mut d) = who(n);
            let h = cursor(p, w, kind, &mut d);
            let (on, off) = (play(&h, true), play(&h, false));
            seconds += h.frames.last().unwrap().t as f32 - h.from;
            let count = |v: &[(f32, Event)]| v.iter().filter(|e| matches!(e.1, Event::Click(_))).count();
            clicks = (clicks.0 + count(&on), clicks.1 + count(&off));
            // Without a tilt the cursor goes exactly where it went before, but for one that was just about to count.
            if on.iter().any(|e| turn(e).is_some()) { tilted += 1 } else { changed += (on != off) as usize }
        }
    }
    assert!(changed <= 2, "{changed} moved differently");
    // A stray tilt less than once in three minutes of pointing without a rest.
    assert!((tilted as f32) < seconds / 180.0, "{tilted} in {seconds} s");
    assert!(clicks.0 > 50 && clicks.0 * 100 >= clicks.1 * 99, "{clicks:?}");
}

#[test]
fn two_hands_only_drag_and_zoom() {
    let pinch = |x: f32, y: f32, lean: f32, left: bool| -> [(f32, f32); 21] {
        let mut spec = gesture_core::hand3d::pinch();
        spec.turn[2].1 = lean;
        let s = gesture_core::hand3d::Solid::new(&gesture_core::hand3d::pose(&spec), (x, y), 0.2, left);
        s.pts.map(|(x, y)| (1.0 - x / ASPECT, y))
    };
    let run = |on: bool, two: bool, far: f32| {
        let mut config = Config::default();
        config.controls.turn_cursor = on;
        let mut c = Controller::new(config);
        c.rec.awake = true;
        let (mut s, mut out) = (Scene::default(), vec![]);
        for k in 0..150 {
            let f = ((k as f32 - 40.0) / 60.0).clamp(0.0, 1.0);
            let mut hands = vec![pinch(1.2 + far * f, 0.6, -35.0 * f, false)];
            if two { hands.push(pinch(0.6 + far * f, 0.6, -35.0 * f, true)) }
            s = s.next(&hands, None, ASPECT);
            out.extend(c.rec.update(&s, 100.0 + k as f64 / 30.0));
        }
        out
    };
    let drag = run(true, true, 0.25);
    assert!(drag.contains(&Event::DragStart) && !drag.iter().any(|e| matches!(e, Event::Turn(_))));
    assert_eq!(drag, run(false, true, 0.25));
    // The same with one hand does tilt.
    assert!(run(true, false, 0.05).iter().any(|e| matches!(e, Event::Turn(v) if *v > 0.0)) && !run(false, false, 0.05).iter().any(|e| matches!(e, Event::Turn(_))));
}
