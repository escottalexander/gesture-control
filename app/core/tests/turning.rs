//! Holding the cursor and turning the hand around an upright pole, by made-up people: it moves the cursor on when it's meant,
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
fn who(n: u64) -> (Person, Turner, Dice) { let mut d = Dice::new(3_000_000 + 997 * n); (Person::any(&mut d), Turner::any(&mut d), d) }
fn turn(e: &(f32, Event)) -> Option<f32> { if let Event::Turn(v) = e.1 { Some(v) } else { None } }

#[test]
fn turning_moves_the_cursor_that_way_until_the_hand_turns_back() {
    for kind in TURNS {
        let (mut missed, mut wrong, mut stops) = (0, 0, vec![]);
        for n in 0..100 {
            let (p, w, mut d) = who(n);
            let h = cursor(p, w, kind, &mut d);
            let (from, back, _, way) = h.turns[0];
            let v: Vec<(f32, f32)> = play(&h, true).iter().filter_map(|e| Some((e.0, turn(e)?))).collect();
            missed += !v.iter().any(|(t, x)| *t >= from && *t < back && x * way > 0.0) as usize;
            wrong += v.iter().any(|(_, x)| x * way < 0.0) as usize;
            stops.push(v.iter().map(|(t, _)| t - back).fold(0.0, f32::max));
        }
        stops.sort_by(f32::total_cmp);
        // Turning before the arm has got there is hard to tell from the arm's own swing. Then nothing happens, rather than the wrong thing.
        let most = if kind == "turn on the way" { 20 } else { 5 };
        assert!(missed <= most && wrong <= 2 && stops[94] < 0.2, "{kind}: missed {missed}, wrong way {wrong}, stops {}", stops[94]);
    }
}

#[test]
fn ordinary_pointing_and_clicking_stay_as_they_were() {
    let (mut turned, mut changed, mut seconds, mut clicks) = (0, 0, 0.0, (0, 0));
    for kind in ORDINARY {
        for n in 0..60 {
            let (p, w, mut d) = who(n);
            let h = cursor(p, w, kind, &mut d);
            let (on, off) = (play(&h, true), play(&h, false));
            seconds += h.frames.last().unwrap().t as f32 - h.from;
            let count = |v: &[(f32, Event)]| v.iter().filter(|e| matches!(e.1, Event::Click(_))).count();
            clicks = (clicks.0 + count(&on), clicks.1 + count(&off));
            // Without a turn the cursor goes exactly where it went before, but for a few that got halfway to one: clicks wait then.
            if on.iter().any(|e| turn(e).is_some()) { turned += 1 } else { changed += (on != off) as usize }
        }
    }
    assert!(changed <= 7, "{changed} of 360 moved differently");
    // A stray turn less than once in five minutes of pointing without a rest.
    assert!((turned as f32) < seconds / 300.0, "{turned} in {seconds} s");
    assert!(clicks.0 > 50 && clicks.0 * 100 >= clicks.1 * 99, "{clicks:?}");
}

#[test]
fn two_hands_only_drag_and_zoom() {
    let pinch = |x: f32, y: f32, turn: f32, left: bool| -> [(f32, f32, f32); 21] {
        let mut spec = gesture_core::hand3d::pinch();
        spec.turn[0].1 = turn;
        let s = gesture_core::hand3d::Solid::new(&gesture_core::hand3d::pose(&spec), (x, y), 0.2, left);
        std::array::from_fn(|i| (1.0 - s.pts[i].0 / ASPECT, s.pts[i].1, 0.2 * (s.depth[0] - s.depth[i]) / ASPECT))
    };
    let run = |on: bool, two: bool, far: f32| {
        let mut config = Config::default();
        config.controls.turn_cursor = on;
        let mut c = Controller::new(config);
        c.rec.awake = true;
        let (mut s, mut out) = (Scene::default(), vec![]);
        for k in 0..150 {
            let f = ((k as f32 - 40.0) / 60.0).clamp(0.0, 1.0);
            let mut hands = vec![pinch(1.2 + far * f, 0.6, 40.0 * f, false)];
            if two { hands.push(pinch(0.6 + far * f, 0.6, 40.0 * f, true)) }
            s = s.next(&hands, None, ASPECT);
            out.extend(c.rec.update(&s, 100.0 + k as f64 / 30.0));
        }
        out
    };
    let drag = run(true, true, 0.25);
    assert!(drag.contains(&Event::DragStart) && !drag.iter().any(|e| matches!(e, Event::Turn(_))));
    assert_eq!(drag, run(false, true, 0.25));
    // The same with one hand does turn.
    assert!(run(true, false, 0.05).iter().any(|e| matches!(e, Event::Turn(v) if *v > 0.0)) && !run(false, false, 0.05).iter().any(|e| matches!(e, Event::Turn(_))));
}

#[test]
fn left_and_right_are_yours_and_a_dial_or_an_old_recording_does_nothing() {
    use gesture_core::hand3d as h3;
    // Turned around an upright pole or leaning over, by `far` degrees; a left hand is a mirrored right one.
    let run = |left: bool, axis: usize, far: f32, depth: f32| -> f32 {
        let mut c = Controller::new(Config::default());
        c.rec.awake = true;
        let (mut s, mut sum) = (Scene::default(), 0.0);
        for k in 0..90 {
            let f = ((k as f32 - 30.0) / 10.0).clamp(0.0, 1.0);
            let mut spec = h3::pinch();
            spec.turn[if axis == 1 { 0 } else { 2 }].1 += far * f * if left { -1.0 } else { 1.0 };
            let q = h3::Solid::new(&h3::pose(&spec), (0.9, 0.6), 0.2, left);
            s = s.next(&[std::array::from_fn(|i| (1.0 - q.pts[i].0 / ASPECT, q.pts[i].1, depth * 0.2 * (q.depth[0] - q.depth[i]) / ASPECT))], None, ASPECT);
            sum += c.rec.update(&s, 100.0 + k as f64 / 30.0).iter().map(|e| if let Event::Turn(v) = e { *v } else { 0.0 }).sum::<f32>();
        }
        sum
    };
    for left in [false, true] {
        assert!(run(left, 1, 35.0, 1.0) > 0.5 && run(left, 1, -35.0, 1.0) < -0.5, "{left}: {} {}", run(left, 1, 35.0, 1.0), run(left, 1, -35.0, 1.0));
        for far in [-30.0, 30.0] { assert_eq!((run(left, 2, far, 1.0), run(left, 1, far, 0.0)), (0.0, 0.0), "{left} {far}") }
    }
}

#[test]
fn a_range_for_the_dial_is_left_behind_and_the_rest_carries_over() {
    let c = Config::parse("version = 4\n[controls]\nturn_cursor = false\n[motion]\nturn_speed = 2400.0\n[fit]\ntouch = 0.38\n[fit.turn]\ninward = 15.0\noutward = 27.0").unwrap();
    assert!(!c.controls.turn_cursor && c.motion.turn_speed == 2400.0 && c.fit.touch == Some(0.38) && c.fit.swivel.is_none());
}
