use gesture_core::{config::*, controller::*, keys, poses::*, recognizer::*, trial::*};

const ASPECT: f32 = 4.0 / 3.0;
const BRAVE: &str = "com.brave.Browser";

/// A drawn upright hand. `fingers` lists the raised ones: t, i, m, r, p.
#[derive(Clone, Copy)]
struct H { fingers: &'static str, x: f32, y: f32, size: f32, pinch: bool, thumb: bool }
const PALM: H = H { fingers: "timrp", x: 0.5, y: 0.6, size: 0.2, pinch: false, thumb: false };
const PINCH: H = H { fingers: "mrp", pinch: true, ..PALM };
const FIST: H = H { fingers: "", ..PALM };
const THUMB: H = H { fingers: "", thumb: true, ..PALM };
fn up(fingers: &'static str) -> H { H { fingers, ..PALM } }
fn at(x: f32, y: f32) -> H { H { x, y, ..PALM } }

impl H {
    fn hand(self) -> Hand {
        let mut p = [(0.0f32, 0.5f32); 21];
        for (n, (letter, dx)) in "imrp".chars().zip([-0.3, -0.1, 0.1, 0.3]).enumerate() {
            let ys = if self.fingers.contains(letter) { [-0.5, -0.9, -1.15, -1.4] } else { [-0.5, -0.75, -0.4, -0.2] };
            for (k, dy) in ys.into_iter().enumerate() { p[5 + 4 * n + k] = (dx, dy) }
        }
        let thumb = if self.thumb { [(-0.3, 0.1), (-0.4, -0.4), (-0.4, -0.9), (-0.4, -1.3)] }
            else if self.fingers.contains('t') { [(-0.3, 0.3), (-0.5, 0.1), (-0.75, -0.1), (-1.0, -0.3)] }
            else { [(-0.3, 0.3), (-0.4, 0.1), (-0.3, -0.1), (-0.1, -0.2)] };
        p[1..5].copy_from_slice(&thumb);
        if self.pinch {
            p[6] = (-0.45, -0.85); p[7] = (-0.6, -0.9); p[8] = (-0.65, -0.75);
            p[3] = (-0.6, -0.4); p[4] = (-0.65, -0.68);
        }
        Hand::new(&p.map(|(x, y)| (1.0 - (self.x + x * self.size / ASPECT), self.y + y * self.size)), ASPECT, false)
    }
}

/// Plays hands to a controller at 30 fps, acting as the Mac: Hex always hears "hello there".
struct Player { c: Controller, now: f64, events: Vec<Event>, log: Vec<Effect>, front: String, send: Result<(), String> }

impl Player {
    fn new(practice: bool) -> Player {
        let mut c = Controller::new(Config { practice, ..Config::default() });
        c.set_front_app(GHOSTEX, "Ghostex");
        Player { c, now: 100.0, events: vec![], log: vec![], front: GHOSTEX.into(), send: Ok(()) }
    }
    fn awake(practice: bool) -> Player {
        let mut p = Player::new(practice);
        p.hold(0.8, PALM);
        assert_eq!(p.events, [Event::Wake]);
        p.events.clear();
        p
    }
    fn front(&mut self, bundle: &str) { self.front = bundle.into(); self.c.set_front_app(bundle, "App") }
    fn step(&mut self, h: Option<H>) {
        self.now += 1.0 / 30.0;
        let hand = h.map(H::hand);
        for e in self.c.rec.update(hand.as_ref(), self.now) {
            self.events.push(e);
            let effects = self.c.on_event(e, self.now);
            self.carry_out(effects);
        }
    }
    fn carry_out(&mut self, effects: Vec<Effect>) {
        for e in effects {
            let reply = match &e {
                Effect::Sound(_) => continue,
                Effect::ListSessions => { // not logged
                    let list = (1..=5).map(|i| Session { id: format!("r{i}"), title: format!("S{i}") }).collect();
                    self.c.on_reply(Reply::Sessions(Ok(list)), self.now);
                    continue;
                }
                Effect::HexStart => Some(Reply::HexStarted(Ok(()))),
                Effect::HexStopAndReturn => Some(Reply::Transcript(Ok("hello there".into()))),
                Effect::HexStopAndPaste => Some(Reply::Pasted(Ok(()))),
                Effect::Send { .. } => Some(Reply::Sent(self.send.clone())),
                Effect::OpenApp(b) => { let b = b.clone(); self.front(&b); None }
                _ => None,
            };
            self.log.push(e);
            if let Some(r) = reply { let more = self.c.on_reply(r, self.now); self.carry_out(more) }
        }
    }
    fn hold(&mut self, seconds: f64, h: H) { for _ in 0..(seconds * 30.0).round() as i32 { self.step(Some(h)) } }
    fn gone(&mut self, seconds: f64) { for _ in 0..(seconds * 30.0).round() as i32 { self.step(None) } }
    fn slide(&mut self, seconds: f64, a: (f32, f32), b: (f32, f32)) {
        let n = (seconds * 30.0).round() as i32;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            self.step(Some(at(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)));
        }
    }
    fn dictate(&mut self) { self.hold(0.4, PINCH); self.hold(1.0, PALM); self.hold(0.4, PINCH); self.hold(0.4, PALM) }
    fn keys(&self) -> Vec<&str> { self.log.iter().filter_map(|e| if let Effect::Keys(k) = e { Some(k.as_str()) } else { None }).collect() }
}

#[test]
fn poses_at_any_distance() {
    for size in [0.1, 0.2, 0.3] {
        for (h, want) in [(PALM, Pose::Palm), (up("imrp"), Pose::Four), (up("imr"), Pose::Three), (up("im"), Pose::Two),
                          (up("i"), Pose::One), (FIST, Pose::Fist), (THUMB, Pose::Thumb), (PINCH, Pose::Pinch)] {
            assert_eq!(H { size, ..h }.hand().pose, want, "size {size}");
        }
    }
}

#[test]
fn only_a_still_palm_wakes() {
    let mut p = Player::new(true);
    p.hold(0.3, PALM); p.gone(1.0);
    for h in [FIST, up("i"), THUMB, PINCH] { p.hold(1.0, h); p.gone(0.5) }
    p.slide(1.5, (0.1, 0.6), (0.9, 0.6)); p.gone(0.5);
    assert_eq!(p.events, []);
    p.hold(0.8, PALM);
    assert_eq!(p.events, [Event::Wake]);
    p.gone(8.0);
    assert_eq!(p.events.last(), Some(&Event::Sleep));
}

#[test]
fn swipes_fire_once_and_ignore_the_return() {
    for (end, want) in [((0.25, 0.5), Gesture::SwipeLeft), ((0.75, 0.5), Gesture::SwipeRight),
                        ((0.5, 0.2), Gesture::SwipeUp), ((0.5, 0.8), Gesture::SwipeDown)] {
        let mut p = Player::awake(true);
        p.hold(0.5, at(0.5, 0.5)); p.slide(0.25, (0.5, 0.5), end); p.hold(0.25, at(end.0, end.1));
        p.slide(0.3, end, (0.5, 0.5)); p.hold(0.3, at(0.5, 0.5));
        assert_eq!(p.events, [Event::Do(want)]);
    }
}

#[test]
fn lowering_the_hand_or_walking_is_not_a_swipe() {
    let mut p = Player::awake(true);
    p.hold(0.5, at(0.5, 0.5)); p.slide(0.25, (0.5, 0.5), (0.5, 1.0)); p.gone(1.0);
    p.hold(0.5, at(0.5, 0.5));
    for k in 0..120 {
        let t = k as f32 / 30.0;
        p.step(Some(at(0.5 + 0.03 * (6.0 * t).sin(), 0.5 + 0.04 * (12.0 * t).sin())));
    }
    assert_eq!(p.events, []);
}

#[test]
fn pick_dictate_send() {
    for practice in [true, false] {
        let mut p = Player::awake(practice);
        p.hold(0.7, up("imr")); p.dictate();
        assert_eq!(p.log, [Effect::FocusSession("r3".into()), Effect::HexStart, Effect::HexStopAndReturn]);
        assert_eq!(p.c.view().transcript.as_deref(), Some("hello there"));
        p.hold(1.0, THUMB);
        let sent = p.log.contains(&Effect::Send { session: "r3".into(), text: "hello there".into() });
        assert_eq!(sent, !practice);
        assert_eq!(p.c.view().transcript.is_some(), practice);
    }
}

#[test]
fn fist_discards_and_a_failed_send_keeps_the_words() {
    let mut p = Player::awake(false);
    p.hold(0.7, up("i")); p.dictate(); p.hold(0.6, FIST); p.hold(0.3, PALM); p.hold(1.0, THUMB);
    assert!(!p.log.iter().any(|e| matches!(e, Effect::Send { .. } | Effect::Keys(_))));
    p.send = Err("refused".into());
    p.dictate(); p.hold(1.0, THUMB);
    assert_eq!(p.c.view().transcript.as_deref(), Some("hello there"));
    assert!(p.c.view().message.contains("refused"));
}

#[test]
fn recording_ignores_everything_but_pinch_and_fist() {
    let mut p = Player::awake(false);
    p.hold(0.4, PINCH); p.hold(0.7, up("imr")); p.hold(1.0, THUMB); p.hold(0.3, PALM);
    p.slide(0.25, (0.5, 0.6), (0.8, 0.6)); p.gone(20.0);
    assert!(p.c.is_recording());
    assert_eq!(p.log, [Effect::HexStart]);
    p.hold(0.6, FIST);
    assert_eq!(p.log.last(), Some(&Effect::HexCancel));
}

#[test]
fn return_only_goes_to_the_app_that_got_the_paste() {
    let mut p = Player::awake(false);
    p.front(BRAVE); p.dictate();
    assert_eq!(p.log, [Effect::HexStart, Effect::HexStopAndPaste]);
    p.front("com.apple.mail"); p.hold(1.0, THUMB);
    assert_eq!(p.keys(), [""; 0]);
    p.front(BRAVE); p.hold(0.4, PALM); p.hold(1.0, THUMB);
    assert_eq!(p.keys(), ["return"]);
}

#[test]
fn gestures_follow_the_app_in_front() {
    let mut p = Player::awake(true);
    p.hold(0.5, at(0.5, 0.5)); p.slide(0.25, (0.5, 0.5), (0.5, 0.8)); p.hold(0.4, at(0.5, 0.8));
    assert_eq!(p.log, [Effect::OpenApp(BRAVE.into())]);
    p.hold(1.2, PALM); p.slide(0.25, (0.5, 0.6), (0.8, 0.6)); p.hold(0.3, at(0.8, 0.6)); p.hold(0.7, up("i"));
    assert_eq!(p.keys(), ["ctrl+tab", "cmd+l"]);
    p.hold(0.6, H { y: 0.6, ..up("im") });
    let before = p.log.len();
    p.hold(0.5, H { y: 0.8, ..up("im") });
    assert_eq!(p.log[before], Effect::PointAtFrontWindow);
    assert!(p.log.len() > before + 3 && p.log[before + 1..].iter().all(|e| matches!(e, Effect::Scroll(v) if *v < 0.0)));
    // An app with no setup of its own still gets the shared gestures, and nothing else.
    p.front("com.apple.mail"); p.log.clear(); p.hold(0.7, up("imr"));
    assert_eq!(p.log, []);
}

#[test]
fn practice_mode_holds_back_whole_sequences() {
    for practice in [true, false] {
        let mut p = Player::awake(practice);
        let mut cfg = p.c.config.clone();
        cfg.everywhere.insert(Gesture::Three, Action::Steps(vec!["keys cmd+k".parse().unwrap(), "type bob".parse().unwrap()]));
        p.c.set_config(cfg);
        p.front("com.tinyspeck.slackmacgap");
        p.hold(0.7, up("imr"));
        assert_eq!(p.log.len(), if practice { 0 } else { 2 });
    }
}

#[test]
fn config_round_trips_and_rejects_mistakes() {
    let mut c = Config::default();
    c.apps[0].gestures.insert(Gesture::Four, Action::Steps(vec![Action::Keys("cmd+k".into()), Action::Type("a, b".into())]));
    c.apps[1].gestures.insert(Gesture::SwipeUp, Action::Nothing);
    let text = toml::to_string_pretty(&c).unwrap();
    assert_eq!(Config::parse(&text).unwrap(), c);
    assert_eq!(c.action(BRAVE, Gesture::SwipeUp), None);
    assert!(c.action("COM.BRAVE.browser", Gesture::SwipeDown).is_some());
    assert_eq!(Config::parse("").unwrap(), Config::default());
    for bad in ["[everywhere]\n\"swipe up\" = \"scroll\"", "[everywhere]\nwave = \"send\"",
                "[everywhere]\n\"thumbs up\" = \"keys cmd+banana\"", "[everywhere]\n\"thumbs up\" = \"dance\""] {
        assert!(Config::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn steps_read_back_as_written() {
    let a = Action::parse_steps("keys cmd+k; type general, please; keys return").unwrap();
    assert_eq!(a.to_string(), "keys cmd+k; type general, please; keys return");
    assert_eq!(Action::parse_steps(" scroll ").unwrap(), Action::Scroll);
    assert!(Action::parse_steps("keys cmd+k; scroll").is_err() && Action::parse_steps(" ; ").is_err());
}

#[test]
fn a_broken_settings_file_is_an_error_not_a_reset() {
    let dir = std::env::temp_dir().join(format!("gesture-test-{}", std::process::id()));
    let path = dir.join("config.toml");
    assert_eq!(Config::load(&path).unwrap(), Config::default());
    let c = Config { practice: false, ..Config::default() };
    c.save(&path).unwrap();
    assert_eq!(Config::load(&path).unwrap(), c);
    std::fs::write(&path, "nope = [").unwrap();
    assert!(Config::load(&path).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shortcuts() {
    let c = keys::parse("Shift+Command+K").unwrap();
    assert_eq!((c.text().as_str(), c.symbols().as_str(), c.code), ("shift+cmd+k", "⇧⌘K", 40));
    assert!(keys::parse("cmd").is_err() && keys::parse("a+b").is_err());
}

#[test]
fn trial_scores_hits_misses_and_timeouts() {
    let mut t = Trial::new("x", &Method::ALL, 11, Rng(7));
    let mut now = 0.0;
    while !t.done {
        now += 0.1;
        t.tick(now);
        let v = t.view();
        if v.state != State::Awake { continue }
        let go = |g| Some(Event::Do(g));
        let fingers = [Gesture::One, Gesture::Two, Gesture::Three, Gesture::Four];
        if let Some(rest) = v.title.strip_prefix("Pick ") {
            let target: usize = rest[..1].parse().unwrap();
            if rest.contains("fingers") { t.on_event(Event::Do(fingers[target - 1]), now); }
            while !t.view().lines[target - 1].1 { t.on_event(Event::Do(Gesture::SwipeRight), now); }
            t.on_event(Event::Pinch, now);
            continue;
        }
        let e = match v.title.as_str() {
            "Swipe left" => go(Gesture::SwipeLeft), "Swipe right" => go(Gesture::SwipeRight),
            "Swipe up, then hold still" => go(Gesture::SwipeUp), "Swipe down, then hold still" => go(Gesture::SwipeDown),
            "Two fingers: scroll up" => Some(Event::Scroll(1.0)), "Two fingers: scroll down" => Some(Event::Scroll(-1.0)),
            "Hold up one finger" => go(Gesture::One), "Hold up three fingers" => go(Gesture::Four), // wrong on purpose
            "Thumbs up and hold" => go(Gesture::ThumbsUp), "Pinch" => Some(Event::Pinch), _ => None, // fist times out
        };
        if let Some(e) = e { t.on_event(e, now); }
    }
    let misses: Vec<_> = t.rows.iter().filter(|r| !r.hit).map(|r| r.got.as_str()).collect();
    assert_eq!(t.rows.len(), 33);
    assert_eq!(misses.len(), 2);
    assert!(misses.contains(&"four fingers") && misses.contains(&"nothing"));
    let s = summarize(&t.rows);
    assert_eq!(s.iter().map(|s| s.result.as_str()).collect::<Vec<_>>(), ["9 of 11 (82%)", "11 of 11 (100%)", "11 of 11 (100%)"]);
}
