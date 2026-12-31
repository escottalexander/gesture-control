//! The guided recording, done by made-up people: what it learns, what it says about poor goes, and
//! that nobody ends up worse off than with the standard limits.
mod moves;
use gesture_core::capture::Frame;
use gesture_core::config::{Config, Gesture, Tweak};
use gesture_core::controller::Controller;
use gesture_core::fit::{Ask, Fit, Fitting, Outcome, REST, SwipeFit, steps};
use gesture_core::poses::{Limits, Scene};
use gesture_core::recognizer::Event;

/// Goes through the steps as a person would: at each beep it does what `act` says for that step.
fn record(config: &Config, act: impl FnMut(Ask, usize) -> Vec<Frame>) -> (Fitting, Vec<String>) {
    let (f, problems) = record_or_give_up(config, act);
    (f.unwrap_or_else(|| panic!("stuck: {problems:?}")), problems)
}
/// `None` if the same thing goes wrong ten times.
fn record_or_give_up(config: &Config, mut act: impl FnMut(Ask, usize) -> Vec<Frame>) -> (Option<Fitting>, Vec<String>) {
    let mut f = Fitting::new(config);
    let (mut now, mut problems, mut go) = (0.0, vec![], 0);
    let mut scene = Scene::default();
    while !f.done() {
        if problems.len() >= 10 { return (None, problems) }
        let ask = f.ask().unwrap();
        if let Ask::Swipe(g) = ask && config.fit.swipes.contains_key(&g) { f.skip(); continue }
        now += 1.0 / 30.0;
        f.update(&Scene::default(), now);
        if !f.capturing() { continue }
        let (frames, began) = (act(ask, go), now);
        go += 1;
        for x in &frames {
            scene = scene.next(&x.raw_hands(), x.face(), x.aspect);
            now = began + x.t + 0.01;
            f.update(&scene, now);
            if !f.capturing() { break }
        }
        while f.capturing() { now += 1.0 / 30.0; f.update(&Scene::default(), now); }
        if let Some(p) = f.problem() { problems.push(p.to_string()) }
        scene = Scene::default();
    }
    (Some(f), problems)
}

fn guided(p: moves::Person, seed: u64) -> (Fit, Vec<String>, Outcome) {
    let mut config = Config::default();
    // Only swipes and everyday movements here; shapes have their own test.
    config.controls.cursor = Some(Gesture::Two);
    for g in [Gesture::Chin, Gesture::ThumbsUp, Gesture::ThumbsDown, Gesture::ThumbLeft] { config.tweaks.insert(g, Tweak { off: true, ..Tweak::default() }); }
    let (f, problems) = record(&config, |ask, n| {
        let mut d = moves::Dice::new(seed + n as u64);
        match ask {
            Ask::Swipe(g) => moves::a_swipe(p, "", g, &mut d).frames,
            Ask::Everyday(i) => moves::everyday(p, ["scratching the face", "brushing hair aside", "reaching for a mug", "talking with your hands", "resting the chin"][i], &mut d).frames,
            _ => unreachable!(),
        }
    });
    let o = f.outcome();
    (o.fit.clone(), problems, o)
}

/// (swipes missed, everyday movements that swiped, median seconds from setting off)
fn try_out(config: &Config, trials: &[moves::Trial]) -> (usize, usize, f64) {
    let (mut missed, mut fooled, mut late) = (0, 0, vec![]);
    for t in trials {
        let mut c = Controller::new(config.clone());
        c.rec.awake = true;
        let (mut scene, mut did) = (Scene::default(), vec![]);
        for f in &t.frames {
            scene = scene.next(&f.raw_hands(), f.face(), f.aspect);
            for e in c.rec.update(&scene, 100.0 + f.t) { if let Event::Do(g) = e && g.is_swipe() { did.push((f.t, g)) } }
        }
        match t.want.first() {
            Some(w) => match did.iter().find(|x| x.1 == *w) { Some(x) => late.push(x.0 - t.onset as f64), None => missed += 1 },
            None => fooled += !did.is_empty() as usize,
        }
    }
    late.sort_by(f64::total_cmp);
    (missed, fooled, late.get(late.len() / 2).copied().unwrap_or(0.0))
}

#[test]
fn fitting_helps_on_movements_it_never_saw() {
    let (mut before, mut after, mut n) = ((0, 0, 0.0), (0, 0, 0.0), 0);
    for (k, p) in moves::people(90_000, 30).into_iter().enumerate() {
        let (fit, _, o) = guided(p, 1_000_000 + 1000 * k as u64);
        assert!(o.fitted.caught >= o.standard.caught && o.fitted.fooled <= o.standard.fooled, "{:?}", (o.standard, o.fitted));
        let fresh = moves::by(p, 2_000_000 + 100_000 * k as u64, 3);
        let mut config = Config::default();
        let b = try_out(&config, &fresh);
        config.fit = fit;
        let a = try_out(&config, &fresh);
        println!("{k:>2} standard {b:?} fitted {a:?} {:?} {:?}", o.fitted, config.fit);
        for (sum, x) in [(&mut before, b), (&mut after, a)] { *sum = (sum.0 + x.0, sum.1 + x.1, sum.2 + x.2) }
        n += 1;
    }
    println!("of {} swipes and {} everyday movements: standard {before:?}, fitted {after:?}", n * 12, n * 36);
    assert!(after.0 <= before.0 && after.1 < before.1, "standard {before:?}, fitted {after:?}");
}

fn swipes_only() -> Config {
    let mut config = Config::default();
    config.controls.cursor = Some(Gesture::Two);
    for g in [Gesture::Chin, Gesture::ThumbsUp, Gesture::ThumbsDown, Gesture::ThumbLeft] { config.tweaks.insert(g, Tweak { off: true, ..Tweak::default() }); }
    config
}

#[test]
fn poor_goes_are_explained_and_done_again() {
    let p = moves::people(90_000, 1)[0];
    let config = swipes_only();
    // The first go at swipe left goes right, the next one never shows a hand; after that all is well.
    let (f, problems) = record(&config, |ask, n| {
        let mut d = moves::Dice::new(500 + n as u64);
        match (ask, n) {
            (Ask::Swipe(_), 0) => moves::a_swipe(p, "", Gesture::SwipeRight, &mut d).frames,
            (Ask::Swipe(_), 1) => vec![],
            (Ask::Swipe(g), _) => moves::a_swipe(p, "", g, &mut d).frames,
            (Ask::Everyday(i), _) => moves::everyday(p, ["scratching the face", "brushing hair aside", "reaching for a mug", "talking with your hands", "resting the chin"][i], &mut d).frames,
            _ => unreachable!(),
        }
    });
    assert!(problems[0].contains("went right"), "{problems:?}");
    assert!(problems[1].contains("couldn't see your hand"), "{problems:?}");
    for g in [Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown] { assert_eq!(f.count_of(Ask::Swipe(g)), 3, "{g:?}") }
}

#[test]
fn skipping_everything_keeps_the_standard_limits() {
    let mut f = Fitting::new(&Config::default());
    while !f.done() { f.skip() }
    assert!(f.outcome().fit.is_empty());
    let mut f = Fitting::new(&Config::default());
    f.stop_here();
    assert!(f.done() && f.outcome().fit.is_empty());
}

#[test]
fn gestures_you_dont_use_arent_asked_for() {
    let mut config = Config::default();
    config.tweaks.insert(Gesture::SwipeUp, Tweak { off: true, ..Tweak::default() });
    config.tweaks.insert(Gesture::SwipeLeft, Tweak { only_mine: true, ..Tweak::default() });
    let s = steps(&config);
    assert!(!s.contains(&Ask::Swipe(Gesture::SwipeUp)) && !s.contains(&Ask::Swipe(Gesture::SwipeLeft)));
    assert_eq!(s[0], Ask::Swipe(Gesture::SwipeRight));
}

#[test]
fn only_numbers_are_kept_and_old_settings_still_load() {
    // Nothing about fitting in the file until there is a fit, and files without it load as before.
    let plain = toml::to_string(&Config::default()).unwrap();
    assert!(!plain.contains("[fit"), "{plain}");
    assert_eq!(toml::from_str::<Config>(&plain).unwrap().fit, Fit::default());
    let mut config = Config::default();
    config.fit.swipes.insert(Gesture::SwipeLeft, SwipeFit { distance: 0.9, speed: 6.5, lean: 28.0 });
    config.fit.in_front = Some(0.58);
    let text = toml::to_string(&config).unwrap();
    let back: Config = toml::from_str(&text).unwrap();
    assert_eq!(back.fit, config.fit);
    let kept = &text[text.find("[fit").unwrap()..text.find("[everywhere").unwrap()];
    assert!(kept.len() < 200, "{kept}");
}

#[test]
fn a_real_recording_of_swipes_can_be_fitted() {
    // Recorded swipes to the right, played over and over while the app asks for them.
    let frames: Vec<Frame> = include_str!("samples/brushing-swipe-right.jsonl").lines().filter_map(Frame::parse).collect();
    let mut config = swipes_only();
    for g in [Gesture::SwipeLeft, Gesture::SwipeUp, Gesture::SwipeDown] { config.tweaks.insert(g, Tweak { off: true, ..Tweak::default() }); }
    let mut f = Fitting::new(&config);
    let (mut scene, length) = (Scene::default(), frames.last().unwrap().t + 0.03);
    for round in 0..20 {
        for x in &frames {
            // Only the swipes: the everyday steps aren't in the recording.
            if matches!(f.ask(), Some(Ask::Everyday(_))) { f.stop_here() }
            if f.done() { break }
            scene = scene.next(&x.raw_hands(), None, x.aspect);
            f.update(&scene, round as f64 * length + x.t);
        }
    }
    assert!(f.done(), "stuck: {:?}", f.problem());
    let fit = f.outcome().fit;
    let mut c = Controller::new(Config { fit: fit.clone(), ..Config::default() });
    c.rec.awake = true;
    let (mut scene, mut rights) = (Scene::default(), 0);
    for x in &frames {
        scene = scene.next(&x.raw_hands(), None, x.aspect);
        rights += c.rec.update(&scene, 100.0 + x.t).iter().filter(|e| **e == Event::Do(Gesture::SwipeRight)).count();
    }
    assert!(rights >= 8, "{rights} with {fit:?}");
}

#[test]
fn doing_one_over_keeps_the_rest() {
    let mut config = swipes_only();
    let kept = SwipeFit { distance: 0.9, speed: 6.5, lean: 28.0 };
    config.fit.swipes.insert(Gesture::SwipeUp, kept);
    let p = moves::people(90_000, 1)[0];
    let (f, _) = record(&config, |ask, n| match ask {
        Ask::Swipe(g) if g != Gesture::SwipeUp => moves::a_swipe(p, "", g, &mut moves::Dice::new(40 + n as u64)).frames,
        Ask::Swipe(_) => unreachable!(),
        Ask::Everyday(_) => moves::everyday(p, if ask == REST { "resting the chin" } else { "scratching the face" }, &mut moves::Dice::new(n as u64)).frames,
        _ => unreachable!(),
    });
    assert_eq!(f.outcome().fit.swipes[&Gesture::SwipeUp], kept);
}

#[test]
fn an_easygoing_pinch_gets_more_room() {
    use gesture_core::hand3d as h3;
    // Someone whose fingertips never quite meet: the standard limit misses it, theirs doesn't.
    let p = moves::people(90_000, 1)[0];
    let gap = |apart: f32| h3::Spec { thumb: h3::Thumb::On(0, 3, [-apart, 0.0, 0.0]), ..h3::pinch() };
    let mut config = Config::default();
    for g in [Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown, Gesture::Chin, Gesture::ThumbsUp, Gesture::ThumbsDown, Gesture::ThumbLeft] { config.tweaks.insert(g, Tweak { off: true, ..Tweak::default() }); }
    config.click_finger = gesture_core::config::ClickFinger::Middle;
    config.controls.turn_cursor = false; // turning has its own test
    assert_eq!(steps(&config), [REST, Ask::Pinch]);
    let mut widened = 0;
    for k in 0..12 {
        let spec = gap(0.2 + 0.02 * k as f32);
        let (f, _) = record_or_give_up(&config, |ask, n| if ask == REST { moves::everyday(p, "resting the chin", &mut moves::Dice::new(n as u64)).frames } else { moves::held(p, spec, false, 1.6, &mut moves::Dice::new(n as u64)) });
        let Some(f) = f else { continue };
        let Some(l) = f.outcome().fit.shapes else { continue };
        widened += 1;
        // Seen for more of the time with the new limits than without.
        let frames = moves::held(p, spec, false, 1.6, &mut moves::Dice::new(777));
        let pinched = |l: Limits| { let mut s = Scene::default(); s.limits = l; frames.iter().filter(|x| { s = s.next(&x.raw_hands(), x.face(), x.aspect); s.hand.as_ref().is_some_and(|h| h.pose == gesture_core::poses::Pose::Pinch) }).count() };
        assert!(pinched(l) >= pinched(Limits::default()) && l.pinch <= 0.36, "{l:?}");
    }
    assert!(widened > 0);
}

#[test]
fn it_moves_on_from_what_keeps_failing() {
    let p = moves::people(90_000, 1)[0];
    let (f, problems) = record(&swipes_only(), |ask, n| match ask {
        Ask::Swipe(Gesture::SwipeLeft) => vec![],
        Ask::Swipe(g) => moves::a_swipe(p, "", g, &mut moves::Dice::new(n as u64)).frames,
        _ => moves::everyday(p, if ask == REST { "resting the chin" } else { "scratching the face" }, &mut moves::Dice::new(n as u64)).frames,
    });
    assert_eq!(problems.len(), 3, "{problems:?}");
    let fit = f.outcome().fit;
    assert!(!fit.swipes.contains_key(&Gesture::SwipeLeft) && fit.swipes.contains_key(&Gesture::SwipeRight), "{fit:?}");
}

#[test]
fn resting_your_chin_can_be_added_without_recording_the_rest_again() {
    // Someone with a large hand: by the usual limit it isn't always clear that it rests on the face.
    let p = moves::people(90_000, 60).into_iter().max_by(|a, b| a.palm.total_cmp(&b.palm)).unwrap();
    let mut config = Config::default();
    let kept = SwipeFit { distance: 0.9, speed: 6.5, lean: 28.0 };
    config.fit.swipes.insert(Gesture::SwipeUp, kept);
    (config.fit.in_front, config.fit.touch, config.fit.shapes) = (Some(0.58), Some(0.38), Some(Limits { pinch: 0.3, ..Limits::default() }));
    let mut f = Fitting::just(&config, REST);
    let (mut now, mut scene, mut goes) = (0.0, Scene::default(), 0);
    while !f.done() {
        now += 1.0 / 30.0;
        f.update(&Scene::default(), now);
        if !f.capturing() { continue }
        assert_eq!(f.ask(), Some(REST));
        goes += 1;
        let frames = moves::resting(p, "finger up the cheek", 8.0, &mut moves::Dice::new(goes)).frames;
        let began = now;
        for x in frames.iter().filter(|x| x.t > 1.0) { scene = scene.next(&x.raw_hands(), x.face(), x.aspect); now = began + x.t; f.update(&scene, now); if !f.capturing() { break } }
        assert!(goes < 6, "{:?}", f.problem());
    }
    let fit = f.outcome().fit;
    assert_eq!((fit.swipes[&Gesture::SwipeUp], fit.in_front, fit.touch, fit.shapes), (kept, config.fit.in_front, config.fit.touch, config.fit.shapes));
    assert!(fit.resting.is_some_and(|r| r > 0.55 && r <= 0.66), "{fit:?}");
    // And it helps with that very thing.
    let scrolled = |fit: &Fit| -> usize { (0..4).map(|k| {
        let mut c = Controller::new(Config { fit: fit.clone(), ..Config::default() });
        c.rec.awake = true;
        let mut s = Scene::default();
        moves::resting(p, "finger up the cheek", 30.0, &mut moves::Dice::new(900 + k)).frames.iter()
            .map(|x| { s = s.next(&x.raw_hands(), x.face(), x.aspect); c.rec.update(&s, 100.0 + x.t).iter().filter(|e| matches!(e, Event::Scroll(_))).count() }).sum::<usize>()
    }).sum() };
    assert!(scrolled(&fit) * 4 < scrolled(&Fit::default()).max(4), "{} with, {} without", scrolled(&fit), scrolled(&Fit::default()));
    // Files from before know nothing of it, and 0.6.0 doesn't mind it.
    assert!(!toml::to_string(&Fit { in_front: Some(0.5), ..Fit::default() }).unwrap().contains("resting"));
}

#[test]
fn how_far_your_hand_turns_can_be_added_on_its_own() {
    for (k, p) in moves::people(70_000, 6).into_iter().enumerate() {
        let w = moves::Turner { inward: 28.0, outward: 45.0, yaw: -15.0, ..moves::Turner::any(&mut moves::Dice::new(k as u64)) };
        let mut config = Config::default();
        (config.fit.in_front, config.fit.touch, config.fit.resting) = (Some(0.58), Some(0.38), Some(0.55));
        let mut f = Fitting::just(&config, Ask::Turn);
        let (mut now, mut scene, mut goes, mut problems) = (0.0, Scene::default(), 0, vec![]);
        while !f.done() {
            now += 1.0 / 30.0;
            f.update(&Scene::default(), now);
            if !f.capturing() { continue }
            goes += 1;
            // The first time they only hold it.
            let still = moves::Turner { inward: 0.0, outward: 0.0, ..w };
            let (frames, began) = (moves::both_ways(p, if goes == 1 { still } else { w }, &mut moves::Dice::new(goes)), now);
            for x in &frames { scene = scene.next(&x.raw_hands(), x.face(), x.aspect); now = began + x.t; f.update(&scene, now); if !f.capturing() { break } }
            problems.extend(f.problem().map(String::from));
            assert!(goes < 6, "{problems:?}");
        }
        assert!(problems.len() == 1 && problems[0].contains("turn both ways"), "{problems:?}");
        let fit = f.outcome().fit;
        assert_eq!((fit.in_front, fit.touch, fit.resting, fit.shapes), (Some(0.58), Some(0.38), Some(0.55), None));
        let t = fit.swivel.unwrap();
        assert!((20.0..=30.0).contains(&t.inward) && (32.0..=46.0).contains(&t.outward), "{t:?}");
        assert_eq!(toml::from_str::<Fit>(&toml::to_string(&fit).unwrap()).unwrap(), fit);
    }
    // Not asked for by someone who has switched it off.
    let mut off = Config::default();
    off.controls.turn_cursor = false;
    assert!(steps(&Config::default()).contains(&Ask::Turn) && !steps(&off).contains(&Ask::Turn));
}
