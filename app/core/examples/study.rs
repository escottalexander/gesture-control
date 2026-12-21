//! Replays saved samples through the recognizer and prints what it saw and decided.
//! cargo run -p gesture-core --example study -- path/to/samples.jsonl [--trace]
use gesture_core::capture::Frame;
use gesture_core::config::Config;
use gesture_core::controller::Controller;
use gesture_core::poses::Scene;
use gesture_core::recognizer::Event;

fn main() {
    let path = std::env::args().nth(1).expect("samples file");
    let text = std::fs::read_to_string(&path).expect("readable file");
    if !std::env::args().any(|a| a == "--trace") {
        let r = gesture_core::replay::replay(&text, &Config::default(), "");
        for (t, e) in &r.events { println!("{t:>6.2}  {e:?}") }
        let (up, down) = r.scrolled;
        if up + down > 0.0 { println!("scrolled up {up:.1}s, down {down:.1}s") }
        return;
    }
    let mut c = Controller::new(Config::default());
    c.rec.awake = true;
    let mut scene = Scene::default();
    for f in text.lines().filter_map(Frame::parse) {
        scene = scene.next(&f.raw_hands(), f.face(), f.aspect);
        let t = 100.0 + f.t;
        let events: Vec<Event> = c.rec.update(&scene, t).into_iter().filter(|e| !matches!(e, Event::Move(..) | Event::Look(_) | Event::Scroll(_))).collect();
        let hand = scene.hand.as_ref().map_or("-".to_string(), |h| {
            let (x, y) = h.center();
            format!("{:<6} x {:>6.2} y {:>6.2} palm {:.3}", h.pose.label(), x / h.scale, y / h.scale, h.scale)
        });
        let other = scene.other.as_ref().map_or("-", |h| h.pose.label());
        let modified = if c.rec.modified { "MOD" } else { "" };
        println!("{:>6.2}  {hand}  other {other:<12} {modified:<3}  walk {:.2}  {events:?}", f.t, c.rec.gait.walking);
        for e in events { let _ = c.on_event(e, t); }
    }
}
