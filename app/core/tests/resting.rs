//! A chin, cheek or lip resting on a hand, for as long as people sit like that, sets nothing off. Doing the real
//! thing still works, also right beside or across the face.
mod moves;
use gesture_core::{capture::Frame, config::{Config, Gesture}, controller::Controller, poses::Scene, recognizer::{Event, Recognizer}};
use moves::{Dice, Person, Place};

/// No hand is ever taken for resting, as in 0.6.0.
fn as_before() -> Config { let mut c = Config::default(); c.fit.resting = Some(0.0); c }
fn awake(config: Config) -> Recognizer { let mut r = Controller::new(config).rec; r.awake = true; r }
/// Everything recognized, and when. Two hands if there's a second recording.
fn play(r: &mut Recognizer, from: f64, frames: &[Frame], second: &[Frame]) -> Vec<(f64, Event)> {
    let (mut scene, mut out) = (Scene::default(), vec![]);
    for (i, f) in frames.iter().enumerate() {
        let mut hands = f.raw_hands();
        if let Some(o) = second.get(i) { hands.extend(o.raw_hands()) }
        scene = scene.next(&hands, f.face(), f.aspect);
        out.extend(r.update(&scene, from + f.t).into_iter().map(|e| (f.t, e)));
    }
    out
}
fn person(seed: u64) -> (Person, Dice) { let mut d = Dice::new(seed); (Person::any(&mut d), d) }
fn scrolls(v: &[(f64, Event)]) -> f64 { v.iter().filter(|e| matches!(e.1, Event::Scroll(_))).count() as f64 / 30.0 }

/// People the limits weren't chosen on.
const STRANGERS: u64 = 700_000;

#[test]
fn a_resting_hand_neither_scrolls_nor_moves_the_cursor() {
    // (seconds of scrolling a minute, how many grabbed the cursor, other gestures)
    let run = |config: Config| {
        let (mut scrolled, mut grabbed, mut other, mut minutes) = (0.0, 0, 0, 0.0);
        for n in 0..24 {
            for (k, kind) in moves::RESTS.into_iter().enumerate() {
                let (p, mut d) = person(STRANGERS + 1000 * n + k as u64);
                let t = moves::resting(p, kind, 40.0, &mut d);
                let v = play(&mut awake(config.clone()), 100.0, &t.frames, &[]);
                scrolled += scrolls(&v);
                grabbed += v.iter().any(|e| matches!(e.1, Event::Grab)) as usize;
                other += v.iter().filter(|e| matches!(e.1, Event::Do(g) if g != Gesture::Chin)).count();
                minutes += t.frames.last().unwrap().t / 60.0;
            }
        }
        (scrolled / minutes, grabbed, other)
    };
    let (old, new) = (run(as_before()), run(Config::default()));
    println!("before {old:?}, now {new:?}");
    assert!(new.0 * 8.0 < old.0 && new.1 * 2 < old.1 && new.2 * 2 < old.2, "before {old:?}, now {new:?}");
}

#[test]
fn ten_minutes_with_your_chin_on_your_hand() {
    for (n, kind) in ["finger up the cheek", "finger at the temple", "chin on fist, finger out"].into_iter().enumerate() {
        let (p, mut d) = person(41 + n as u64);
        let p = Person { palm: 0.52, ..p };
        let t = moves::resting(p, kind, 600.0, &mut d);
        let v = play(&mut awake(Config::default()), 100.0, &t.frames, &[]);
        assert!(scrolls(&v) < 10.0, "{kind}: {:.1} s", scrolls(&v));
    }
}

#[test]
fn real_scrolling_starts_as_easily() {
    for (kind, up) in [("scrolling up", true), ("scrolling down", false), ("a long scroll", false)] {
        for place in [Place::Beside, Place::Close, Place::InFront] {
            // (missed, median delay). Everyone has scrolled once already, beside their face.
            let run = |config: Config| {
                let (mut missed, mut late) = (0, vec![]);
                for n in 0..100 {
                    let (p, mut d) = person(STRANGERS + 1000 * n);
                    let t = moves::real(p, kind, place, &mut d);
                    let mut r = awake(config.clone());
                    play(&mut r, 50.0, &moves::real(p, "scrolling down", Place::Beside, &mut Dice::new(n)).frames, &[]);
                    let v = play(&mut r, 100.0, &t.frames, &[]);
                    match v.iter().find(|e| matches!(e.1, Event::Scroll(s) if (s > 0.0) == up)) { Some(e) => late.push(e.0 - t.onset as f64), None => missed += 1 }
                }
                late.sort_by(f64::total_cmp);
                (missed, late[late.len() / 2])
            };
            let (old, new) = (run(as_before()), run(Config::default()));
            println!("{kind} {place:?}: {old:?} {new:?}");
            // Right in front of the face, one in a hundred may be too near to tell.
            assert!(new.0 <= old.0 + if place == Place::Beside { 0 } else { 1 }, "{kind} {place:?}: missed {} of 100, {} before", new.0, old.0);
            assert!(new.1 < old.1 + 0.04, "{kind} {place:?}: after {:.2} s, {:.2} s before", new.1, old.1);
        }
    }
}

#[test]
fn a_finger_on_the_chin_still_dictates() {
    for n in 0..80 {
        let (p, mut d) = person(STRANGERS + 1000 * n + 7);
        let t = moves::real(p, "finger on chin", Place::Beside, &mut d);
        let v = play(&mut awake(Config::default()), 100.0, &t.frames, &[]);
        let end = t.frames.last().unwrap().t - 1.4;
        assert!(v.iter().any(|e| e.1 == Event::Do(Gesture::Chin)), "{n}: {v:?}");
        assert!(!v.iter().any(|e| e.1 == Event::End(Gesture::Chin) && e.0 < end), "{n} broke off");
    }
}

#[test]
fn the_cursor_keeps_going_across_your_face() {
    for n in 0..60 {
        let (p, mut d) = person(STRANGERS + 1000 * n + 3);
        let t = moves::real(p, "moving the cursor", Place::Beside, &mut d);
        let v = play(&mut awake(Config::default()), 100.0, &t.frames, &[]);
        assert_eq!(v.iter().filter(|e| e.1 == Event::Grab).count(), 1, "{n}");
        assert!(!v.iter().any(|e| e.1 == Event::Release && e.0 < t.frames.last().unwrap().t - 1.4), "{n} let go");
    }
}

#[test]
fn with_your_chin_on_one_hand_the_other_works_as_usual() {
    let mut swiped = [0, 0];
    for (n, was) in (0..100).flat_map(|n| [(n, false), (n, true)]) {
        let (p, mut d) = person(STRANGERS + n);
        let p = Person { palm: 0.51, right_handed: true, ..p };
        let mut left = Dice::new(77 + n);
        // The chin on the left fist, and swiping with the right hand well beside it.
        let rest = moves::resting(Person { right_handed: false, ..p }, "chin on curled fingers", 12.0, &mut left);
        let swipe = moves::a_swipe(Person { low: 1.2, sweep: 2.0, ..p }, "", Gesture::SwipeRight, &mut d);
        let before = 150;
        let mut second: Vec<Frame> = swipe.frames.iter().take(1).cloned().map(|mut f| { f.hands.clear(); f }).cycle().take(before).collect();
        second.extend(swipe.frames);
        let mut r = awake(if was { as_before() } else { Config::default() });
        let (mut scene, mut did) = (Scene::default(), false);
        for (i, f) in rest.frames.iter().enumerate().take(second.len()) {
            let mut hands = f.raw_hands();
            hands.extend(second[i].raw_hands());
            scene = scene.next(&hands, f.face(), f.aspect);
            for e in r.update(&scene, 100.0 + f.t) { did |= e == Event::Do(Gesture::SwipeRight) && !r.modified }
        }
        // The fist under the chin mustn't change what the other hand does.
        swiped[was as usize] += did as usize;
    }
    println!("plain swipes: {swiped:?} of 100, now and before");
    assert!(swiped[0] > swiped[1] && swiped[0] >= 60, "{swiped:?} of 100, now and before");
}

#[test]
fn with_your_chin_on_one_hand_the_other_moves_the_cursor() {
    let (mut grabbed, mut dropped) = ([0, 0], [0, 0]);
    for (n, was) in (0..30).flat_map(|n| [(n, false), (n, true)]) {
        let (p, mut d) = person(STRANGERS + n);
        let p = Person { palm: 0.51, right_handed: true, ..p };
        let rest = moves::resting(Person { right_handed: false, ..p }, "chin on curled fingers", 5.0, &mut Dice::new(77 + n));
        let t = moves::real(p, "moving the cursor", Place::Beside, &mut d);
        // The chin comes off the hand partway, and the moving hand is lost for a frame now and then.
        let mut second = vec![Frame { hands: vec![], ..t.frames[0].clone() }; 60];
        second.extend(t.frames.iter().enumerate().map(|(i, f)| if i % 40 == 39 { Frame { hands: vec![], ..f.clone() } } else { f.clone() }));
        let last = 2.0 + t.frames.last().unwrap().t - 1.6;
        let still = Frame { hands: vec![], ..rest.frames.last().unwrap().clone() };
        let frames: Vec<Frame> = (0..second.len()).map(|i| rest.frames.get(i).cloned().unwrap_or(Frame { t: i as f64 / 30.0, ..still.clone() })).collect();
        let v = play(&mut awake(if was { as_before() } else { Config::default() }), 100.0, &frames, &second);
        grabbed[was as usize] += v.iter().any(|e| e.1 == Event::Grab) as usize;
        dropped[was as usize] += v.iter().any(|e| e.1 == Event::Release && e.0 < last) as usize;
    }
    println!("now and before: {grabbed:?} of 30 grabbed, {dropped:?} dropped");
    // Start to finish. Hands that cross still get mixed up at times.
    assert!(grabbed[0] - dropped[0] >= grabbed[1] - dropped[1] && grabbed[0] >= 28, "{grabbed:?} grabbed, {dropped:?} dropped");
}

#[test]
fn a_real_fist_still_changes_what_the_other_hand_does() {
    for place in [Place::Beside, Place::Close, Place::InFront] {
        let run = |config: Config| (0..100).filter(|n| {
            let (p, mut d) = person(STRANGERS + n);
            let t = moves::real(Person { right_handed: false, ..p }, "a fist", place, &mut Dice::new(77 + n));
            let up = (t.onset * 30.0) as usize + 1;
            let mut fist = t.frames[..up + 20].to_vec();
            while fist.len() < 200 { fist.push(t.frames[up + fist.len() % 20].clone()) }
            for (i, f) in fist.iter_mut().enumerate() { f.t = i as f64 / 30.0 }
            let swipe = moves::a_swipe(Person { low: 1.2, sweep: 2.0, right_handed: true, ..p }, "", Gesture::SwipeRight, &mut d);
            let mut r = awake(config.clone());
            let (mut scene, mut did) = (Scene::default(), false);
            for (i, f) in fist.iter().enumerate().take(50 + swipe.frames.len()) {
                let mut hands = f.raw_hands();
                if i >= 50 { hands.extend(swipe.frames[i - 50].raw_hands()) }
                scene = scene.next(&hands, f.face(), f.aspect);
                for e in r.update(&scene, 100.0 + f.t) { did |= e == Event::Do(Gesture::SwipeRight) && r.modified }
            }
            did
        }).count();
        let (old, new) = (run(as_before()), run(Config::default()));
        println!("fist {place:?}: {old} of 100 before, {new} now");
        assert!(old > 80 && new >= old, "{place:?}: {old} of 100 before, {new} now");
    }
}

#[test]
fn a_real_palm_still_turns_it_on() {
    for place in [Place::Beside, Place::Close, Place::InFront] {
        let run = |config: Config| (0..200).filter(|n| {
            let (p, mut d) = person(STRANGERS + 1000 * n + 11);
            let mut r = awake(config.clone());
            r.awake = false;
            play(&mut r, 100.0, &moves::real(p, "an open palm", place, &mut d).frames, &[]).iter().any(|e| e.1 == Event::Wake)
        }).count();
        let (old, new) = (run(as_before()), run(Config::default()));
        println!("palm {place:?}: {old} of 200 before, {new} now");
        assert!(old > 100 && new >= old, "{place:?}: {old} of 200 before, {new} now");
    }
}

#[test]
fn a_cheek_in_the_palm_rarely_turns_it_on_and_never_off() {
    let run = |config: Config, on: bool| (0..100).filter(|n| {
        let (p, mut d) = person(STRANGERS + 1000 * n + 5);
        let mut r = awake(config.clone());
        r.awake = on;
        play(&mut r, 100.0, &moves::resting(p, "cheek in the palm", 30.0, &mut d).frames, &[]).iter().any(|e| e.1 == if on { Event::Sleep } else { Event::Wake })
    }).count();
    let (old, new) = (run(as_before(), false), run(Config::default(), false));
    println!("turned on by a cheek in the palm: {old} of 100 before, {new} now");
    assert!(new * 3 < old * 2, "{old} of 100 before, {new} now");
    assert_eq!(run(Config::default(), true), 0);
}
