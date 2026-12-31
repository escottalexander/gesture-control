//! Holding the cursor and turning the hand around an upright pole, by made-up people: the cursor goes as far as the hand turns,
//! stays when it's held still, and ordinary pointing, clicking, dragging and zooming stay as they were.
mod moves;
use gesture_core::config::Config;
use gesture_core::controller::Controller;
use gesture_core::poses::Scene;
use gesture_core::recognizer::Event;
use gesture_core::turning::TurnFit;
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
fn the_cursor_goes_as_far_as_the_hand_turns_and_stays_and_comes_back() {
    for kind in ["turn out", "turn in", "reach and turn"] {
        let (mut wrong, mut far, mut left, mut moving, mut frames) = (0, vec![], vec![], 0, 0);
        for n in 0..100 {
            let (p, w, mut d) = who(n);
            let h = cursor(p, w, kind, &mut d);
            let (from, back, over, way) = h.turns[0];
            let v: Vec<(f32, f32)> = play(&h, true).iter().filter_map(|e| Some((e.0, turn(e)?))).collect();
            let sum = |a: f32, b: f32| v.iter().filter(|e| e.0 >= a && e.0 < b).map(|e| e.1 * way).sum::<f32>();
            let (out, all) = (sum(from, back), sum(from, over + 0.4));
            // An arm still on its way back from pointing, or a pinch hidden at the far end, isn't about turning.
            wrong += (out < 0.2) as usize;
            far.push(out);
            left.push(all.abs() / out.abs().max(0.2));
            moving += v.iter().filter(|e| e.0 >= from + 0.8 && e.0 < back).count();
            frames += h.frames.iter().filter(|f| f.t as f32 >= from + 0.8 && (f.t as f32) < back).count();
        }
        for v in [&mut far, &mut left] { v.sort_by(f32::total_cmp) }
        assert!(wrong <= if kind == "reach and turn" { 12 } else { 2 }, "{kind}: {wrong} didn't go that way");
        // A comfortable turn goes about as far as set, and all but a tenth of it comes back: the hand itself doesn't come back exactly, either.
        assert!((0.75..1.1).contains(&far[50]) && left[50] < 0.12, "{kind}: goes {} and ends off by {}", far[50], left[50]);
        // Held still at that angle, the cursor stays.
        assert!(moving * 50 < frames, "{kind}: moved in {moving} of {frames} frames");
    }
}

#[test]
fn moving_the_hand_and_clicking_stay_as_they_were() {
    for kind in ORDINARY {
        let (mut a, mut b, mut c) = (0.0, 0.0, (0, 0));
        for n in 0..60 {
            let (p, w, mut d) = who(n);
            let h = cursor(p, w, kind, &mut d);
            let (on, off) = (play(&h, true), play(&h, false));
            let count = |v: &[(f32, Event)]| v.iter().filter(|e| matches!(e.1, Event::Click(_))).count();
            c = (c.0 + count(&on), c.1 + count(&off));
            a += on.iter().map(|e| if let Event::Move(x, y) = e.1 { 420.0 * x.abs() * (x.hypot(y) / 0.06).clamp(0.5, 2.5) } else { 0.0 }).sum::<f32>();
            b += on.iter().filter_map(turn).map(|v| 1600.0 * v.abs()).sum::<f32>();
        }
        // What the arm does to the hand's angle isn't counted a second time.
        assert!(b < if kind == "clicking" { 0.2 } else { 0.08 } * a, "{kind}: the hand moved it {a} and turning {b}");
        assert!(if kind == "clicking" { c.0 > 500 && c.0 * 100 >= c.1 * 99 } else { c.0 <= c.1 }, "{kind}: {c:?}");
    }
}

#[test]
fn clicking_works_at_any_angle_and_the_cursor_waits() {
    for angle in [-25.0, -12.0, 0.0, 12.0, 25.0] {
        let (mut hit, mut wrong, mut shift) = ([0, 0], 0, vec![]);
        for n in 0..60 {
            let (p, w, mut d) = who(n);
            let mut live = Live::new(p, Turner { yaw: w.yaw.max(-25.0), ..w }, &mut d);
            let mut c = Controller::new(Config::default());
            c.rec.awake = true;
            let (mut s, mut x, mut at) = (Scene::default(), 0.0, 0.0);
            // Pinch, turn, and click with the little and then the middle finger.
            while live.t < 5.0 {
                let ease = |from: f32, to: f32| { let f = ((live.t - from) / (to - from)).clamp(0.0, 1.0); f * f * (3.0 - 2.0 * f) };
                let tap = |from: f32| ease(from, from + 0.12) - ease(from + 0.2, from + 0.35);
                (live.at.0, live.turn, live.touch) = (0.3 * ease(0.8, 1.0), angle * ease(1.2, 1.6), [tap(3.0), tap(4.0)]);
                if live.t < 2.9 || (3.7..3.9).contains(&live.t) { at = x }
                let f = live.frame(&mut d);
                s = s.next(&f.raw_hands(), f.face(), f.aspect);
                for e in c.rec.update(&s, 100.0 + f.t) {
                    match e {
                        Event::Move(a, b) => x += 420.0 * a * (a.hypot(b) / 0.06).clamp(0.5, 2.5),
                        Event::Turn(v) => x += 1600.0 * v,
                        Event::Click(_) => { if (3.0..3.6).contains(&live.t) { hit[0] += 1 } else { wrong += 1 } shift.push((x - at as f32).abs()) }
                        Event::RightClick => { if (4.0..4.6).contains(&live.t) { hit[1] += 1 } else { wrong += 1 } shift.push((x - at as f32).abs()) }
                        _ => {}
                    }
                }
            }
        }
        shift.sort_by(f32::total_cmp);
        assert!(hit.iter().all(|h| *h >= 58) && wrong == 0, "{angle}: {hit:?} of 60, and {wrong}");
        assert!(shift[shift.len() / 2] < 2.0 && shift[shift.len() * 9 / 10] < 5.0, "{angle}: moved by {shift:?}");
    }
}

#[test]
fn it_never_jumps() {
    let (mut most, mut again) = (vec![], 0);
    for n in 0..60 {
        let (p, w, mut d) = who(n);
        let mut live = Live::new(p, Turner { yaw: w.yaw.max(-25.0), ..w }, &mut d);
        let mut c = Controller::new(Config::default());
        c.rec.awake = true;
        let (mut s, mut x, mut lost) = (Scene::default(), 0.0f32, [0.0f32; 3]);
        while live.t < 7.0 {
            let t = live.t;
            let ease = |from: f32, to: f32| { let f = ((t - from) / (to - from)).clamp(0.0, 1.0); f * f * (3.0 - 2.0 * f) };
            // Turned; turned on while the camera loses it for a tenth of a second; let go; back, and pinching and turning again.
            live.turn = 15.0 * ease(1.2, 1.5) + 10.0 * ease(2.5, 2.6) - 25.0 * ease(3.6, 4.0) + 20.0 * ease(5.5, 5.8);
            (live.at.0, live.open) = (0.3 * ease(0.8, 1.0), (3.2..4.5).contains(&t));
            let mut f = live.frame(&mut d);
            if (2.48..2.6).contains(&t) { f.hands.clear(); f.depth.clear() }
            s = s.next(&f.raw_hands(), f.face(), f.aspect);
            let mut by = 0.0;
            for e in c.rec.update(&s, 100.0 + f.t) {
                match e { Event::Move(a, b) => by += 420.0 * a * (a.hypot(b) / 0.06).clamp(0.5, 2.5), Event::Turn(v) => by += 1600.0 * v, _ => {} }
            }
            x += by;
            for (k, when) in [(0.0, 0.8), (2.48, 3.1), (3.15, 5.4)].into_iter().enumerate() { if t >= when.0 && t < when.1 { lost[k] += by } }
        }
        most.push(lost.map(f32::abs));
        again += (x > 800.0) as usize;
    }
    // Pinching, losing sight of the hand, and letting go to bring it back leave the cursor where it is.
    for k in 0..3 {
        let mut v: Vec<f32> = most.iter().map(|m| m[k]).collect();
        v.sort_by(f32::total_cmp);
        assert!(v[54] < 15.0 && v[59] < 40.0, "{k}: {v:?}");
    }
    // Both turns count, except for a few hands that hide their pinch that far.
    assert!(again >= 50, "{again} of 60 went on");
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
        assert!(run(left, 1, 35.0, 1.0) > 0.7 && run(left, 1, -35.0, 1.0) < -0.7, "{left}: {} {}", run(left, 1, 35.0, 1.0), run(left, 1, -35.0, 1.0));
        for far in [-30.0, 30.0] { assert_eq!((run(left, 2, far, 1.0), run(left, 1, far, 0.0)), (0.0, 0.0), "{left} {far}") }
    }
}

#[test]
fn a_recorded_range_and_the_switch_carry_over() {
    // 0.9 kept a speed, which no longer means anything. 0.8 kept a range for tilting like a dial.
    let c = Config::parse("version = 4\n[controls]\nturn_cursor = false\n[motion]\nturn_speed = 2400.0\n[fit]\ntouch = 0.38\n[fit.turn]\ninward = 15.0\noutward = 27.0\n[fit.swivel]\ninward = 25.0\noutward = 41.0").unwrap();
    assert!(!c.controls.turn_cursor && c.motion.turn_distance == 1600.0 && c.fit.touch == Some(0.38) && c.fit.swivel == Some(TurnFit { inward: 25.0, outward: 41.0 }));
}
