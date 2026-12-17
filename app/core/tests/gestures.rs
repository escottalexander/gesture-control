use gesture_core::{config::*, controller::*, custom::*, keys, poses::*, recognizer::*, trial::*};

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

/// Finger on the chin of `face(0.0)`.
const CHIN: H = H { fingers: "i", pinch: false, thumb: false, x: 0.545, y: 0.88, size: 0.2 };

fn face_with(turn: f32, expressions: Vec<f32>) -> Face {
    let mut p = vec![(0.5f32, 0.4f32); 478];
    (p[10], p[152]) = ((0.5, 0.2), (0.5, 0.6));
    (p[234], p[454]) = ((0.62, 0.4), (0.38, 0.4));
    (p[33], p[263]) = ((0.56, 0.35), (0.44, 0.35));
    p[1] = (0.5 - 0.12 * turn, 0.42);
    Face::new(&p, expressions, ASPECT).unwrap()
}
fn face(turn: f32) -> Face { face_with(turn, vec![0.0; 52]) }

/// Plays hands to a controller at 30 fps, acting as the Mac: Hex always hears "hello there".
struct Player { face: Option<Face>, scene: Scene, c: Controller, now: f64, events: Vec<Event>, log: Vec<Effect>, front: String, send: Result<(), String> }

impl Player {
    fn new(practice: bool) -> Player {
        let mut c = Controller::new(Config { practice, ..Config::default() });
        c.set_front_app(GHOSTEX, "Ghostex");
        Player { face: Some(face(0.0)), scene: Scene::default(), c, now: 100.0, events: vec![], log: vec![], front: GHOSTEX.into(), send: Ok(()) }
    }
    fn awake(practice: bool) -> Player {
        let mut p = Player::new(practice);
        p.hold(0.8, PALM);
        assert_eq!(p.events, [Event::Wake]);
        p.events.clear();
        p
    }
    fn front(&mut self, bundle: &str) { self.front = bundle.into(); self.c.set_front_app(bundle, "App") }
    fn step(&mut self, h: Option<H>) { self.step2(h, None) }
    fn step2(&mut self, a: Option<H>, b: Option<H>) {
        self.now += 1.0 / 30.0;
        let raw: Vec<[Point; 21]> = [a, b].into_iter().flatten().map(|h| h.hand().pts.map(|(x, y)| (1.0 - x / ASPECT, y))).collect();
        self.scene = self.scene.next(&raw, self.face.clone(), ASPECT);
        for e in self.c.rec.update(&self.scene, self.now) {
            self.events.push(e);
            let effects = self.c.on_event(e, self.now);
            self.carry_out(effects);
        }
        let more = self.c.tick(self.now);
        self.carry_out(more);
    }
    fn hold2(&mut self, seconds: f64, a: H, b: H) { for _ in 0..(seconds * 30.0).round() as i32 { self.step2(Some(a), Some(b)) } }
    /// Events without the cursor's many small steps.
    fn main_events(&self) -> Vec<Event> { self.events.iter().filter(|e| !matches!(e, Event::Move(..))).copied().collect() }
    fn carry_out(&mut self, effects: Vec<Effect>) {
        for e in effects {
            let reply = match &e {
                Effect::Sound(_) => continue,
                Effect::ListSessions => { // not logged
                    let list = (1..=5).map(|i| Session { id: format!("r{i}"), title: format!("S{i}") }).collect();
                    self.c.on_reply(Reply::Sessions(Ok(list)));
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
            if let Some(r) = reply { let more = self.c.on_reply(r); self.carry_out(more) }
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
    fn dictate(&mut self) { self.hold(1.2, CHIN); self.hold(0.8, up("tp")) }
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
    p.gone(60.0); // stays on
    assert_eq!(p.events, [Event::Wake]);
}

#[test]
fn swipes_fire_once_and_ignore_the_return() {
    for (end, want) in [((0.25, 0.5), Gesture::SwipeLeft), ((0.75, 0.5), Gesture::SwipeRight),
                        ((0.5, 0.2), Gesture::SwipeUp), ((0.5, 0.8), Gesture::SwipeDown)] {
        let mut p = Player::awake(true);
        p.hold(0.5, at(0.5, 0.5)); p.slide(0.25, (0.5, 0.5), end); p.hold(0.25, at(end.0, end.1));
        p.slide(0.3, end, (0.5, 0.5)); p.hold(0.3, at(0.5, 0.5));
        assert_eq!(p.main_events().into_iter().filter(|e| !matches!(e, Event::End(_))).collect::<Vec<_>>(), [Event::Do(want)]);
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
    p.hold(0.7, up("i")); p.dictate(); p.hold(0.6, FIST); p.hold(0.3, up("tp")); p.hold(1.0, THUMB);
    assert!(!p.log.iter().any(|e| matches!(e, Effect::Send { .. } | Effect::Keys(_))));
    p.send = Err("refused".into());
    p.dictate(); p.hold(1.0, THUMB);
    assert_eq!(p.c.view().transcript.as_deref(), Some("hello there"));
    assert!(p.c.view().message.contains("refused"));
}

#[test]
fn finger_on_chin_records_until_it_leaves() {
    let mut p = Player::awake(false);
    p.hold(3.0, CHIN);
    for _ in 0..10 { p.hold(0.2, H { x: 0.8, ..CHIN }); p.hold(0.3, CHIN) } // wobbles
    p.gone(0.3); p.hold(0.5, CHIN);
    assert_eq!(p.log, [Effect::HexStart]);
    p.gone(1.2);
    assert_eq!(p.log, [Effect::HexStart, Effect::HexStopAndPaste]);
    // Held somewhere else, one finger is just one finger.
    p.log.clear(); p.hold(0.7, H { y: 0.6, x: 0.8, ..CHIN });
    assert_eq!(p.log, [Effect::FocusSession("r1".into())]);
    // Nothing happens while asleep, and a touch is too short to keep.
    let mut p = Player::new(false);
    p.hold(2.0, CHIN);
    assert_eq!(p.log, []);
    let mut p = Player::awake(false);
    p.hold(0.45, CHIN); p.gone(1.5);
    assert_eq!(p.log, [Effect::HexStart, Effect::HexStopAndPaste]); // 0.8 s grace counts as held
}

#[test]
fn fist_from_the_chin_discards_but_lowering_the_hand_does_not() {
    let mut p = Player::awake(false);
    p.hold(1.0, CHIN); p.hold(1.0, H { fingers: "", ..CHIN });
    assert_eq!(p.log, [Effect::HexStart, Effect::HexCancel]);
    p.log.clear(); p.hold(0.5, up("tp")); p.hold(1.0, CHIN);
    for k in 0..12 { p.step(Some(H { fingers: "", y: 0.88 + 0.03 * k as f32, ..CHIN })) }
    p.gone(1.0);
    assert_eq!(p.log, [Effect::HexStart, Effect::HexStopAndPaste]);
}

#[test]
fn only_a_curled_palm_turns_it_off() {
    let mut p = Player::awake(true);
    p.hold(0.5, up("im")); p.hold(1.5, FIST); p.gone(0.5); p.hold(1.0, FIST); p.gone(30.0);
    assert!(p.c.rec.awake);
    p.hold(0.6, PALM); p.hold(0.1, up("im")); p.hold(0.7, FIST);
    assert_eq!(p.events.last(), Some(&Event::Sleep));
    assert!(!p.c.rec.awake);
    // Relaxing into a fist after a swipe isn't turning it off.
    let mut p = Player::awake(true);
    p.hold(0.5, at(0.5, 0.5)); p.slide(0.25, (0.5, 0.5), (0.8, 0.5)); p.hold(0.15, at(0.8, 0.5)); p.hold(1.0, H { fingers: "", ..at(0.8, 0.5) });
    assert!(p.c.rec.awake);
}

#[test]
fn looking_away_pauses() {
    let mut p = Player::awake(true);
    p.face = Some(face(0.8)); p.gone(1.0);
    assert_eq!(p.c.view().title, "Paused");
    p.hold(1.0, up("imr"));
    p.face = None; p.hold(2.0, up("imr")); // turned so far the face is lost
    assert_eq!(p.log, []);
    p.face = Some(face(0.1)); p.gone(0.2); p.hold(0.8, up("imr"));
    assert_eq!(p.log, [Effect::FocusSession("r3".into())]);
    // Never mid-dictation, and never just because the face can't be seen.
    p.log.clear(); p.gone(0.5); p.face = Some(face(0.0)); p.hold(1.0, CHIN); p.face = Some(face(0.8)); p.hold(0.3, CHIN);
    assert!(p.c.is_recording());
    let mut p = Player::awake(true);
    p.face = None; p.gone(5.0); p.hold(0.8, up("imr"));
    assert_eq!(p.log, [Effect::FocusSession("r3".into())]);
}

#[test]
fn pinch_moves_the_cursor_and_quick_pinch_clicks() {
    let pinch = |x: f32, y: f32| H { x, y, ..PINCH };
    let mut p = Player::awake(true);
    p.hold(0.2, PINCH); p.hold(0.4, PALM);
    assert_eq!(p.log, [Effect::Click(1)]);
    p.hold(0.2, PINCH); p.hold(0.4, PALM);
    assert_eq!(p.log, [Effect::Click(1), Effect::Click(2)]);
    p.log.clear(); p.events.clear();
    p.hold(0.3, PINCH);
    for k in 0..30 { p.step(Some(pinch(0.5 + 0.005 * k as f32, 0.6))) }
    p.hold(0.5, pinch(0.645, 0.6)); p.hold(0.4, H { x: 0.645, ..PALM });
    assert_eq!(p.main_events(), [Event::Grab, Event::Release]);
    let (x, y) = p.log.iter().fold((0.0, 0.0), |s, e| if let Effect::MoveCursor { x, y, dragging: false } = e { (s.0 + x, s.1 + y) } else { s });
    assert!(x > 150.0 && y.abs() < 2.0, "{x} {y}");
    assert_eq!(p.log.last(), Some(&Effect::Snap));
    // A long still pinch is neither, and curling into a fist isn't a click.
    p.log.clear(); p.hold(1.5, PINCH); p.hold(0.4, PALM); p.hold(0.15, PINCH); p.hold(0.3, FIST);
    assert!(!p.log.iter().any(|e| matches!(e, Effect::Click(_))), "{:?}", p.log);
}

#[test]
fn flicking_a_finger_clicks_while_pinching() {
    let pinch = |x: f32, fingers: &'static str| H { x, fingers, ..PINCH };
    let mut p = Player::awake(true);
    p.hold(0.3, pinch(0.5, "mrp"));
    for k in 0..15 { p.step(Some(pinch(0.5 + 0.01 * k as f32, "mrp"))) }
    let moved = p.log.len();
    p.hold(0.2, pinch(0.64, "mp")); p.hold(0.3, pinch(0.64, "mrp"));
    assert_eq!(p.log[moved..], [Effect::Click(1)], "{:?}", &p.log[moved..]);
    p.hold(0.15, pinch(0.64, "mp")); p.hold(0.4, pinch(0.64, "mrp"));
    assert_eq!(p.log.last(), Some(&Effect::Click(2)));
    // Folding it for good is a new grip, not a click, and letting go doesn't snap away from a click.
    p.log.clear(); p.hold(1.5, pinch(0.64, "mp")); p.hold(0.4, pinch(0.64, "mrp")); p.hold(0.4, PALM);
    assert!(!p.log.iter().any(|e| matches!(e, Effect::Click(_) | Effect::Snap)), "{:?}", p.log);
    // Works with the fingers curled too, and a still pinch with a flick isn't also a quick-pinch click.
    let mut p = Player::awake(true);
    p.hold(0.4, pinch(0.5, "")); p.hold(0.15, pinch(0.5, "r")); p.hold(0.4, pinch(0.5, "")); p.hold(0.4, PALM);
    assert_eq!(p.log, [Effect::Click(1)]);
}

#[test]
fn second_pinch_drags_or_zooms() {
    let pinch = |x: f32| H { x, ..PINCH };
    let mut p = Player::awake(true);
    p.hold2(0.4, pinch(0.3), pinch(0.7));
    for k in 0..30 { p.step2(Some(pinch(0.3 - 0.005 * k as f32)), Some(pinch(0.7 + 0.005 * k as f32))) }
    p.gone(0.6);
    assert!(p.keys().len() >= 2 && p.keys().iter().all(|k| *k == "cmd+="), "{:?}", p.log);
    assert!(!p.log.iter().any(|e| matches!(e, Effect::MouseDown | Effect::MoveCursor { .. } | Effect::Click(_))), "{:?}", p.log);
    p.log.clear(); p.events.clear();
    p.hold2(0.4, pinch(0.3), pinch(0.7));
    for k in 0..30 { p.step2(Some(pinch(0.3 + 0.006 * k as f32)), Some(pinch(0.7 + 0.006 * k as f32))) }
    p.gone(0.6);
    assert_eq!(p.main_events(), [Event::DragStart, Event::DragEnd, Event::Release]);
    assert!(p.log.iter().any(|e| matches!(e, Effect::MoveCursor { dragging: true, .. })));
    assert_eq!(p.log.iter().filter(|e| matches!(e, Effect::MouseDown | Effect::MouseUp)).count(), 2);
}

#[test]
fn both_palms_show_every_gesture() {
    let mut p = Player::awake(true);
    p.hold2(0.9, at(0.25, 0.6), at(0.75, 0.6));
    assert!(p.c.view().lines.iter().any(|l| l.0 == "Finger on chin: dictate while held"), "{:?}", p.c.view().lines);
    p.gone(5.0);
    assert!(p.c.view().lines.len() <= 5);
    assert_eq!(p.log, []);
}

#[test]
fn keys_can_repeat_or_stay_down() {
    let mut p = Player::awake(true);
    let mut cfg = p.c.config.clone();
    cfg.everywhere.insert(Gesture::ThumbsUp, "hold space".parse().unwrap());
    cfg.everywhere.insert(Gesture::ThumbsDown, "repeat right".parse().unwrap());
    p.c.set_config(cfg);
    p.hold(1.5, THUMB); p.hold(0.5, PALM);
    assert_eq!(p.log, [Effect::KeysDown("space".into()), Effect::KeysUp("space".into())]);
    p.hold(1.0, THUMB);
    assert!(p.c.release_all().contains(&Effect::KeysUp("space".into())));
}

/// Records a gesture by playing `show` whenever the recorder asks for it.
fn record(parts: Parts, kind: Kind, others: &[Custom], mut show: impl FnMut(usize, f32) -> Scene) -> (Custom, Vec<String>) {
    let mut r = Recorder::new("Mine", parts, kind);
    let (mut now, mut since) = (0.0, None);
    while !r.done() {
        now += 1.0 / 30.0;
        let on = r.view().state == State::Recording;
        since = on.then(|| since.unwrap_or(now));
        let t = since.map_or(-1.0, |s| (now - s) as f32);
        r.update(&show(r.count(), t), now);
        assert!(now < 60.0, "{}", r.view().message);
    }
    r.finish(1, others).unwrap()
}
fn hands(a: H, b: Option<H>) -> Scene { let mut s = Scene::of_hand(Some(a.hand())); s.other = b.map(H::hand); s }

#[test]
fn your_own_held_gesture() {
    // Index and little finger up isn't one of the built-in ones.
    let (c, notes) = record(Parts::OneHand, Kind::Hold, &[], |n, _| hands(H { size: 0.18 + 0.01 * n as f32, ..up("ip") }, None));
    assert_eq!(notes, [""; 0]);
    for h in [PALM, FIST, THUMB, PINCH, up("i"), up("im"), up("imr"), up("imrp")] { assert!(c.pose_score(&hands(h, None)).unwrap() > 1.0) }
    let mut p = Player::awake(true);
    let mut cfg = p.c.config.clone();
    cfg.everywhere.insert(Gesture::Custom(1), "record".parse().unwrap());
    cfg.custom = vec![c.clone()];
    p.c.set_config(cfg);
    p.hold(2.0, H { x: 0.3, ..up("ip") }); p.gone(1.0);
    assert_eq!(p.log, [Effect::HexStart, Effect::HexStopAndPaste]);
    // Remaking a built-in one, or the same one again, says so.
    let (_, notes) = record(Parts::OneHand, Kind::Hold, &[], |_, _| hands(up("im"), None));
    assert!(notes[0].contains("two fingers"));
    let (_, notes) = record(Parts::OneHand, Kind::Hold, &[c], |_, _| hands(up("ip"), None));
    assert!(notes[0].contains("Mine"));
}

#[test]
fn your_own_two_hand_gesture() {
    let (c, _) = record(Parts::TwoHands, Kind::Hold, &[], |_, _| hands(H { x: 0.35, ..FIST }, Some(H { x: 0.65, ..FIST })));
    assert!(c.pose_score(&hands(H { x: 0.6, ..FIST }, Some(H { x: 0.3, ..FIST }))).unwrap() < 1.0);
    assert!(c.pose_score(&hands(FIST, None)).is_none());
    assert!(c.pose_score(&hands(H { x: 0.35, ..FIST }, Some(H { x: 0.65, ..PALM }))).unwrap() > 1.0);
    assert!(c.pose_score(&hands(H { x: 0.1, ..FIST }, Some(H { x: 0.9, ..FIST }))).unwrap() > 1.0);
}

#[test]
fn your_own_expression() {
    let look = |brows: f32, jaw: f32| { let mut e = vec![0.05; 52]; (e[3], e[4], e[5], e[25]) = (brows, brows, brows, jaw); let mut s = Scene::default(); s.face = Some(face_with(0.05, e)); s };
    let (c, _) = record(Parts::Face, Kind::Hold, &[], |n, t| if t < 0.0 { look(0.1, 0.05) } else { look(0.75 + 0.03 * n as f32, 0.1) });
    assert!(c.pose_score(&look(0.8, 0.05)).unwrap() < 1.0);
    assert!(c.pose_score(&look(0.8, 0.5)).unwrap() < 1.0);
    assert!(c.pose_score(&look(0.25, 0.9)).unwrap() > 1.0);
}

#[test]
fn your_own_movement() {
    let circle = |t: f32, size: f32, way: f32| { let a = std::f32::consts::TAU * t.clamp(0.0, 1.0) * way;
        H { x: 0.5 + size * a.sin() / ASPECT, y: 0.5 + size * (1.0 - a.cos()), ..up("i") } };
    let (c, notes) = record(Parts::OneHand, Kind::Move, &[], |n, t| hands(circle((t - 0.5) / (0.9 + 0.05 * n as f32), 0.1, 1.0), None));
    assert_eq!(notes, [""; 0]);
    assert!((0.7..1.3).contains(&c.seconds), "{}", c.seconds);
    let play = |size: f32, way: f32, seconds: f32| {
        let mut p = Player::awake(true);
        let mut cfg = p.c.config.clone();
        cfg.everywhere.insert(Gesture::Custom(1), "keys cmd+k".parse().unwrap());
        cfg.custom = vec![c.clone()];
        p.c.set_config(cfg);
        p.hold(0.3, circle(0.0, size, way));
        for k in 0..(seconds * 30.0) as i32 { p.step(Some(circle(k as f32 / 30.0 / seconds, size, way))) }
        p.gone(0.5);
        p.keys().len()
    };
    assert_eq!((play(0.11, 1.0, 1.0), play(0.1, 1.0, 1.25)), (1, 1));
    assert_eq!((play(0.1, -1.0, 1.0), play(0.02, 1.0, 1.0)), (0, 0)); // the other way round, and too small
}

#[test]
fn return_only_goes_to_the_app_that_got_the_paste() {
    let mut p = Player::awake(false);
    p.front(BRAVE); p.dictate();
    assert_eq!(p.log, [Effect::HexStart, Effect::HexStopAndPaste]);
    p.front("com.apple.mail"); p.hold(1.0, THUMB);
    assert_eq!(p.keys(), [""; 0]);
    p.front(BRAVE); p.hold(0.4, up("tp")); p.hold(1.0, THUMB);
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
    for bad in ["[everywhere]\n\"swipe up\" = \"scroll\"", "[everywhere]\n\"swipe up\" = \"record\"", "[everywhere]\nwave = \"send\"",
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
    let (own, _) = record(Parts::OneHand, Kind::Hold, &[], |_, _| hands(up("ip"), None));
    let mut c = Config { practice: false, custom: vec![own], ..Config::default() };
    c.everywhere.insert(Gesture::Custom(1), "repeat cmd+k".parse().unwrap());
    c.save(&path).unwrap();
    assert_eq!(Config::load(&path).unwrap(), c);
    std::fs::write(&path, "nope = [").unwrap();
    assert!(Config::load(&path).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn older_settings_gain_the_new_gestures_once() {
    let c = Config::parse("[everywhere]\n\"thumbs up\" = \"keys cmd+k\"").unwrap();
    assert_eq!(c.everywhere.get(&Gesture::Chin), Some(&Action::Record));
    let c = Config::parse("version = 1\n[everywhere]\n\"thumbs up\" = \"keys cmd+k\"").unwrap();
    assert_eq!(c.everywhere.len(), 1);
}

#[test]
fn shortcuts() {
    let c = keys::parse("Shift+Command+K").unwrap();
    assert_eq!((c.text().as_str(), c.symbols().as_str(), c.code), ("shift+cmd+k", "⇧⌘K", 40));
    assert!(keys::parse("cmd").is_err() && keys::parse("a+b").is_err());
}

#[test]
fn trial_scores_hits_misses_and_timeouts() {
    let mut t = Trial::new("x", &Method::ALL, 16, Rng(7));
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
            t.on_event(Event::Do(Gesture::Chin), now);
            continue;
        }
        let e = match v.title.as_str() {
            "Swipe left" => go(Gesture::SwipeLeft), "Swipe right" => go(Gesture::SwipeRight),
            "Swipe up, then hold still" => go(Gesture::SwipeUp), "Swipe down, then hold still" => go(Gesture::SwipeDown),
            "Two fingers: scroll up" => Some(Event::Scroll(1.0)), "Two fingers: scroll down" => Some(Event::Scroll(-1.0)),
            "Hold up one finger" => go(Gesture::One), "Hold up three fingers" => go(Gesture::Four), // wrong on purpose
            "Thumbs up and hold" => go(Gesture::ThumbsUp), "Thumbs down and hold" => go(Gesture::ThumbsDown),
            "Finger on your chin" => go(Gesture::Chin), "Quick pinch" => Some(Event::Click(1)),
            "Pinch and move" => Some(Event::Grab), "Pinch, then flick your ring finger" => Some(Event::Click(1)), "Both palms" => go(Gesture::BothPalms), _ => None, // the curl times out
        };
        if let Some(e) = e { t.on_event(e, now); }
    }
    let misses: Vec<_> = t.rows.iter().filter(|r| !r.hit).map(|r| r.got.as_str()).collect();
    assert_eq!(t.rows.len(), 48);
    assert_eq!(misses.len(), 2);
    assert!(misses.contains(&"four fingers") && misses.contains(&"nothing"));
    let s = summarize(&t.rows);
    assert_eq!(s.iter().map(|s| s.result.as_str()).collect::<Vec<_>>(), ["14 of 16 (88%)", "16 of 16 (100%)", "16 of 16 (100%)"]);
}
