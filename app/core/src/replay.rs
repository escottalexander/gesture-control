//! Plays saved samples back through the recognizer, to see what it makes of them.
use crate::capture::Frame;
use crate::config::Config;
use crate::controller::Controller;
use crate::poses::Scene;
use crate::recognizer::Event;

/// What came of a recording.
#[derive(Debug, Default)]
pub struct Replay {
    /// Seconds into the recording, and what was recognized. Cursor and scroll steps are left out.
    pub events: Vec<(f64, Event)>,
    pub seconds: f64,
    /// Share of frames with a hand, and with two.
    pub hand_seen: f32,
    pub two_hands_seen: f32,
    /// Seconds spent scrolling up and down.
    pub scrolled: (f64, f64),
}

/// `front` is the app to pretend is in front. Gestures start out on.
pub fn replay(text: &str, config: &Config, front: &str) -> Replay {
    let mut c = Controller::new(config.clone());
    c.set_front_app(front, front);
    c.rec.awake = true;
    let mut scene = Scene::default();
    let (mut out, mut frames, mut hands, mut twos, mut last) = (Replay::default(), 0, 0, 0, None::<f64>);
    for f in text.lines().filter_map(Frame::parse) {
        scene = scene.next(&f.raw_hands(), f.face(), f.aspect);
        let t = 100.0 + f.t;
        let dt = last.map_or(0.0, |l| t - l);
        last = Some(t);
        frames += 1;
        if scene.hand.is_some() || scene.other.is_some() { hands += 1 }
        if scene.hand.is_some() && scene.other.is_some() { twos += 1 }
        for e in c.rec.update(&scene, t) {
            match e {
                Event::Scroll(v) if v > 0.0 => out.scrolled.0 += dt,
                Event::Scroll(_) => out.scrolled.1 += dt,
                Event::Move(..) | Event::Look(_) => {}
                e => out.events.push((f.t, e)),
            }
            let _ = c.on_event(e, t);
        }
        let _ = c.tick(t);
        out.seconds = f.t;
    }
    out.hand_seen = hands as f32 / frames.max(1) as f32;
    out.two_hands_seen = twos as f32 / frames.max(1) as f32;
    out
}
