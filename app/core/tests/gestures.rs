use gesture_core::{config::*, controller::*, custom::*, keys, poses::*, recognizer::*};

const ASPECT: f32 = 4.0 / 3.0;
const BROWSER: &str = "com.example.browser";
/// Stands in for any app with its own setup: number gestures pick a tab or conversation by shortcut.
const APP: &str = "com.example.app";

/// A drawn upright hand. `fingers` lists the raised ones: t, i, m, r, p.
#[derive(Clone, Copy)]
struct H { fingers: &'static str, x: f32, y: f32, size: f32, pinch: bool, thumb: bool, /** upside down */ down: bool, /** pinky tip on the pinch */ touch: bool, /** middle tip on the pinch */ middle: bool, /** every fingertip on the thumb */ bunch: bool, /** palm to the floor, fingers towards the camera */ level: bool, /** index pointing at the camera, leaning this far (down positive), the rest curled */ point: Option<f32>, /** thumb pointing to your left */ left: bool, /** little finger drifting partly out of a curl */ loose: bool, /** a pinch held with the fingers arched over */ arch: bool }
const PALM: H = H { fingers: "timrp", x: 0.5, y: 0.6, size: 0.2, pinch: false, thumb: false, down: false, touch: false, middle: false, bunch: false, level: false, point: None, left: false, loose: false, arch: false };
const LEVEL: H = H { level: true, ..PALM };
fn level_at(x: f32, y: f32) -> H { H { x, y, ..LEVEL } }
const BUNCH: H = H { fingers: "", bunch: true, ..PALM };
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
        let thumb = if self.left { [(-0.3, 0.2), (-0.6, 0.1), (-0.9, 0.05), (-1.2, 0.0)] }
            else if self.thumb { [(-0.3, 0.1), (-0.4, -0.4), (-0.4, -0.9), (-0.4, -1.3)] }
            else if self.fingers.contains('t') { [(-0.3, 0.3), (-0.5, 0.1), (-0.75, -0.1), (-1.0, -0.3)] }
            else { [(-0.3, 0.3), (-0.4, 0.1), (-0.3, -0.1), (-0.1, -0.2)] };
        p[1..5].copy_from_slice(&thumb);
        if self.pinch {
            p[6] = (-0.45, -0.85); p[7] = (-0.6, -0.9); p[8] = (-0.65, -0.75);
            p[3] = (-0.6, -0.4); p[4] = (-0.65, -0.68);
            if self.touch { p[19] = (-0.3, -0.6); p[20] = (-0.6, -0.72) }
            if self.middle { p[11] = (-0.4, -0.8); p[12] = (-0.62, -0.7) }
        }
        if self.pinch && self.arch {
            // Arched over, the pinch comes in towards the wrist and the other fingers bend.
            (p[6], p[7], p[8]) = ((-0.45, -0.6), (-0.6, -0.5), (-0.58, -0.3));
            (p[3], p[4]) = ((-0.55, -0.1), (-0.6, -0.28));
            for n in 1..4 { for (k, dy) in [-0.5, -0.85, -0.95, -0.9].into_iter().enumerate() { p[5 + 4 * n + k].1 = dy } }
        }
        if self.bunch {
            let tips = [(-0.2, -1.05), (-0.12, -1.1), (-0.05, -1.08), (0.02, -1.02)];
            for (n, tip) in tips.into_iter().enumerate() {
                let k = 5 + 4 * n;
                (p[k + 1], p[k + 2], p[k + 3]) = ((p[k].0, -0.75), ((p[k].0 + tip.0) / 2.0, -0.95), tip);
            }
            p[1..5].copy_from_slice(&[(-0.3, 0.3), (-0.45, 0.0), (-0.35, -0.5), (-0.1, -1.0)]);
        }
        if self.point.is_some_and(f32::is_nan) {
            // NAN is aimed straight at the camera: barely any finger shows, its tip just past the knuckle.
            (p[6], p[7], p[8]) = ((-0.35, -0.55), (-0.4, -0.6), (-0.45, -0.62));
        } else if let Some(lean) = self.point {
            // Seen end on, the finger is short; it shows only by how far it leans.
            (p[6], p[7], p[8]) = ((-0.5, -0.5 + 0.4 * lean), (-0.65, -0.5 + 0.7 * lean), (-0.75, -0.5 + lean));
        }
        if self.loose { (p[19], p[20]) = ((0.33, -0.85), (0.35, -0.95)) }
        if self.level { for q in &mut p { q.1 = 0.5 + 0.3 * (q.1 - 0.5) } }
        let flip = if self.down { -1.0 } else { 1.0 };
        Hand::new(&p.map(|(x, y)| (1.0 - (self.x + x * self.size / ASPECT), self.y + flip * y * self.size)), ASPECT, Pose::None)
    }
}

/// Finger on the chin of `face(0.0)`.
const CHIN: H = H { fingers: "i", x: 0.545, y: 0.88, ..PALM };

fn face_with(turn: f32, expressions: Vec<f32>) -> Face {
    let mut p = vec![(0.5f32, 0.4f32); 478];
    (p[10], p[152]) = ((0.5, 0.2), (0.5, 0.6));
    (p[234], p[454]) = ((0.62, 0.4), (0.38, 0.4));
    (p[33], p[263]) = ((0.56, 0.35), (0.44, 0.35));
    p[1] = (0.5 - 0.12 * turn, 0.42);
    // Drawn hands are held out in front, so they look over 0.6 of the face's height, as recorded at a desk.
    // At half of it, a hand by the face would be resting on it.
    for q in &mut p { *q = (0.5 + 0.8 * (q.0 - 0.5), 0.6 + 0.8 * (q.1 - 0.6)) }
    Face::new(&p, expressions, ASPECT).unwrap()
}
fn face(turn: f32) -> Face { face_with(turn, vec![0.0; 52]) }
/// As recorded at a desk: a hand held out in front looks about 0.7 of the face's height. `face` is larger, so
/// a hand over it is as far from the camera as the face, touching it.
fn face_behind(bob: f32) -> Face {
    let mut f = face(0.0);
    let c = (0.5 * ASPECT, 0.35);
    for p in &mut f.pts { *p = (c.0 + 0.875 * (p.0 - 0.5 * ASPECT), c.1 + 0.875 * (p.1 - 0.44) + bob) }
    f.height *= 0.875;
    f
}

/// Plays hands to a controller at 30 fps, acting as the Mac: Hex always hears "hello there".
struct Player { face: Option<Face>, scene: Scene, c: Controller, now: f64, events: Vec<Event>, log: Vec<Effect>, front: String }

impl Player {
    fn new() -> Player {
        // Finger counts keep their own gestures here; scrolling has its own tests.
        let mut config = Config::default();
        config.controls.scroll_with = ScrollWith::Off;
        config.apps.push(new_app(BROWSER, "Browser", starter("browser")));
        let mut app = new_app(APP, "App", None);
        for (g, a) in [(Gesture::One, "keys cmd+1"), (Gesture::Two, "keys cmd+2"), (Gesture::SwipeLeft, "keys alt+up"), (Gesture::SwipeRight, "keys alt+down")] {
            app.gestures.insert(g, a.parse().unwrap());
        }
        config.apps.push(app);
        let mut c = Controller::new(config);
        c.set_front_app(APP, "App");
        Player { face: Some(face(0.0)), scene: Scene::default(), c, now: 100.0, events: vec![], log: vec![], front: APP.into() }
    }
    fn awake() -> Player {
        let mut p = Player::new();
        p.hold(1.2, PALM);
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
    fn main_events(&self) -> Vec<Event> { self.events.iter().filter(|e| !matches!(e, Event::Move(..) | Event::Look(_))).copied().collect() }
    fn carry_out(&mut self, effects: Vec<Effect>) {
        for e in effects {
            let reply = match &e {
                Effect::Sound(_) => continue,
                Effect::DictateStart => Some(Reply::DictateStarted(Ok(()))),
                Effect::DictateStop => Some(Reply::Pasted(Ok(()))),
                Effect::OpenApp(b) => { let b = b.clone(); self.front(&b); None }
                _ => None,
            };
            self.log.push(e);
            if let Some(r) = reply { let more = self.c.on_reply(r); self.carry_out(more) }
        }
    }
    fn hold(&mut self, seconds: f64, h: H) { for _ in 0..(seconds * 30.0).round() as i32 { self.step(Some(h)) } }
    fn gone(&mut self, seconds: f64) { for _ in 0..(seconds * 30.0).round() as i32 { self.step(None) } }
    fn slide(&mut self, seconds: f64, a: (f32, f32), b: (f32, f32)) { self.slide_as(PALM, seconds, a, b) }
    fn slide_as(&mut self, h: H, seconds: f64, a: (f32, f32), b: (f32, f32)) {
        let n = (seconds * 30.0).round() as i32;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            self.step(Some(H { x: a.0 + (b.0 - a.0) * t, y: a.1 + (b.1 - a.1) * t, ..h }));
        }
    }
    fn dictate(&mut self) { self.hold(1.2, CHIN); self.hold(0.8, up("tp")) }
    fn keys(&self) -> Vec<&str> { self.log.iter().filter_map(|e| if let Effect::Keys(k) = e { Some(k.as_str()) } else { None }).collect() }
}

#[test]
fn poses_at_any_distance() {
    for size in [0.1, 0.2, 0.3] {
        // Three fingers isn't a gesture, and four (thumb tucked) is still an open hand.
        for (h, want) in [(PALM, Pose::Palm), (up("imrp"), Pose::Palm), (up("imr"), Pose::None), (up("im"), Pose::Two),
                          (up("i"), Pose::One), (FIST, Pose::Fist), (THUMB, Pose::Thumb), (PINCH, Pose::Pinch), (BUNCH, Pose::Bunch)] {
            assert_eq!(H { size, ..h }.hand().pose, want, "size {size}");
        }
    }
}

#[test]
fn only_a_still_palm_wakes() {
    let mut p = Player::new();
    p.hold(0.3, PALM); p.gone(1.0);
    for h in [FIST, up("i"), THUMB, PINCH] { p.hold(1.0, h); p.gone(0.5) }
    p.slide(1.5, (0.1, 0.6), (0.9, 0.6)); p.gone(0.5);
    assert_eq!(p.events, []);
    p.hold(1.2, PALM);
    assert_eq!(p.events, [Event::Wake]);
    p.gone(60.0); // stays on
    assert_eq!(p.events, [Event::Wake]);
}

#[test]
fn swipes_fire_once_and_ignore_the_return() {
    for (end, want) in [((0.25, 0.5), Gesture::SwipeLeft), ((0.75, 0.5), Gesture::SwipeRight),
                        ((0.5, 0.2), Gesture::SwipeUp), ((0.5, 0.8), Gesture::SwipeDown)] {
        // Up and down are done with a level hand, palm to the floor.
        let h = if end.0 == 0.5 { LEVEL } else { PALM };
        let mut p = Player::awake();
        p.face = Some(face_behind(0.0));
        p.hold(0.5, H { x: 0.5, y: 0.5, ..h }); p.slide_as(h, 0.25, (0.5, 0.5), end); p.hold(0.25, H { x: end.0, y: end.1, ..h });
        p.slide_as(h, 0.3, end, (0.5, 0.5)); p.hold(0.3, H { x: 0.5, y: 0.5, ..h });
        assert_eq!(p.main_events().into_iter().filter(|e| !matches!(e, Event::End(_))).collect::<Vec<_>>(), [Event::Do(want)]);
    }
}

#[test]
fn lowering_the_hand_or_walking_is_not_a_swipe() {
    let mut p = Player::awake();
    p.hold(0.5, at(0.5, 0.5)); p.slide(0.25, (0.5, 0.5), (0.5, 1.0)); p.gone(1.0);
    p.hold(0.5, at(0.5, 0.5));
    for k in 0..120 {
        let t = k as f32 / 30.0;
        p.step(Some(at(0.5 + 0.03 * (6.0 * t).sin(), 0.5 + 0.04 * (12.0 * t).sin())));
    }
    assert_eq!(p.events, []);
}

#[test]
fn pick_dictate_then_thumbs_up_presses_return() {
    // Dictation pastes into the picked conversation's box, like dictating by hand; thumbs up then presses Return there.
    let mut p = Player::awake();
    p.hold(0.7, up("im")); p.dictate();
    assert_eq!(p.log, [Effect::Keys("cmd+2".into()), Effect::DictateStart, Effect::DictateStop]);
    p.hold(1.0, THUMB);
    assert_eq!(p.keys(), ["cmd+2", "return"], "{:?}", p.log);
}

#[test]
fn finger_on_chin_records_until_it_leaves() {
    let mut p = Player::awake();
    p.hold(3.0, CHIN);
    for _ in 0..10 { p.hold(0.2, H { x: 0.8, ..CHIN }); p.hold(0.3, CHIN) } // wobbles
    p.gone(0.3); p.hold(0.5, CHIN);
    assert_eq!(p.log, [Effect::DictateStart]);
    p.gone(1.2);
    assert_eq!(p.log, [Effect::DictateStart, Effect::DictateStop]);
    // Held somewhere else, one finger is just one finger.
    p.log.clear(); p.hold(0.7, H { y: 0.6, x: 0.8, ..CHIN });
    assert_eq!(p.log, [Effect::Keys("cmd+1".into())]);
    // Nothing happens while asleep, and a touch is too short to keep.
    let mut p = Player::new();
    p.hold(2.0, CHIN);
    assert_eq!(p.log, []);
    let mut p = Player::awake();
    p.hold(0.45, CHIN); p.gone(1.5);
    assert_eq!(p.log, [Effect::DictateStart, Effect::DictateStop]); // 0.8 s grace counts as held
}

#[test]
fn fist_from_the_chin_discards_but_lowering_the_hand_does_not() {
    let mut p = Player::awake();
    p.hold(1.0, CHIN); p.hold(1.0, H { fingers: "", ..CHIN });
    assert_eq!(p.log, [Effect::DictateStart, Effect::DictateCancel]);
    p.log.clear(); p.hold(0.5, up("tp")); p.hold(1.0, CHIN);
    for k in 0..12 { p.step(Some(H { fingers: "", y: 0.88 + 0.03 * k as f32, ..CHIN })) }
    p.gone(1.0);
    assert_eq!(p.log, [Effect::DictateStart, Effect::DictateStop], "{:?}", p.main_events());
}

#[test]
fn only_a_curled_palm_turns_it_off() {
    let mut p = Player::awake();
    p.hold(0.5, up("im")); p.hold(1.5, FIST); p.gone(0.5); p.hold(1.0, FIST); p.gone(30.0);
    assert!(p.c.rec.awake);
    p.hold(0.6, PALM); p.hold(0.1, up("im")); p.hold(0.7, FIST);
    assert_eq!(p.events.last(), Some(&Event::Sleep));
    assert!(!p.c.rec.awake);
    // Relaxing into a fist after a swipe isn't turning it off.
    let mut p = Player::awake();
    p.hold(0.5, at(0.5, 0.5)); p.slide(0.25, (0.5, 0.5), (0.8, 0.5)); p.hold(0.15, at(0.8, 0.5)); p.hold(1.0, H { fingers: "", ..at(0.8, 0.5) });
    assert!(p.c.rec.awake);
}

#[test]
fn looking_away_pauses() {
    let mut p = Player::awake();
    p.face = Some(face(0.8)); p.gone(1.0);
    assert_eq!(p.c.view().title, "Paused");
    p.hold(1.0, up("im"));
    p.face = None; p.hold(2.0, up("im")); // turned so far the face is lost
    assert_eq!(p.log, []);
    p.face = Some(face(0.1)); p.gone(0.2); p.hold(0.8, up("im"));
    assert_eq!(p.log, [Effect::Keys("cmd+2".into())]);
    // Never mid-dictation, and never just because the face can't be seen.
    p.log.clear(); p.gone(0.5); p.face = Some(face(0.0)); p.hold(1.0, CHIN); p.face = Some(face(0.8)); p.hold(0.3, CHIN);
    assert!(p.c.is_recording());
    let mut p = Player::awake();
    p.face = None; p.gone(5.0); p.hold(0.8, up("im"));
    assert_eq!(p.log, [Effect::Keys("cmd+2".into())]);
}

#[test]
fn pinch_moves_the_cursor_and_a_quick_pinch_does_nothing() {
    let pinch = |x: f32, y: f32| H { x, y, ..PINCH };
    let mut p = Player::awake();
    p.hold(0.2, PINCH); p.hold(0.4, PALM);
    assert_eq!(p.log, []);
    p.events.clear();
    p.hold(0.3, PINCH);
    for k in 0..30 { p.step(Some(pinch(0.5 + 0.005 * k as f32, 0.6))) }
    p.hold(0.5, pinch(0.645, 0.6)); p.hold(0.4, H { x: 0.645, ..PALM });
    assert_eq!(p.main_events(), [Event::Grab, Event::Release]);
    let (x, y) = p.log.iter().fold((0.0, 0.0), |s, e| if let Effect::MoveCursor { x, y, dragging: false } = e { (s.0 + x, s.1 + y) } else { s });
    assert!(x > 150.0 && y.abs() < 2.0, "{x} {y}");
    // A long still pinch is neither, and curling into a fist isn't a click.
    p.log.clear(); p.hold(1.5, PINCH); p.hold(0.4, PALM); p.hold(0.15, PINCH); p.hold(0.3, FIST);
    assert!(!p.log.iter().any(|e| matches!(e, Effect::Click(_))), "{:?}", p.log);
}

#[test]
fn touching_the_pinky_to_the_pinch_clicks() {
    let pinch = |x: f32, touch: bool| H { x, touch, fingers: "mr", ..PINCH };
    let mut p = Player::awake();
    p.hold(0.3, pinch(0.5, false));
    for k in 0..15 { p.step(Some(pinch(0.5 + 0.01 * k as f32, false))) }
    let moved = p.log.len();
    assert!(p.log.iter().any(|e| matches!(e, Effect::MoveCursor { .. })), "{:?}", p.log);
    // One touch is one click, however long; the cursor stays put meanwhile.
    p.hold(0.5, pinch(0.64, true)); p.hold(0.3, pinch(0.64, false));
    assert_eq!(p.log[moved..], [Effect::Click(1)], "{:?}", &p.log[moved..]);
    p.hold(0.1, pinch(0.64, true)); p.hold(0.3, pinch(0.64, false));
    assert_eq!(p.log.last(), Some(&Effect::Click(2)));
    // A pinch that starts touching doesn't click until touched again.
    let mut p = Player::awake();
    p.hold(0.7, pinch(0.5, true)); p.hold(0.4, PALM);
    assert_eq!(p.log, []);
    p.hold(0.4, pinch(0.5, false)); p.hold(0.15, pinch(0.5, true)); p.hold(0.3, pinch(0.5, false)); p.hold(0.4, PALM);
    assert_eq!(p.log, [Effect::Click(1)]);
}

#[test]
fn flicking_a_finger_clicks_while_pinching() {
    let pinch = |x: f32, fingers: &'static str| H { x, fingers, ..PINCH };
    let mut p = Player::awake();
    configure(&mut p, |c| c.click_finger = ClickFinger::Ring);
    p.hold(0.3, pinch(0.5, "mrp"));
    for k in 0..15 { p.step(Some(pinch(0.5 + 0.01 * k as f32, "mrp"))) }
    let moved = p.log.len();
    p.hold(0.2, pinch(0.64, "mp")); p.hold(0.3, pinch(0.64, "mrp"));
    assert_eq!(p.log[moved..], [Effect::Click(1)], "{:?}", &p.log[moved..]);
    p.hold(0.15, pinch(0.64, "mp")); p.hold(0.4, pinch(0.64, "mrp"));
    assert_eq!(p.log.last(), Some(&Effect::Click(2)));
    // Folding it for good is a new grip, not a click.
    p.log.clear(); p.hold(1.5, pinch(0.64, "mp")); p.hold(0.4, pinch(0.64, "mrp")); p.hold(0.4, PALM);
    assert!(!p.log.iter().any(|e| matches!(e, Effect::Click(_))), "{:?}", p.log);
    // Works with the fingers curled too.
    let mut p = Player::awake();
    configure(&mut p, |c| c.click_finger = ClickFinger::Ring);
    p.hold(0.4, pinch(0.5, "")); p.hold(0.15, pinch(0.5, "r")); p.hold(0.4, pinch(0.5, "")); p.hold(0.4, PALM);
    assert_eq!(p.log, [Effect::Click(1)]);
}

fn configure(p: &mut Player, change: impl FnOnce(&mut Config)) { let mut c = p.c.config.clone(); change(&mut c); p.c.set_config(c) }

#[test]
fn gestures_can_be_switched_off_or_timed() {
    let mut p = Player::awake();
    configure(&mut p, |c| { c.tweaks.insert(Gesture::Two, Tweak { off: true, ..Tweak::default() });
                            c.tweaks.insert(Gesture::One, Tweak { hold: Some(1.2), ..Tweak::default() }); });
    p.hold(1.5, up("im")); p.hold(0.3, up("tp")); p.hold(0.9, up("i")); p.hold(0.3, up("tp"));
    assert_eq!(p.log, []);
    p.hold(1.4, up("i"));
    assert_eq!(p.log, [Effect::Keys("cmd+1".into())]);
}

#[test]
fn your_version_of_a_built_in_gesture() {
    // A sideways thumbs up, recorded as middle and little finger here because it's easy to draw.
    let (mut c, notes) = record(Parts::OneHand, Kind::Hold, &[], |_, _| hands(up("mp"), None));
    c.replaces = Some(Gesture::ThumbsUp);
    assert!(notes.is_empty());
    let mut p = Player::awake();
    configure(&mut p, |cfg| cfg.custom = vec![c]);
    p.front(BROWSER); p.hold(1.2, up("mp"));
    assert_eq!(p.keys(), ["return"]);
    configure(&mut p, |cfg| { cfg.tweaks.insert(Gesture::ThumbsUp, Tweak { only_mine: true, ..Tweak::default() }); });
    p.log.clear(); p.hold(0.4, up("tp")); p.hold(1.5, THUMB);
    assert_eq!(p.log, []);
}

#[test]
fn other_gestures_can_turn_on_and_move_the_cursor() {
    let mut p = Player::new();
    configure(&mut p, |c| { c.controls.turn_on = Some(Gesture::ThumbsUp); c.controls.cursor = Some(Gesture::Two); });
    p.hold(1.5, PALM);
    assert!(!p.c.rec.awake);
    p.hold(1.5, THUMB); p.hold(0.5, up("tp"));
    assert_eq!((p.events.first(), p.log.len()), (Some(&Event::Wake), 0)); // and thumbs up didn't also send
    p.hold(0.5, H { y: 0.6, ..up("im") });
    for k in 0..20 { p.step(Some(H { x: 0.5 + 0.01 * k as f32, ..up("im") })) }
    p.hold(0.4, up("tp"));
    assert!(p.log.iter().any(|e| matches!(e, Effect::MoveCursor { .. })) && !p.log.iter().any(|e| matches!(e, Effect::Keys(k) if k.starts_with("cmd+"))));
    // Any gesture can turn it off instead of curling a palm.
    configure(&mut p, |c| { c.controls.curl_off = false; c.everywhere.insert(Gesture::ThumbsDown, Action::TurnOff); });
    p.hold(0.6, PALM); p.hold(0.7, FIST);
    assert!(p.c.rec.awake);
    p.hold(0.3, up("tp")); p.hold(1.2, H { thumb: true, down: true, ..FIST });
    assert!(!p.c.rec.awake);
}

#[test]
fn modifier_hand_changes_what_gestures_do() {
    let mut p = Player::awake();
    p.front(BROWSER); p.gone(0.5);
    configure(&mut p, |c| { c.apps[0].modified.insert(Gesture::One, "keys cmd+t".parse().unwrap()); });
    p.hold2(0.4, H { x: 0.3, ..up("tp") }, H { x: 0.75, ..FIST }); p.hold2(0.9, H { x: 0.3, ..up("i") }, H { x: 0.75, ..FIST });
    assert_eq!(p.keys(), ["cmd+t"]);
    p.gone(0.6); p.hold(0.9, H { x: 0.3, ..up("i") });
    assert_eq!(p.keys(), ["cmd+t", "cmd+l"]);
    // Nothing set with the modifier means nothing happens, rather than the plain action.
    p.log.clear(); p.hold2(0.4, H { x: 0.3, ..up("tp") }, H { x: 0.75, ..FIST }); p.hold2(0.9, H { x: 0.3, ..up("imr") }, H { x: 0.75, ..FIST });
    assert_eq!(p.log, []);
}

#[test]
fn finger_counts_wait_for_a_still_hand() {
    let two = |x: f32, y: f32| H { x, y, ..up("im") };
    let mut p = Player::awake();
    // Wandering about with two fingers up is on its way somewhere, not a gesture.
    for k in 0..45 { let t = k as f32 / 30.0; p.step(Some(two(0.5 + 0.08 * (3.0 * t).sin(), 0.5 + 0.08 * (2.0 * t).cos()))) }
    assert!(!p.events.contains(&Event::Do(Gesture::Two)), "{:?}", p.main_events());
    // Holding still, it counts.
    p.hold(0.7, two(0.5, 0.5));
    assert!(p.events.contains(&Event::Do(Gesture::Two)), "{:?}", p.main_events());
}

#[test]
fn finger_counts_need_an_upright_flat_hand() {
    let mut p = Player::awake();
    // Tilted well over, as at the end of a sweep.
    let tilted = |h: H| { let mut hand = h.hand(); let w = hand.pts[0];
        for q in &mut hand.pts { let (dx, dy) = (q.0 - w.0, q.1 - w.1); *q = (w.0 + 0.7 * dx - 0.7 * dy, w.1 + 0.7 * dx + 0.7 * dy) } hand };
    for _ in 0..30 { p.scene = Scene::of_hand(Some(tilted(up("im")))); p.now += 1.0 / 30.0; let e = p.c.rec.update(&p.scene, p.now); p.events.extend(e) }
    assert!(!p.events.contains(&Event::Do(Gesture::Two)), "{:?}", p.main_events());
    assert!(up("imrp").hand().upright_and_flat() && !tilted(up("imrp")).upright_and_flat());
}

#[test]
fn a_swipe_with_four_fingers_is_only_a_swipe() {
    let four = |x: f32| H { x, ..up("imrp") };
    let mut p = Player::awake();
    p.face = Some(face_behind(0.0));
    p.gone(0.5); p.hold(0.3, four(0.3));
    for k in 1..=8 { p.step(Some(four(0.3 + 0.3 * k as f32 / 8.0))) }
    p.hold(1.0, four(0.6));
    assert_eq!(p.main_events(), [Event::Do(Gesture::SwipeRight)]);
}

#[test]
fn a_curved_hand_still_swipes() {
    // Sweeping, the hand curls and tilts so it reads as other shapes partway.
    let mut p = Player::awake();
    p.face = Some(face_behind(0.0));
    p.gone(0.5); p.hold(0.4, at(0.3, 0.6));
    for k in 1..=8 {
        let fingers = if (3..=6).contains(&k) { "im" } else { "timrp" };
        p.step(Some(H { x: 0.3 + 0.3 * k as f32 / 8.0, fingers, ..PALM }));
    }
    p.hold(0.5, at(0.6, 0.6));
    assert_eq!(p.main_events(), [Event::Do(Gesture::SwipeRight)]);
    // Raising two fingers at rest, then moving, isn't a swipe.
    let mut p = Player::awake();
    p.gone(0.5); p.hold(0.4, at(0.3, 0.6)); p.hold(0.4, H { x: 0.3, ..up("im") });
    for k in 1..=8 { p.step(Some(H { x: 0.3 + 0.3 * k as f32 / 8.0, ..up("im") })) }
    assert!(!p.main_events().iter().any(|e| matches!(e, Event::Do(Gesture::SwipeRight))), "{:?}", p.main_events());
}

#[test]
fn swipes_work_while_walking() {
    let mut p = Player::awake();
    p.gone(0.5);
    let mut k = 0;
    let mut walk = |p: &mut Player, x: f32| {
        let bob = (12.0 * k as f32 / 30.0).sin();
        k += 1;
        p.face = Some(face_behind(0.02 * bob));
        p.step(Some(H { x, y: 0.6 + 0.03 * bob, ..PALM }));
    };
    for _ in 0..60 { walk(&mut p, 0.3) }
    for i in 1..=8 { walk(&mut p, 0.3 + 0.3 * i as f32 / 8.0) }
    for _ in 0..20 { walk(&mut p, 0.6) }
    assert!(p.main_events().contains(&Event::Do(Gesture::SwipeRight)), "{:?}", p.main_events());
}

#[test]
fn fist_and_swipe_moves_between_desktops() {
    let mut p = Player::awake();
    let fist = H { x: 0.85, ..FIST };
    p.hold2(0.6, H { x: 0.15, ..PALM }, fist);
    for k in 0..=8 { p.step2(Some(H { x: 0.15 + 0.3 * k as f32 / 8.0, ..PALM }), Some(fist)) }
    p.hold2(0.5, H { x: 0.45, ..PALM }, fist);
    assert_eq!(p.keys(), [next_desktop()], "{:?}", p.log);
    #[cfg(target_os = "macos")] assert_eq!(gesture_core::controller::describe(&"keys ctrl+right".parse().unwrap()), "next desktop");
    // Arrows are sent the way a real keyboard sends them, or macOS ignores them for desktops.
    #[cfg(target_os = "macos")] assert_ne!(keys::parse("ctrl+right").unwrap().special_flags(), 0);
    assert_eq!(keys::parse("cmd+k").unwrap().special_flags(), 0);
}

#[test]
fn combos() {
    let mut p = Player::awake();
    p.front(BROWSER);
    configure(&mut p, |c| c.combos.push(Combo { first: Gesture::One, then: Gesture::ThumbsDown, action: "keys cmd+w".parse().unwrap() }));
    p.hold(0.7, up("i")); p.hold(0.2, up("tp")); p.hold(1.0, H { down: true, ..THUMB }); p.hold(0.3, up("tp"));
    assert_eq!(p.keys(), ["cmd+w"]);
    // On its own, the first gesture still does its usual thing, just a moment later.
    p.hold(0.7, up("i")); p.hold(1.0, up("tp"));
    assert_eq!(p.keys(), ["cmd+w"]);
    p.hold(1.0, up("tp"));
    assert_eq!(p.keys(), ["cmd+w", "cmd+l"]);
}

/// Pinch for `seconds`, the head rocking by `head` and the hand by `hand` (frame heights, about twice a
/// second, a little to the side too), the hand drifting right. How far the cursor goes up and down.
fn rock(p: &mut Player, seconds: f32, head: f32, hand: f32, last: f32) -> f32 {
    let frames = (seconds * 30.0) as usize;
    let mut up_down = 0.0;
    for k in 0..frames {
        let t = k as f32 / 30.0;
        let (bob, side) = ((12.0 * t).sin(), (6.0 * t).sin());
        let mut f = face(0.0);
        for pt in &mut f.pts { pt.1 += head * bob; pt.0 += 0.5 * head * side }
        p.face = Some(f);
        let before = p.log.len();
        p.step(Some(H { x: 0.5 + 0.002 * k as f32 + 0.5 * hand * side, y: 0.6 + hand * bob, ..PINCH }));
        if t >= seconds - last {
            up_down += p.log[before..].iter().filter_map(|e| if let Effect::MoveCursor { y, .. } = e { Some(y.abs()) } else { None }).sum::<f32>();
        }
    }
    up_down
}

#[test]
fn steadying_takes_out_the_rocking_of_walking() {
    let walk = |steady: bool| {
        let mut p = Player::awake();
        configure(&mut p, |c| c.controls.steady_walk = steady);
        p.hold(0.4, PINCH);
        rock(&mut p, 5.0, 0.02, 0.025, 2.5)
    };
    let (with, without) = (walk(true), walk(false));
    assert!(with < 0.3 * without, "steadied {with}, unsteadied {without}");
}

#[test]
fn moving_your_head_alone_doesnt_move_the_cursor() {
    // Rocking to music with the hand still: nothing for the hand to share.
    let mut p = Player::awake();
    p.hold(0.4, PINCH);
    let nodding = rock(&mut p, 4.0, 0.02, 0.0, 4.0);
    // Leaning in once, standing on the spot.
    let mut q = Player::awake();
    q.hold(0.4, PINCH);
    for k in 0..45 {
        let mut f = face(0.0);
        for pt in &mut f.pts { pt.1 += 0.002 * k as f32 }
        q.face = Some(f);
        q.step(Some(PINCH));
    }
    assert!(!q.log.iter().any(|e| matches!(e, Effect::MoveCursor { .. })), "{:?}", q.log);
    assert!(nodding < 5.0, "{nodding}");
}

#[test]
fn second_pinch_drags_or_zooms() {
    let pinch = |x: f32| H { x, ..PINCH };
    let mut p = Player::awake();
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
fn an_arched_pinch_keeps_hold_of_the_cursor() {
    // Holding the cursor a while, the fingers arch over. It's still the same pinch.
    let pinch = |x: f32, arch: bool| H { x, arch, ..PINCH };
    let mut p = Player::awake();
    p.hold(0.4, pinch(0.3, false));
    for k in 0..15 { p.step(Some(pinch(0.3 + 0.004 * k as f32, false))) }
    let before = p.log.len();
    for k in 0..45 { p.step(Some(pinch(0.36 + 0.004 * k as f32, true))) }
    let moves = p.log[before..].iter().filter(|e| matches!(e, Effect::MoveCursor { .. })).count();
    assert!(moves > 30, "moved {moves} times: {:?}", p.main_events());
    assert!(!p.main_events().contains(&Event::Release), "{:?}", p.main_events());
    // A fist is still a fist, and starting from one doesn't grab the cursor.
    let mut q = Player::awake();
    q.hold(1.0, FIST);
    assert!(!q.main_events().contains(&Event::Grab), "{:?}", q.main_events());
}

#[test]
fn a_resting_second_hand_never_freezes_the_cursor() {
    // The other hand curled on the treadmill rail can look like a pinch. Moving the cursor hand
    // alone isn't a drag or a zoom, so the cursor carries on.
    let pinch = |x: f32| H { x, ..PINCH };
    let mut p = Player::awake();
    p.hold(0.4, pinch(0.3));
    for k in 0..15 { p.step(Some(pinch(0.3 + 0.004 * k as f32))) }
    let moves = |p: &Player, from: usize| p.log[from..].iter().filter(|e| matches!(e, Effect::MoveCursor { .. })).count();
    let before = p.log.len();
    for k in 0..45 { p.step2(Some(pinch(0.36 + 0.004 * k as f32)), Some(pinch(0.85))) }
    assert!(moves(&p, before) > 15, "moved {} times: {:?}", moves(&p, before), p.main_events());
    assert!(!p.log.iter().any(|e| matches!(e, Effect::Keys(_) | Effect::MouseDown)), "no zoom or drag: {:?}", p.log);
    // The other hand flickering in and out of view doesn't freeze it either.
    let before = p.log.len();
    for k in 0..45 { p.step2(Some(pinch(0.54 - 0.004 * k as f32)), (k % 10 < 3).then_some(pinch(0.85))) }
    assert!(moves(&p, before) > 15, "moved {} times: {:?}", moves(&p, before), p.main_events());
}

#[test]
fn both_palms_show_every_gesture() {
    let mut p = Player::awake();
    p.hold2(0.9, at(0.25, 0.6), at(0.75, 0.6));
    assert!(p.c.view().lines.iter().any(|l| l.0 == "Finger on chin: dictate while held"), "{:?}", p.c.view().lines);
    assert!(p.c.showing_help(), "a hidden panel appears for this");
    p.gone(5.0);
    assert!(p.c.view().lines.len() <= 5 && !p.c.showing_help());
    assert_eq!(p.log, []);
}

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
    // Middle and little finger up isn't one of the built-in ones.
    let (c, notes) = record(Parts::OneHand, Kind::Hold, &[], |n, _| hands(H { size: 0.18 + 0.01 * n as f32, ..up("mp") }, None));
    assert_eq!(notes, [""; 0]);
    for h in [PALM, FIST, THUMB, PINCH, up("i"), up("im"), up("imr"), up("imrp")] { assert!(c.pose_score(&hands(h, None)).unwrap() > 1.0) }
    let mut p = Player::awake();
    let mut cfg = p.c.config.clone();
    cfg.everywhere.insert(Gesture::Custom(1), "record".parse().unwrap());
    cfg.custom = vec![c.clone()];
    p.c.set_config(cfg);
    p.hold(2.0, H { x: 0.3, ..up("mp") }); p.gone(1.0);
    assert_eq!(p.log, [Effect::DictateStart, Effect::DictateStop]);
    // Remaking a built-in one, or the same one again, says so.
    let (_, notes) = record(Parts::OneHand, Kind::Hold, &[], |_, _| hands(up("im"), None));
    assert!(notes[0].contains("two fingers"));
    let (_, notes) = record(Parts::OneHand, Kind::Hold, &[c], |_, _| hands(up("mp"), None));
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
        let mut p = Player::awake();
        let mut cfg = p.c.config.clone();
        cfg.everywhere.insert(Gesture::Custom(1), "keys cmd+k".parse().unwrap());
        cfg.apps.clear(); // only the drawn movement presses keys here, not a swipe along the way
        for g in [Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown] { cfg.everywhere.remove(&g); }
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
fn a_movement_survives_losing_the_hand_in_front_of_your_face() {
    // A swipe to the left whose middle goes missing for 0.4 s, as when the hand crosses the face.
    let swipe = |t: f32| H { x: 0.75 - 0.5 * t.clamp(0.0, 1.0), y: 0.45, ..up("imrp") };
    let missing = |t: f32| (0.35..0.75).contains(&t);
    let (c, _) = record(Parts::OneHand, Kind::Move, &[], |_, t| {
        let t = (t - 0.4) / 1.0;
        if missing(t) { Scene::default() } else { hands(swipe(t), None) }
    });
    let mut p = Player::awake();
    let mut cfg = p.c.config.clone();
    cfg.everywhere.insert(Gesture::Custom(1), "keys cmd+k".parse().unwrap());
    cfg.custom = vec![c.clone()];
    p.c.set_config(cfg);
    p.hold(0.4, swipe(0.0));
    for k in 0..30 { let t = k as f32 / 30.0; if missing(t) { p.step(None) } else { p.step(Some(swipe(t))) } }
    p.gone(0.5);
    assert_eq!(p.keys(), ["cmd+k"], "{:?}", p.log);
}

#[test]
fn return_only_goes_to_the_app_that_got_the_paste() {
    let mut p = Player::awake();
    p.front(BROWSER); p.dictate();
    assert_eq!(p.log, [Effect::DictateStart, Effect::DictateStop]);
    p.front("com.apple.mail"); p.hold(1.0, THUMB);
    assert_eq!(p.keys(), [""; 0]);
    p.front(BROWSER); p.hold(0.4, up("tp")); p.hold(1.0, THUMB);
    assert_eq!(p.keys(), ["return"]);
}

#[test]
fn gestures_follow_the_app_in_front() {
    let mut p = Player::awake();
    p.face = Some(face_behind(0.0));
    configure(&mut p, |c| { c.everywhere.insert(Gesture::SwipeDown, Action::OpenApp(BROWSER.into())); });
    p.hold(0.5, level_at(0.5, 0.5)); p.slide_as(LEVEL, 0.25, (0.5, 0.5), (0.5, 0.8)); p.hold(0.4, level_at(0.5, 0.8));
    assert_eq!(p.log, [Effect::OpenApp(BROWSER.into())]);
    p.hold(1.2, PALM); p.slide(0.25, (0.5, 0.6), (0.8, 0.6)); p.hold(0.3, at(0.8, 0.6)); p.hold(0.7, up("i"));
    assert_eq!(p.keys(), ["ctrl+tab", "cmd+l"]);
    // An app with no setup of its own still gets the shared gestures, and nothing else.
    p.front("com.apple.mail"); p.log.clear(); p.hold(0.7, up("imr"));
    assert_eq!(p.log, []);
}

#[test]
fn config_round_trips_and_rejects_mistakes() {
    let mut c = Config::default();
    c.apps = vec![new_app("com.example.app", "App", None), new_app(BROWSER, "Browser", starter("browser"))];
    c.apps[0].gestures.insert(Gesture::One, Action::Steps(vec![Action::Keys("cmd+k".into()), Action::Type("a, b".into())]));
    c.apps[1].gestures.insert(Gesture::SwipeUp, Action::Nothing);
    let text = toml::to_string_pretty(&c).unwrap();
    assert_eq!(Config::parse(&text).unwrap(), c);
    assert_eq!(c.action(BROWSER, Gesture::SwipeUp), None);
    assert!(c.action("COM.BROWSER.browser", Gesture::SwipeDown).is_some());
    assert_eq!(Config::parse("").unwrap(), Config::default());
    for bad in ["[everywhere]\n\"swipe up\" = \"record\"", "[everywhere]\nwave = \"send\"",
                "[everywhere]\n\"thumbs up\" = \"keys cmd+banana\"", "[everywhere]\n\"thumbs up\" = \"dance\""] {
        assert!(Config::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn steps_read_back_as_written() {
    let a = Action::parse_steps("keys cmd+k; type general, please; keys return").unwrap();
    assert_eq!(a.to_string(), "keys cmd+k; type general, please; keys return");
    assert_eq!(Action::parse_steps(" show gestures ").unwrap(), Action::Help);
    assert!(Action::parse_steps("keys cmd+k; show gestures").is_err() && Action::parse_steps(" ; ").is_err());
}

#[test]
fn a_broken_settings_file_is_an_error_not_a_reset() {
    let dir = std::env::temp_dir().join(format!("gesture-test-{}", std::process::id()));
    let path = dir.join("config.toml");
    assert_eq!(Config::load(&path).unwrap(), Config::default());
    let (own, _) = record(Parts::OneHand, Kind::Hold, &[], |_, _| hands(up("mp"), None));
    let mut c = Config { custom: vec![own], ..Config::default() };
    c.everywhere.insert(Gesture::Custom(1), "keys cmd+k".parse().unwrap());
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
    assert_eq!(c.everywhere.len(), 3, "only the editing gestures, which came later");
    assert_eq!(c.everywhere.get(&Gesture::ThumbLeft), Some(&"keys backspace".parse().unwrap()));
    // The old ring-flick default becomes touching the pinky, once.
    assert_eq!(Config::parse("version = 1\nclick_finger = \"ring\"").unwrap().click_finger, ClickFinger::Touch);
    assert_eq!(Config::parse("version = 2\nclick_finger = \"ring\"").unwrap().click_finger, ClickFinger::Ring);
    // Older settings gain the desktop swipes, without replacing what you set.
    let c = Config::parse("version = 1\n[everywhere_modified]\n\"swipe left\" = \"keys cmd+[\"").unwrap();
    assert_eq!(c.everywhere_modified.get(&Gesture::SwipeLeft), Some(&"keys cmd+[".parse().unwrap()));
    assert_eq!(c.everywhere_modified.get(&Gesture::SwipeRight), Some(&format!("keys {}", next_desktop()).parse().unwrap()));
    // Removed gestures and actions don't stop an older file loading.
    let c = Config::parse("practice = true\nsnap = true\n[controls]\ncursor = \"four fingers\"\nquick_click = true\n\
        [everywhere]\n\"three fingers\" = \"keys cmd+k\"\n\"thumbs up\" = \"hold space\"\n\
        [[combos]]\nfirst = \"four fingers\"\nthen = \"one finger\"\naction = \"keys cmd+w\"").unwrap();
    assert_eq!(c.controls.cursor, None);
    assert!(c.combos.is_empty() && c.everywhere.len() == 1 + 3 + 2);
    assert_eq!(c.everywhere.get(&Gesture::ThumbsUp), Some(&Action::Keys("space".into())));
}

/// How a Mac reads and shows them; `shortcuts_read_the_same_on_every_system` covers the others.
#[test]
#[cfg(target_os = "macos")]
fn shortcuts() {
    let c = keys::parse("Shift+Command+K").unwrap();
    assert_eq!((c.text().as_str(), c.symbols().as_str(), c.code), ("shift+cmd+k", "⇧⌘K", 40));
    assert!(keys::parse("cmd").is_err() && keys::parse("a+b").is_err());
}

#[test]
fn a_raised_eyebrow_stands_out_in_the_drawing() {
    let mut e = vec![0.0; 52];
    e[4] = 0.8; // your left eyebrow, raised at the outside
    let f = face_with(0.0, e);
    let active: Vec<&[usize]> = f.outlines().into_iter().filter(|(_, on)| *on).map(|(l, _)| l).collect();
    assert_eq!(active.len(), 1);
    assert!(active[0].contains(&336));
    assert!(face_with(0.0, vec![0.0; 52]).outlines().iter().all(|(_, on)| !on));
}

#[test]
fn every_gesture_has_a_demonstration_that_fits() {
    use gesture_core::demo::{self, Basic, LOOP};
    let all = [Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown, Gesture::One, Gesture::Two,
               Gesture::ThumbsUp, Gesture::ThumbsDown, Gesture::Chin, Gesture::BothPalms];
    let basics = [Basic::TurnOn, Basic::TurnOff, Basic::Cursor, Basic::Click(ClickFinger::Touch), Basic::Click(ClickFinger::Ring), Basic::RightClick, Basic::TwoHands,
                  Basic::Scroll(ScrollWith::Point)];
    let shows = all.iter().map(|g| Box::new(move |t| demo::gesture(*g, None, t)) as Box<dyn Fn(f32) -> demo::Demo>)
        .chain(basics.iter().map(|b| Box::new(move |t| demo::basic(*b, t)) as Box<dyn Fn(f32) -> demo::Demo>));
    for show in shows {
        let d = show(0.4 * LOOP);
        assert!(!d.caption.is_empty() && !d.hands.is_empty(), "{}", d.caption);
        for k in 0..20 {
            let d = show(LOOP * k as f32 / 20.0);
            let inside = |p: &(f32, f32)| (0.02..=0.98).contains(&p.0) && (0.02..=0.98).contains(&p.1);
            assert!(d.hands.iter().flat_map(|h| h.pts.iter()).chain(d.faint.iter().flatten()).all(inside), "{} at {k}", d.caption);
        }
    }
}

#[test]
fn samples_round_trip() {
    use gesture_core::capture::Frame;
    let mut s = Scene::default();
    s = s.next(&[PINCH.hand().pts.map(|(x, y)| (1.0 - x / ASPECT, y))], Some(face(0.0)), ASPECT);
    let f = Frame::parse(&Frame::of(1.5, &s).line()).unwrap();
    let again = Scene::default().next(&f.raw_hands(), f.face(), f.aspect);
    assert_eq!(again.hand.as_ref().map(|h| h.pose), Some(Pose::Pinch));
    assert!(again.face.is_some());
    assert!((f.t - 1.5).abs() < 1e-6);
}

#[test]
fn a_real_brushing_swipe_right() {
    // Recorded: an open hand sweeping right, then coming back curled, again and again.
    use gesture_core::capture::Frame;
    let mut p = Player::new();
    p.c.rec.awake = true;
    let text = include_str!("samples/brushing-swipe-right.jsonl");
    let mut scene = Scene::default();
    let mut events = vec![];
    for f in text.lines().filter_map(Frame::parse) {
        scene = scene.next(&f.raw_hands(), None, f.aspect);
        events.extend(p.c.rec.update(&scene, 100.0 + f.t).into_iter().filter(|e| !matches!(e, Event::Move(..) | Event::Look(_))));
    }
    let rights = events.iter().filter(|e| **e == Event::Do(Gesture::SwipeRight)).count();
    assert!(rights >= 8, "{events:?}");
    assert_eq!(rights, events.len(), "{events:?}");
}

#[test]
fn middle_finger_on_the_pinch_right_clicks() {
    let pinch = |middle: bool, touch: bool| H { middle, touch, fingers: "mr", ..PINCH };
    let mut p = Player::awake();
    p.hold(0.4, pinch(false, false));
    p.hold(0.3, pinch(true, false)); p.hold(0.3, pinch(false, false));
    assert_eq!(p.log, [Effect::RightClick], "{:?}", p.log);
    p.hold(0.3, pinch(false, true)); p.hold(0.3, pinch(false, false));
    assert_eq!(p.log, [Effect::RightClick, Effect::Click(1)]);
    // Switched off, the middle finger does nothing.
    configure(&mut p, |c| c.controls.right_click = false);
    p.log.clear(); p.hold(0.4, pinch(false, false)); p.hold(0.3, pinch(true, false)); p.hold(0.3, pinch(false, false));
    assert!(!p.log.contains(&Effect::RightClick), "{:?}", p.log);
}

#[test]
fn a_raised_hand_turns_on_thumb_out_or_in() {
    for hand in [PALM, up("imrp")] {
        let mut p = Player::new();
        p.hold(1.2, hand);
        assert_eq!(p.events, [Event::Wake], "{:?}", hand.fingers);
        // And curling it into a fist turns off again.
        p.hold(0.6, hand); p.hold(0.8, FIST);
        assert_eq!(p.events, [Event::Wake, Event::Sleep], "{}", hand.fingers);
    }
}

#[test]
fn redoing_one_try_keeps_the_others() {
    let mut r = Recorder::new("Mine", Parts::OneHand, Kind::Hold);
    let mut now = 0.0;
    let mut run = |r: &mut Recorder, h: H| { while !r.done() { now += 1.0 / 30.0; r.update(&hands(h, None), now); assert!(now < 60.0) } };
    run(&mut r, up("mp"));
    assert_eq!(r.tries().len(), TRIES);
    let first = r.tries()[0].clip.len();
    r.redo(1);
    assert!(!r.done() && r.tries().len() == TRIES - 1);
    run(&mut r, up("mp"));
    assert_eq!(r.tries().len(), TRIES);
    assert_eq!(r.tries()[0].clip.len(), first);
    assert!(r.finish(1, &[]).is_some());
}

#[test]
fn a_tilted_count_gets_a_hint() {
    let mut p = Player::awake();
    let tilted = |h: H| { let mut hand = h.hand(); let w = hand.pts[0];
        for q in &mut hand.pts { let (dx, dy) = (q.0 - w.0, q.1 - w.1); *q = (w.0 + 0.7 * dx - 0.7 * dy, w.1 + 0.7 * dx + 0.7 * dy) } hand };
    for _ in 0..60 { p.scene = Scene::of_hand(Some(tilted(up("im")))); p.now += 1.0 / 30.0; let e = p.c.rec.update(&p.scene, p.now); p.events.extend(e) }
    let hints: Vec<_> = p.events.iter().filter(|e| matches!(e, Event::NearMiss(..))).collect();
    assert_eq!(hints, [&Event::NearMiss(Gesture::Two, Miss::Tilted)]);
}

#[test]
fn nearly_doing_your_gesture_says_so() {
    let (mut c, _) = record(Parts::OneHand, Kind::Hold, &[], |n, _| hands(H { size: 0.18 + 0.01 * n as f32, ..up("mp") }, None));
    // A version that's close, but just outside what counts.
    let (near, score) = ["tip", "imp", "ipr", "i", "p"].into_iter().map(up)
        .filter_map(|h| c.pose_score(&hands(h, None)).map(|s| (h, s))).find(|(_, s)| *s > 0.05).expect("a near version");
    c.limit *= score / 1.3;
    let mut p = Player::awake();
    configure(&mut p, |cfg| { cfg.everywhere.insert(Gesture::Custom(1), "keys cmd+k".parse().unwrap()); cfg.custom = vec![c] });
    p.hold(1.5, H { x: 0.3, ..near });
    assert!(p.events.contains(&Event::NearMiss(Gesture::Custom(1), Miss::Close)), "{:?}", p.main_events());
    assert!(!p.events.contains(&Event::Do(Gesture::Custom(1))));
}

fn scrolling(style: ScrollWith) -> Player {
    let mut p = Player::awake();
    p.c.config.controls.scroll_with = style;
    p.c.set_front_app(BROWSER, "Brave");
    p
}
fn scrolled(p: &Player, from: usize) -> f32 {
    p.log[from..].iter().map(|e| if let Effect::Scroll(v) = e { *v } else { 0.0 }).sum()
}
fn did_anything(p: &Player) -> bool { p.events.iter().any(|e| matches!(e, Event::Do(_) | Event::Click(_) | Event::RightClick | Event::Grab)) }

fn pointing(lean: f32) -> H { H { x: 0.25, fingers: "", point: Some(lean), ..PALM } }

#[test]
fn pointing_at_the_screen_holds_and_tilting_scrolls() {
    let mut p = scrolling(ScrollWith::Point);
    // Straight at the screen: still.
    p.hold(1.0, pointing(0.0));
    assert!(!p.log.iter().any(|e| matches!(e, Effect::Scroll(_))), "{:?}", p.log);
    // Tilted up scrolls up, steadily, for as long as it's held; farther is faster.
    let before = p.log.len();
    p.hold(1.0, pointing(-0.5));
    let gentle = scrolled(&p, before);
    assert!(gentle > 0.0, "{gentle}");
    let before = p.log.len();
    p.hold(1.0, pointing(-0.8));
    assert!(scrolled(&p, before) > 2.0 * gentle, "{} vs {gentle}", scrolled(&p, before));
    // Back to the screen stops it; tilting down scrolls down.
    p.hold(0.5, pointing(0.0));
    let before = p.log.len();
    p.hold(0.5, pointing(0.0));
    assert_eq!(scrolled(&p, before), 0.0);
    let before = p.log.len();
    p.hold(1.0, pointing(0.9));
    assert!(scrolled(&p, before) < 0.0);
    assert!(!did_anything(&p), "{:?}", p.events);
    // Aimed straight at the camera, the finger is too short to read: it stops rather than jumps.
    let before = p.log.len();
    p.hold(1.0, H { point: Some(f32::NAN), ..pointing(0.0) });
    assert!(scrolled(&p, before).abs() < 30.0, "{}", scrolled(&p, before));
    p.hold(1.0, pointing(-0.8));
    // A fist isn't pointing.
    let before = p.log.len();
    p.hold(1.0, H { x: 0.25, ..FIST });
    assert!(scrolled(&p, before).abs() < 30.0, "only the last of the lean eases off: {}", scrolled(&p, before));
}

#[test]
fn a_loose_little_finger_while_pointing_still_scrolls_and_is_not_rock_on() {
    // Pointing, the little finger often drifts partly out of its curl. That's still pointing.
    let loose = H { fingers: "i", loose: true, x: 0.25, ..PALM };
    assert_eq!(loose.hand().pose, Pose::One);
    let mut p = scrolling(ScrollWith::Point);
    p.hold(1.5, loose);
    assert!(scrolled(&p, 0) > 0.0);
    assert!(!did_anything(&p), "{:?}", p.events);
    // Held up properly, rock on is still rock on.
    assert_eq!(up("ip").hand().pose, Pose::RockOn);
}

#[test]
fn point_speed_has_a_still_middle() {
    use gesture_core::recognizer::point_speed;
    assert_eq!(point_speed(0.0), None);
    assert_eq!(point_speed(-0.2), None);
    assert!(point_speed(-0.4).unwrap() > 0.0 && point_speed(0.4).unwrap() < 0.0);
    assert!(point_speed(-0.8).unwrap() > point_speed(-0.5).unwrap());
    assert!(point_speed(5.0).unwrap() >= -1.6 * 1.4f32.powf(1.5) - 1e-4);
}

#[test]
fn scrolling_can_be_switched_off_and_old_scroll_settings_go() {
    let mut p = scrolling(ScrollWith::Off);
    p.hold(0.6, H { x: 0.25, y: 0.6, ..BUNCH }); p.hold(0.5, H { x: 0.25, y: 0.8, ..BUNCH });
    p.hold(0.8, H { x: 0.25, ..up("i") }); p.slide_as(H { x: 0.25, ..up("i") }, 0.1, (0.25, 0.6), (0.25, 0.45));
    assert!(!p.log.iter().any(|e| matches!(e, Effect::Scroll(_))));
    assert_eq!(p.keys(), ["cmd+l"], "one finger does its own thing again");
    let c = Config::parse("[everywhere]\n\"two fingers\" = \"scroll\"\n\"one finger\" = \"keys cmd+k\"").unwrap();
    assert_eq!(c.everywhere.get(&Gesture::Two), None);
    assert_eq!(c.everywhere.get(&Gesture::One), Some(&Action::Keys("cmd+k".into())));
}

#[test]
fn clicking_while_pinching_never_turns_into_scrolling() {
    let mut p = Player::awake();
    p.hold(0.3, PINCH); p.slide(0.3, (0.5, 0.6), (0.6, 0.6));
    p.hold(0.4, H { x: 0.6, ..PINCH });
    p.hold(0.2, H { x: 0.6, touch: true, middle: true, ..PINCH });
    assert!(p.scene.hand.as_ref().is_some_and(|h| h.pose == Pose::Pinch));
    assert!(!p.main_events().iter().any(|e| matches!(e, Event::Scroll(_) | Event::Release)), "{:?}", p.main_events());
}

#[test]
fn up_and_down_need_a_level_hand_and_left_and_right_an_upright_one() {
    // An upright hand moved up or down and stopped is just moving.
    for end in [(0.5, 0.2), (0.5, 0.8)] {
        let mut p = Player::awake();
        p.hold(0.5, at(0.5, 0.5)); p.slide(0.25, (0.5, 0.5), end); p.hold(0.5, at(end.0, end.1));
        assert!(!p.events.iter().any(|e| matches!(e, Event::Do(_))), "{:?}", p.events);
    }
    // A level hand moved sideways isn't a swipe either.
    let mut p = Player::awake();
    p.hold(0.5, level_at(0.5, 0.5)); p.slide_as(LEVEL, 0.25, (0.5, 0.5), (0.8, 0.5)); p.hold(0.5, level_at(0.8, 0.5));
    assert!(!p.events.iter().any(|e| matches!(e, Event::Do(_))), "{:?}", p.events);
    // Starting low and leaving the bottom of the picture still swipes down, straight away.
    let mut p = Player::awake();
    p.hold(0.5, level_at(0.5, 0.72)); p.slide_as(LEVEL, 0.2, (0.5, 0.72), (0.5, 0.92)); p.gone(0.5);
    assert_eq!(p.main_events(), [Event::Do(Gesture::SwipeDown)]);
}

#[test]
fn tips_only_when_coaching_is_on() {
    for coach in [false, true] {
        let mut p = Player::awake();
        p.c.config.coach = coach;
        // A sweep that stops well short of a swipe.
        p.hold(0.5, at(0.5, 0.5)); p.slide(0.2, (0.5, 0.5), (0.62, 0.5)); p.hold(0.5, at(0.62, 0.5));
        assert!(p.events.iter().any(|e| matches!(e, Event::NearMiss(..))), "still noticed");
        assert_eq!(p.c.view().message.starts_with("Almost"), coach, "{}", p.c.view().message);
    }
}

#[test]
fn the_tutorial_follows_your_setup() {
    use gesture_core::tutorial::{Step, steps};
    let mut c = Config::default();
    let all = steps(&c);
    assert_eq!(all.first(), Some(&Step::TurnOn));
    assert_eq!(all.last(), Some(&Step::TurnOff));
    assert!(all.contains(&Step::Scroll) && all.contains(&Step::Gesture(Gesture::SwipeDown)));
    c.controls.scroll_with = ScrollWith::Off;
    c.controls.right_click = false;
    c.tweaks.insert(Gesture::ThumbsDown, Tweak { off: true, ..Tweak::default() });
    let fewer = steps(&c);
    assert!(!fewer.contains(&Step::Scroll) && !fewer.contains(&Step::RightClick) && !fewer.contains(&Step::Gesture(Gesture::ThumbsDown)));
    assert!(Step::Gesture(Gesture::SwipeLeft).done_by(&Event::Do(Gesture::SwipeLeft)));
    assert!(!Step::Gesture(Gesture::SwipeLeft).done_by(&Event::Do(Gesture::SwipeRight)));
    assert!(Step::Scroll.done_by(&Event::Scroll(0.1)) && Step::TurnOn.done_by(&Event::Wake));
    for s in all { assert!(!s.demo(&c, 0.5).caption.is_empty(), "{s:?}") }
}


#[test]
fn dictation_can_drive_any_app() {
    use gesture_core::config::DictateWith;
    let c = Config::parse("version = 4\n[dictation]\nwith = \"keys\"\nkeys = \"right option\"\nhold = true").unwrap();
    assert_eq!((c.dictation.with, c.dictation.keys.as_str(), c.dictation.hold), (DictateWith::Keys, "right option", true));
    assert_eq!(c.dictation.cancel_keys, "escape");
    // Nothing is set up until you choose your app's shortcut, so a new user is asked.
    let fresh = Config::default();
    assert!(!fresh.dictation.is_set_up() && fresh.dictation.with == DictateWith::Keys && fresh.dictation.app() == "Dictation");
    // Hex used to be built in: an older file now runs Hex's command line, which works the same.
    let old = Config::parse("version = 3\nhex_path = \"/x/hex\"\npinned_sessions = [\"a\"]\n[dictation]\nwith = \"hex\"").unwrap();
    assert_eq!((old.dictation.with, old.dictation.start.as_str(), old.dictation.cancel.as_str(), old.dictation.app()),
               (DictateWith::Commands, "/x/hex dictation start", "/x/hex dictation cancel", "Hex"));
    assert!(old.dictation.is_set_up());
    let spaced = Config::parse("version = 2\nhex_path = \"/My Apps/hex\"").unwrap();
    assert_eq!(spaced.dictation.stop, "'/My Apps/hex' dictation stop");
    // Ghostex sessions were built in too: older setups drop them and keep everything else.
    let sessions = Config::parse("version = 3\n[[apps]]\nname = \"Ghostex\"\nbundle_id = \"com.madda.ghostex.host\"\n[apps.gestures]\n\"swipe left\" = \"previous session\"\n\"one finger\" = \"session 1\"\n\"two fingers\" = \"keys cmd+2\"").unwrap();
    assert_eq!(sessions.apps[0].gestures.len(), 1);
    // Nothing is built in for particular apps any more.
    assert!(fresh.apps.is_empty() && !fresh.everywhere.values().any(|a| matches!(a, Action::OpenApp(_))));
    use gesture_core::keys::valid;
    assert!(valid("alt+space").is_ok() && valid("Right Option").is_ok() && valid("right_cmd").is_ok() && valid("fn").is_ok() && valid("f18").is_ok());
    assert!(valid("right banana").is_err());
}

#[test]
fn turning_your_head_moves_the_cursor_when_asked() {
    let moved = |p: &Player| p.log.iter().fold(0.0, |s, e| if let Effect::MoveCursor { x, .. } = e { s + x } else { s });
    let turn_head = |p: &mut Player, from: f32, to: f32| {
        for k in 0..=20 { p.face = Some(face(from + (to - from) * k as f32 / 20.0)); p.step(Some(PINCH)) }
        p.hold(0.4, PINCH);
    };
    // Off at first: turning your head while pinching moves nothing.
    let mut p = Player::awake();
    p.hold(0.4, PINCH);
    turn_head(&mut p, 0.0, 2.0);
    assert_eq!(moved(&p), 0.0);
    // On: looking right moves it right, looking back brings it back.
    let mut p = Player::awake();
    p.c.rec.controls.head_cursor = true;
    p.c.config.controls.head_cursor = true;
    p.hold(0.4, PINCH);
    turn_head(&mut p, 0.0, 2.0);
    let right = moved(&p);
    assert!(right > 300.0, "{right}");
    turn_head(&mut p, 2.0, 0.0);
    assert!(moved(&p).abs() < 0.25 * right, "most of the way back: {}", moved(&p));
    // A head that keeps jittering doesn't drift the cursor.
    let jitter = |p: &mut Player| for k in 0..60 { p.face = Some(face(if k % 2 == 0 { 0.1 } else { -0.1 })); p.step(Some(PINCH)) };
    jitter(&mut p);
    p.log.clear();
    jitter(&mut p);
    assert!(moved(&p).abs() < 5.0, "{}", moved(&p));
    // Without a pinch, turning your head does nothing.
    p.hold(0.5, PALM); p.log.clear();
    for k in 0..=20 { p.face = Some(face(0.1 * k as f32)); p.step(Some(PALM)) }
    assert_eq!(moved(&p), 0.0);
}

#[test]
fn only_a_hand_held_straight_up_and_still_turns_on() {
    let mut p = Player::new();
    p.hold(0.9, PALM); p.gone(1.0); // not long enough
    for _ in 0..4 { p.slide(0.5, (0.5, 0.6), (0.6, 0.6)); p.slide(0.5, (0.6, 0.6), (0.5, 0.6)); } // wiping
    p.gone(1.0);
    assert_eq!(p.events, []);
    // Leaning 30 degrees, held still for a long time: a hand at your face, not a raised one.
    let lean = |deg: f32| {
        let (mut h, (s, c)) = (PALM.hand(), deg.to_radians().sin_cos());
        let o = h.pts[0];
        for q in &mut h.pts { let (x, y) = (q.0 - o.0, q.1 - o.1); *q = (o.0 + x * c - y * s, o.1 + x * s + y * c) }
        Scene::of_hand(Some(h))
    };
    for (deg, on) in [(30.0, false), (-30.0, false), (12.0, true)] {
        let mut r = Recognizer::new(Timing::default(), Motion::default());
        for i in 0..60 { r.update(&lean(deg), 100.0 + i as f64 / 30.0); }
        assert_eq!(r.awake, on, "{deg}");
    }
    p.hold(1.2, PALM);
    assert_eq!(p.events, [Event::Wake]);
    // Older files move up to the full second, but keep a longer one.
    let hold = |t: &str| Config::parse(t).unwrap().timing.wake_hold;
    assert_eq!((hold("version = 2\n[timing]\nwake_hold = 0.5"), hold("version = 2\n[timing]\nwake_hold = 1.4"), hold("version = 3\n[timing]\nwake_hold = 0.5")), (1.0, 1.4, 0.5));
}

/// A fist held at the side as the camera really sees it: now and then misread or lost for a moment.
fn shaky_fist(k: usize) -> Option<H> {
    let fist = H { x: 0.85, ..FIST };
    match k % 9 { 3 => Some(H { fingers: "p", ..fist }), 4 => Some(H { thumb: true, ..fist }), 7 => Some(H { fingers: "i", ..fist }), 8 => None, _ => Some(fist) }
}

#[test]
fn the_modifier_hand_survives_misreads() {
    // Started at every point of the cycle, the fist up first and then the other hand.
    for start in 0..9 {
        let mut p = Player::awake();
        p.gone(0.5);
        let mut k = start;
        let mut step = |p: &mut Player, h: Option<H>| { let f = shaky_fist(k); k += 1; p.step2(h, f) };
        for _ in 0..15 { step(&mut p, None) }
        for _ in 0..18 { step(&mut p, Some(H { x: 0.15, ..PALM })) }
        // The sweeping hand blurs away for a frame too.
        for i in 0..=8 { step(&mut p, (i != 4).then_some(H { x: 0.15 + 0.3 * i as f32 / 8.0, ..PALM })) }
        for _ in 0..15 { step(&mut p, Some(H { x: 0.45, ..PALM })) }
        assert_eq!(p.keys(), [next_desktop()], "start {start}: {:?}", p.main_events());
        assert!(p.c.rec.awake, "start {start}");
        // Opened and lowered, the fist no longer counts.
        p.gone(0.8);
        assert!(!p.c.rec.modified);
    }
}

#[test]
fn the_modifier_hand_works_with_held_gestures_and_lets_go() {
    for start in 0..9 {
        let mut p = Player::awake();
        p.front(BROWSER); p.gone(0.5);
        configure(&mut p, |c| { c.apps[0].modified.insert(Gesture::One, "keys cmd+t".parse().unwrap()); });
        for k in start..start + 45 { p.step2(Some(H { x: 0.3, ..up("i") }), shaky_fist(k)) }
        assert_eq!(p.keys(), ["cmd+t"], "start {start}: {:?}", p.main_events());
        // Opening the fist lets go at once, even with the hand still in view.
        p.hold2(0.4, H { x: 0.3, ..FIST }, H { x: 0.85, ..PALM });
        p.gone(0.6); p.hold(0.9, H { x: 0.3, ..up("i") });
        assert_eq!(p.keys(), ["cmd+t", "cmd+l"], "start {start}");
    }
}

const THUMB_LEFT: H = H { fingers: "", left: true, ..PALM };

#[test]
fn thumb_left_deletes_and_keeps_deleting_while_held() {
    assert_eq!(THUMB_LEFT.hand().pose, Pose::ThumbLeft);
    assert_eq!(up("ip").hand().pose, Pose::RockOn);
    // A fist with the thumb across it, and thumbs up, are still themselves.
    assert_eq!(FIST.hand().pose, Pose::Fist);
    assert_eq!(THUMB.hand().pose, Pose::Thumb);
    let mut p = Player::awake();
    p.front(BROWSER);
    p.hold(0.75, THUMB_LEFT);
    assert_eq!(p.keys(), ["backspace"], "{:?}", p.main_events());
    // Held, it repeats like the key, and stops the moment the thumb goes.
    p.hold(1.0, THUMB_LEFT);
    let held = p.keys().len();
    assert!((6..=12).contains(&held), "{held}");
    p.gone(1.0);
    assert_eq!(p.keys().len(), held);
    // Rock on selects everything.
    p.log.clear(); p.hold(0.8, up("ip"));
    assert_eq!(p.keys(), [keys::named("Select all").unwrap()]);
    assert_eq!(gesture_core::controller::describe(&"keys cmd+a".parse().unwrap()), "select all");
    // Swipes never repeat, even set to backspace.
    configure(&mut p, |c| { c.apps[0].gestures.insert(Gesture::SwipeRight, "keys backspace".parse().unwrap()); });
    p.log.clear(); p.gone(0.5);
    p.hold(0.5, at(0.3, 0.6)); p.slide(0.25, (0.3, 0.6), (0.7, 0.6)); p.hold(1.5, H { fingers: "", ..at(0.7, 0.6) });
    assert_eq!(p.keys(), ["backspace"], "{:?}", p.main_events());
}

#[test]
fn a_try_can_be_trimmed_to_just_the_movement() {
    // A sweep to the right, with the hand standing still for a while first.
    let mut r = Recorder::new("Mine", Parts::OneHand, Kind::Move);
    let mut now: f64 = 0.0;
    while !r.done() {
        now += 1.0 / 30.0;
        let x = 0.3 + 0.4 * (((now % 2.0) - 0.8) / 0.8).clamp(0.0, 1.0) as f32;
        r.update(&hands(H { x, ..up("i") }, None), now);
        assert!(now < 90.0);
    }
    let (before, _) = r.finish(1, &[]).unwrap();
    let frames = r.tries()[0].clip.len();
    assert!(r.trim(0, frames - 1, 2).is_err() && r.trim(0, 0, frames).is_err() && r.trim(5, 0, 2).is_err());
    assert!(r.trim(0, 0, 3).is_err(), "too short to be a movement");
    let (a, b) = r.tries()[0].kept;
    r.trim(0, a.saturating_sub(5), b).unwrap();
    assert_eq!(r.tries()[0].kept, (a.saturating_sub(5), b));
    let (after, _) = r.finish(1, &[]).unwrap();
    assert_ne!(before.samples[0], after.samples[0]);
    assert_eq!(before.samples[1..], after.samples[1..]);
}

#[test]
fn practice_reach_press_menu_scroll() {
    use gesture_core::controller::Effect;
    use gesture_core::practice::{Practice, Task, SPOTS, FILE, PAGE, H, ROUNDS};
    let go = |p: &mut Practice, to: (f32, f32), t: f64| { let (x, y) = p.cursor; p.apply(Effect::MoveCursor { x: to.0 - x, y: to.1 - y, dragging: false }, t); };

    // Reaching: resting on each target in turn.
    let mut p = Practice::new(Task::Reach);
    for (k, s) in SPOTS.iter().enumerate() {
        let t = k as f64;
        go(&mut p, *s, t);
        assert_eq!(p.rounds, k, "just arrived, not yet rested");
        p.tick(t + 0.35);
    }
    assert!(p.rounds == ROUNDS && p.letting_go() && !p.finished, "all reached: now unpinch");
    p.let_go();
    assert!(p.finished);
    // Letting go early does nothing; never letting go ends it after a while.
    let mut p = Practice::new(Task::Reach);
    p.let_go();
    assert!(!p.finished);
    for (k, s) in SPOTS.iter().enumerate() { go(&mut p, *s, k as f64); p.tick(k as f64 + 0.35); }
    p.tick(4.0);
    assert!(!p.finished);
    p.tick(8.0);
    assert!(p.finished);

    // Clicking: misses don't count.
    let mut p = Practice::new(Task::Press);
    go(&mut p, (0.0, 0.0), 0.0);
    p.apply(Effect::Click(1), 0.1);
    assert_eq!(p.rounds, 0);
    for (k, s) in SPOTS.iter().enumerate() { go(&mut p, *s, k as f64); p.apply(Effect::Click(1), k as f64 + 0.1); }
    assert!(p.finished);

    // A right click on the file opens its menu; a left click doesn't.
    let mut p = Practice::new(Task::Menu);
    go(&mut p, FILE, 0.0);
    p.apply(Effect::Click(1), 0.1);
    assert!(!p.finished);
    p.apply(Effect::RightClick, 0.2);
    assert!(p.finished && p.menu.is_some());

    // Scrolling down (negative) to the bottom.
    let mut p = Practice::new(Task::Scroll);
    p.apply(Effect::Scroll(50.0), 0.0);
    assert_eq!(p.scroll, 0.0, "can't scroll above the top");
    for k in 0..100 { p.apply(Effect::Scroll(-30.0), k as f64 * 0.03); }
    assert!(p.at_bottom && !p.finished && p.scroll == PAGE - H, "at the bottom: now scroll up");
    for k in 0..100 { p.apply(Effect::Scroll(30.0), 3.0 + k as f64 * 0.03); }
    assert!(p.finished && p.scroll == 0.0);
}

#[test]
fn practice_text_box() {
    use gesture_core::controller::{Effect, Reply};
    use gesture_core::practice::{Practice, Task};
    let mut p = Practice::new(Task::Act);
    let start = p.text.clone();
    p.apply(Effect::Keys("backspace".into()), 0.0);
    assert_eq!(p.text, start[..start.len() - 1]);
    p.apply(Effect::Keys(keys::named("Undo").unwrap().into()), 0.05);
    assert_eq!(p.text, start, "undo puts the letter back");
    p.apply(Effect::Keys(keys::named("Select all").unwrap().into()), 0.1);
    assert!(p.selected);
    p.apply(Effect::Keys("backspace".into()), 0.2);
    assert!(p.text.is_empty() && !p.selected);
    assert!(matches!(p.apply(Effect::DictateStart, 0.3), Some(Reply::DictateStarted(Ok(())))));
    assert!(p.listening);
    p.apply(Effect::DictateStop, 1.0);
    assert!(p.tick(1.2).is_none());
    assert!(matches!(p.tick(1.7), Some(Reply::Pasted(Ok(())))));
    assert!(!p.text.is_empty());
    p.apply(Effect::Keys("return".into()), 2.0);
    assert!(p.text.is_empty() && p.sent.len() == 1);
    p.apply(Effect::OpenApp("com.apple.Safari".into()), 2.1);
    assert!(p.did.last().unwrap().0.starts_with("Would open"), "only named, since it would leave the tutorial");

    // With dictation set up it runs for real: nothing pretend is pasted, and what it types lands in the box.
    let mut config = gesture_core::config::Config::default();
    config.dictation.keys = "alt+space".into();
    let mut p = Practice::new(Task::Act).for_gesture(None, &config);
    assert!(p.real(&Effect::DictateStart) && !p.real(&Effect::Keys("return".into())));
    assert!(p.apply(Effect::DictateStart, 0.0).is_none(), "the real start answers for itself");
    p.apply(Effect::DictateStop, 1.0);
    assert!(p.tick(3.0).is_none() && !p.listening);
    p.typed("hello from my voice".into(), 3.5);
    assert_eq!(p.text, "hello from my voice");
    p.apply(Effect::Keys(keys::named("Undo").unwrap().into()), 4.0);
    assert!(p.text.starts_with("Walking"), "undo takes the paste back out");
}

#[test]
fn practice_desktops_and_tabs() {
    use gesture_core::config::{Action, Config, Gesture};
    use gesture_core::controller::Effect;
    use gesture_core::practice::{scene_for, Practice, Scene, Task, DESKTOPS};
    let keys = |k: &str| Action::Keys(k.into());
    assert_eq!(scene_for(Some(&keys(next_desktop()))), Scene::Desktops);
    assert_eq!(scene_for(Some(&keys("ctrl+shift+tab"))), Scene::Tabs);
    assert_eq!(scene_for(Some(&keys("backspace"))), Scene::Text);
    assert_eq!(scene_for(Some(&Action::Record)), Scene::Text);
    assert_eq!(scene_for(Some(&Action::OpenApp("com.apple.Safari".into()))), Scene::Other);

    // Previous desktop starts on the second, so there's somewhere to go.
    let mut config = Config::default();
    config.everywhere.insert(Gesture::SwipeRight, keys(previous_desktop()));
    let mut p = Practice::new(Task::Act).for_gesture(Some(Gesture::SwipeRight), &config);
    assert_eq!(p.desktop, 1);
    p.apply(Effect::Keys(previous_desktop().into()), 1.0);
    assert_eq!(p.desktop, 0);
    p.apply(Effect::Keys(previous_desktop().into()), 2.0);
    assert_eq!(p.desktop, 0, "no desktop before the first");
    p.tick(3.0);
    assert!((p.desktop_at() - 0.0).abs() < 1e-3, "settles after the bump");
    for k in 0..5 { p.apply(Effect::Keys(next_desktop().into()), 4.0 + k as f64); }
    assert_eq!(p.desktop, DESKTOPS - 1);

    p.apply(Effect::Keys("ctrl+tab".into()), 10.0);
    assert_eq!(p.tab, 1);
    p.apply(Effect::Keys("ctrl+shift+tab".into()), 10.1);
    p.apply(Effect::Keys("ctrl+shift+tab".into()), 10.2);
    assert_eq!(p.tab, 3, "tabs wrap around");
}

#[test]
fn menu_shortcuts_read_as_keys() {
    use gesture_core::keys::from_menu;
    assert_eq!(from_menu("T", 0, None).as_deref(), Some("cmd+t"));
    assert_eq!(from_menu("T", 1, None).as_deref(), Some("shift+cmd+t"));
    assert_eq!(from_menu("\u{F702}", 2, None).as_deref(), Some("alt+cmd+left"));
    assert_eq!(from_menu("", 8 | 4, Some(123)).as_deref(), Some("ctrl+left"), "by key code, without command");
    assert_eq!(from_menu("\u{8}", 0, None).as_deref(), Some("cmd+backspace"));
    assert_eq!(from_menu("☃", 0, None), None, "a key that can't be pressed");
    // Starters fit any app, and the menu text round-trips through the key parser.
    for s in STARTERS { assert!(!s.gestures().is_empty() && starter(s.id).is_some()) }
    assert!(keys::parse("shift+cmd+t").is_ok());
}

#[test]
fn shortcuts_read_the_same_on_every_system() {
    use gesture_core::keys::{Os, desktop_moves, editing_for, named_for, parse_for, system_for};
    // On Windows and Linux, cmd is Ctrl, so one setup works everywhere.
    for os in [Os::Windows, Os::Linux] {
        assert_eq!(parse_for("cmd+z", os).unwrap(), parse_for("ctrl+z", os).unwrap());
        let c = parse_for("super+shift+s", os).unwrap();
        assert!(c.sup && c.shift && !c.cmd && !c.ctrl);
        assert!(parse_for("print", os).is_ok() && parse_for("insert", os).is_ok());
    }
    // On a Mac, super is Command, and there's no Print key.
    assert_eq!(parse_for("super+k", Os::Mac).unwrap(), parse_for("cmd+k", Os::Mac).unwrap());
    assert!(parse_for("print", Os::Mac).is_err());
    assert_eq!(parse_for("ctrl+super+right", Os::Windows).unwrap().symbols_for(Os::Windows), "Ctrl+Win+→");
    assert_eq!(parse_for("super+pagedown", Os::Linux).unwrap().symbols_for(Os::Linux), "Super+Page Down");
    assert_eq!(parse_for("cmd+shift+z", Os::Mac).unwrap().symbols_for(Os::Mac), "⇧⌘Z");
    // Every built-in shortcut can be pressed on its system, and the swipes have four of them.
    for os in [Os::Mac, Os::Windows, Os::Linux] {
        for (name, k) in system_for(os).iter().chain(editing_for(os)) { assert!(parse_for(k, os).is_ok(), "{name}: {k} on {os:?}") }
        assert_eq!(desktop_moves(os).len(), 4);
        for name in ["Undo", "Select all", "Delete word"] { assert!(named_for(name, os).is_some(), "{name} on {os:?}") }
    }
    assert_eq!(named_for("Redo", Os::Windows), Some("ctrl+y"));
    assert_eq!(desktop_moves(Os::Windows)[1], "ctrl+super+right");
    // Lone modifiers by any of their names.
    assert_eq!(gesture_core::keys::lone_modifier_name("Right Alt"), Some("right option"));
    assert_eq!(gesture_core::keys::lone_modifier_name("left win"), Some("left command"));
    assert_eq!(gesture_core::keys::lone_modifier_name("right ctrl"), Some("right control"));
}

/// The system's own desktop shortcuts, which the swipes do at first.
fn next_desktop() -> &'static str { keys::desktop_moves(keys::OS)[1] }
fn previous_desktop() -> &'static str { keys::desktop_moves(keys::OS)[0] }
