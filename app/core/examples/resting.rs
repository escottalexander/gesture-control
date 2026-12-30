//! A chin or cheek resting on a hand for a minute at a time, against scrolling, moving the cursor and the rest
//! done on purpose: how often the first sets something off, and how often and how late the second counts.
//! Everyone has scrolled once before, beside their face; set FRESH=1 for the very first moments.
//! cargo run --release -p gesture-core --example resting [-- how-many seed seconds]
#[path = "../tests/moves/mod.rs"]
mod moves;
use gesture_core::config::{Config, Gesture};
use gesture_core::controller::Controller;
use gesture_core::poses::Scene;
use gesture_core::recognizer::Event;
use moves::{Dice, Person, Place, Trial};
use std::collections::BTreeMap;

/// `before` comes first in the same session.
fn play(before: Option<&Trial>, t: &Trial, config: &Config, mut see: impl FnMut(f64, Event)) {
    let mut c = Controller::new(config.clone());
    c.rec.awake = true;
    if let Some(b) = before {
        let mut scene = Scene::default();
        for f in &b.frames { scene = scene.next(&f.raw_hands(), f.face(), f.aspect); c.rec.update(&scene, 50.0 + f.t); }
    }
    let mut scene = Scene::default();
    for f in &t.frames {
        scene = scene.next(&f.raw_hands(), f.face(), f.aspect);
        for e in c.rec.update(&scene, 100.0 + f.t) { see(f.t, e) }
    }
}

#[derive(Default, Clone)]
struct Tally { n: usize, minutes: f64, scrolled: usize, scroll: f64, cursor: usize, chin: usize, chins: usize, other: usize, did: BTreeMap<String, usize>, hit: usize, late: Vec<f64>, broken: usize }
impl Tally { fn add(&mut self, o: Tally) { self.n += o.n; self.minutes += o.minutes; self.scrolled += o.scrolled; self.scroll += o.scroll; self.cursor += o.cursor; self.chin += o.chin; self.chins += o.chins; self.other += o.other; self.hit += o.hit; self.broken += o.broken; self.late.extend(o.late); for (k, v) in o.did { *self.did.entry(k).or_default() += v } } }

fn rest(kind: &'static str, seed: u64, seconds: f32, config: &Config) -> Tally {
    let mut d = Dice::new(seed);
    let p = Person::any(&mut d);
    let t = moves::resting(p, kind, seconds, &mut d);
    let (mut r, mut scrolls, mut grabs) = (Tally { n: 1, minutes: t.frames.last().unwrap().t / 60.0, ..Tally::default() }, 0, 0);
    let mut other = 0;
    let once = moves::real(p, "scrolling down", Place::Beside, &mut Dice::new(seed + 77));
    play(std::env::var("FRESH").is_err().then_some(&once), &t, config, |_, e| match e {
        Event::Scroll(_) => scrolls += 1,
        Event::Grab | Event::Click(_) | Event::RightClick | Event::DragStart | Event::Zoom(_) => grabs += 1,
        Event::Do(Gesture::Chin) => r.chins += 1,
        Event::Do(g) => { other += 1; *r.did.entry(g.name()).or_default() += 1 }
        Event::Sleep | Event::Fist => { other += 1; *r.did.entry(format!("{e:?}")).or_default() += 1 }
        _ => {}
    });
    (r.scrolled, r.scroll, r.cursor, r.chin, r.other) = ((scrolls > 0) as usize, scrolls as f64 / 30.0, (grabs > 0) as usize, (r.chins > 0) as usize, (other > 0) as usize);
    r
}
fn real(kind: &'static str, place: Place, seed: u64, config: &Config) -> Tally {
    let mut d = Dice::new(seed);
    let p = Person::any(&mut d);
    let t = moves::real(p, kind, place, &mut d);
    let (mut first, mut ended, mut wrong, mut before) = (None, 0, 0, None::<f64>);
    let last = t.frames.last().unwrap().t - 1.4;
    // Someone who has scrolled today, once, the usual way.
    let once = moves::real(p, "scrolling down", Place::Beside, &mut Dice::new(seed + 77));
    play(std::env::var("FRESH").is_err().then_some(&once), &t, config, |at, e| {
        let yes = match (kind, e) { ("scrolling up", Event::Scroll(v)) => v > 0.0, ("scrolling down" | "a long scroll", Event::Scroll(v)) => v < 0.0, ("moving the cursor", Event::Grab) => true,
            ("finger on chin", Event::Do(g)) => g == Gesture::Chin, ("two fingers up", Event::Do(g)) => g == Gesture::Two, _ => false };
        if yes { first.get_or_insert(at); if kind == "a long scroll" && before.is_some_and(|b| at - b > 0.5) { ended += 1 } before = Some(at) }
        if at < last && matches!((kind, e), ("moving the cursor", Event::Release) | ("finger on chin", Event::End(Gesture::Chin))) { ended += 1 }
        if kind == "finger on chin" && matches!(e, Event::Scroll(_)) { wrong += 1 }
    });
    if kind == "a long scroll" && before.is_some_and(|b| b < last - 0.5) { ended += 1 }
    Tally { n: 1, hit: first.is_some() as usize, late: first.map(|f| f - t.onset as f64).into_iter().collect(), broken: (ended > 0) as usize, scrolled: (wrong > 0) as usize, ..Tally::default() }
}
fn many(each: usize, one: impl Fn(u64) -> Tally + Sync) -> Tally {
    let threads = 8;
    let mut all = Tally::default();
    std::thread::scope(|s| {
        let v: Vec<_> = (0..threads).map(|k| { let one = &one; s.spawn(move || { let mut a = Tally::default(); for n in (k..each).step_by(threads) { a.add(one(n as u64)) } a }) }).collect();
        for h in v { all.add(h.join().unwrap()) }
    });
    all
}

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<u64>().expect("a number"));
    let (each, seed, seconds) = (args.next().unwrap_or(64) as usize, args.next().unwrap_or(1), args.next().unwrap_or(60) as f32);
    let config = Config::default();
    let pct = |a: usize, n: usize| 100.0 * a as f64 / n.max(1) as f64;
    println!("{each} people a line, {seconds} s each\n{:<28}{:>10}{:>12}{:>9}{:>9}{:>12}{:>9}", "Resting (share of people)", "scrolled", "s a minute", "cursor", "other", "dictation", "a minute");
    let mut all = Tally::default();
    for (k, kind) in moves::RESTS.into_iter().enumerate() {
        let r = many(each, |n| rest(kind, seed + 1000 * n + k as u64, seconds, &config));
        println!("{kind:<28}{:>9.1}%{:>12.2}{:>8.1}%{:>8.1}%{:>11.1}%{:>9.2}  {:?}", pct(r.scrolled, r.n), r.scroll / r.minutes, pct(r.cursor, r.n), pct(r.other, r.n), pct(r.chin, r.n), r.chins as f64 / r.minutes, r.did);
        all.add(r);
    }
    println!("{:<28}{:>9.1}%{:>12.2}{:>8.1}%{:>8.1}%{:>11.1}%{:>9.2}", "all", pct(all.scrolled, all.n), all.scroll / all.minutes, pct(all.cursor, all.n), pct(all.other, all.n), pct(all.chin, all.n), all.chins as f64 / all.minutes);
    println!("\n{:<34}{:>8}{:>11}{:>11}{:>13}", "On purpose", "missed", "half by", "95% by", "broken off");
    for (k, kind) in moves::REAL.into_iter().enumerate() {
        for place in [Place::Beside, Place::Close, Place::InFront] {
            if kind == "finger on chin" && place != Place::Beside { continue }
            let mut r = many(4 * each, |n| real(kind, place, seed + 500_000 + 1000 * n + k as u64, &config));
            r.late.sort_by(f64::total_cmp);
            let q = |f: f64| r.late.get((f * r.late.len() as f64) as usize).copied().unwrap_or(f64::NAN);
            let name = if kind == "finger on chin" { kind.to_string() } else { format!("{kind}, {}", match place { Place::Beside => "beside face", Place::Close => "close to it", Place::InFront => "in front of it" }) };
            println!("{name:<34}{:>7.1}%{:>9.2} s{:>9.2} s{:>12.1}%{}", pct(r.n - r.hit, r.n), q(0.5), q(0.95), pct(r.broken, r.n), if kind == "finger on chin" { format!("  scrolled {:.1}%", pct(r.scrolled, r.n)) } else { String::new() });
        }
    }
}
