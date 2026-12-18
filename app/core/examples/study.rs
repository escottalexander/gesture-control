//! Replays saved samples through the recognizer and prints what it saw and decided.
//! cargo run -p gesture-core --example study -- path/to/samples.jsonl [--trace]
use gesture_core::capture::Frame;
use gesture_core::config::Config;
use gesture_core::controller::Controller;
use gesture_core::poses::Scene;
use gesture_core::recognizer::Event;

fn main() {
    let path = std::env::args().nth(1).expect("samples file");
    let trace = std::env::args().any(|a| a == "--trace");
    let text = std::fs::read_to_string(&path).expect("readable file");
    let mut c = Controller::new(Config::default());
    c.rec.awake = true;
    let mut scene = Scene::default();
    // Seconds scrolling up and down, and the fastest each way.
    let (mut up, mut down, mut top, mut bottom, mut last) = (0.0, 0.0, 0.0f32, 0.0f32, 0.0);
    for f in text.lines().filter_map(Frame::parse) {
        scene = scene.next(&f.raw_hands(), f.face(), f.aspect);
        let t = 100.0 + f.t;
        let all = c.rec.update(&scene, t);
        let dt = t - last; last = t;
        for e in &all { if let Event::Scroll(v) = *e { if v > 0.0 { up += dt; top = top.max(v) } else { down += dt; bottom = bottom.min(v) } } }
        let events: Vec<Event> = all.into_iter().filter(|e| !matches!(e, Event::Move(..) | Event::Look(_) | Event::Scroll(_))).collect();
        if trace {
            let hand = scene.hand.as_ref().map_or("-".to_string(), |h| {
                let (x, y) = h.center();
                format!("{:<6} x {:>6.2} y {:>6.2} palm {:.3}", h.pose.label(), x / h.scale, y / h.scale, h.scale)
            });
            println!("{:>6.2}  {hand}  walk {:.2}  {events:?}", f.t, c.rec.gait.walking);
        } else if !events.is_empty() {
            println!("{:>6.2}  {events:?}", f.t);
        }
        for e in events { let _ = c.on_event(e, t); }
    }
    if up + down > 0.0 { println!("scrolled up {up:.1}s (fastest {top:.2}), down {down:.1}s (fastest {bottom:.2})") }
}
