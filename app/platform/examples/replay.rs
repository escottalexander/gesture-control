//! cargo run -p gesture-mac --example replay -- list.txt resources-folder
use gesture_platform::camera::{Source, Tracker};
use std::{sync::mpsc, time::Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (tx, rx) = mpsc::channel();
    let (start, mut last, mut n) = (Instant::now(), String::new(), 0);
    let _tracker = Tracker::start(Source::Replay((&a[1]).into()), (&a[2]).into(), move |u| { let _ = tx.send(u); });
    for u in rx {
        match u {
            Ok(u) => {
                n += 1;
                let name = |h: &Option<gesture_core::poses::Hand>| h.as_ref().map_or("no hand", |h| h.pose.label());
                let face = u.scene.face.as_ref().map_or("no face".into(), |f| format!("face turned {:.1}", f.turn()));
                let pose = format!("{}, {}, {face}", name(&u.scene.hand), name(&u.scene.other));
                if pose != last { println!("frame {n}: {pose}"); last = pose }
            }
            Err(e) => { println!("{e}: {n} frames in {:.1}s", start.elapsed().as_secs_f32()); break }
        }
    }
    println!("cameras: {:?}", gesture_platform::camera::names());
    println!("front: {:?}, can press keys: {}", gesture_platform::actions::front_app(), gesture_platform::actions::can_press_keys());
}
