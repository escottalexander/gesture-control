//! Writes an SVG sheet of demonstration frames, to look at the drawings without the app.
use gesture_core::config::{ClickFinger, Gesture};
use gesture_core::demo::{self, Basic, Demo, LOOP};

fn main() {
    let rows: Vec<(&str, Box<dyn Fn(f32) -> Demo>)> = vec![
        ("swipe left", Box::new(|t| demo::gesture(Gesture::SwipeLeft, None, t))),
        ("two", Box::new(|t| demo::gesture(Gesture::Two, None, t))),
        ("thumbs up", Box::new(|t| demo::gesture(Gesture::ThumbsUp, None, t))),
        ("thumbs down", Box::new(|t| demo::gesture(Gesture::ThumbsDown, None, t))),
        ("chin", Box::new(|t| demo::gesture(Gesture::Chin, None, t))),
        ("turn off", Box::new(|t| demo::basic(Basic::TurnOff, t))),
        ("touch click", Box::new(|t| demo::basic(Basic::Click(ClickFinger::Touch), t))),
        ("ring flick", Box::new(|t| demo::basic(Basic::Click(ClickFinger::Ring), t))),

    ];
    let (cell, cols) = (120.0, 6);
    let mut svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='{}' height='{}' style='background:#16161c'>",
                          cell * cols as f32 + 100.0, cell * rows.len() as f32);
    svg += "<rect width='100%' height='100%' fill='#16161c'/>";
    for (r, (name, make)) in rows.iter().enumerate() {
        svg += &format!("<text x='4' y='{}' fill='white' font-size='12'>{name}</text>", r as f32 * cell + 60.0);
        for c in 0..cols {
            let t = LOOP * (0.1 + 0.15 * c as f32);
            let d = make(t);
            let (ox, oy) = (100.0 + c as f32 * cell, r as f32 * cell);
            svg += &format!("<rect x='{ox}' y='{oy}' width='{cell}' height='{cell}' fill='none' stroke='#333'/>");
            for (lines, color) in [(&d.faint, "#777"), (&d.lines, "#4dd980")] {
                for l in lines {
                    let pts: Vec<String> = l.iter().map(|p| format!("{},{}", ox + p.0 * cell, oy + p.1 * cell)).collect();
                    svg += &format!("<polyline points='{}' fill='none' stroke='{color}' stroke-width='2'/>", pts.join(" "));
                }
            }
        }
    }
    svg += "</svg>";
    std::fs::write(std::env::args().nth(1).expect("output path"), svg).unwrap();
}
