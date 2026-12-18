//! Writes every demonstration, a few moments of each, as marks for a drawing script to look at.
//! cargo run -p gesture-core --example demo_frames -- out.txt   (one line per mark: name|kind|width|near|x y ...)
use gesture_core::config::{ClickFinger, Gesture, ScrollWith};
use gesture_core::demo::{self, Basic, Demo, LOOP};
use gesture_core::hand3d::Mark;

fn main() {
    let mut shows: Vec<(String, Box<dyn Fn(f32) -> Demo>)> = vec![];
    for g in [Gesture::SwipeLeft, Gesture::SwipeUp, Gesture::One, Gesture::Two, Gesture::ThumbsUp, Gesture::ThumbsDown, Gesture::Chin, Gesture::BothPalms] {
        shows.push((g.name().into(), Box::new(move |t| demo::gesture(g, None, t))));
    }
    for (n, b) in [("turn on", Basic::TurnOn), ("turn off", Basic::TurnOff), ("cursor", Basic::Cursor), ("touch click", Basic::Click(ClickFinger::Touch)),
                   ("ring flick", Basic::Click(ClickFinger::Ring)), ("right click", Basic::RightClick), ("two hands", Basic::TwoHands),
                   ("point scroll", Basic::Scroll(ScrollWith::Point)), ("fingertips", Basic::Scroll(ScrollWith::Fingertips))] {
        shows.push((n.into(), Box::new(move |t| demo::basic(b, t))));
    }
    let moments: Vec<f32> = std::env::args().nth(2).map_or(vec![0.45], |m| m.split(',').map(|x| x.parse().unwrap()).collect());
    let mut out = String::new();
    for (name, make) in &shows {
        for m in &moments {
            let d = make(LOOP * m);
            let label = if moments.len() > 1 { format!("{name} {m}") } else { name.clone() };
            for l in &d.faint { out += &format!("{label}|faint|0|0|{}\n", l.iter().map(|p| format!("{:.4} {:.4}", p.0, p.1)).collect::<Vec<_>>().join(" ")) }
            for h in &d.hands {
                for mark in h.marks() {
                    let (kind, w, near, v) = match mark { Mark::Palm(v) => ("palm", 0.0, 0.0, v), Mark::Finger(v, w, n) => ("finger", w, n, v) };
                    out += &format!("{label}|{kind}|{w:.4}|{near:.3}|{}\n", v.iter().map(|p| format!("{:.4} {:.4}", p.0, p.1)).collect::<Vec<_>>().join(" "));
                }
            }
        }
    }
    std::fs::write(std::env::args().nth(1).expect("output path"), out).unwrap();
}
