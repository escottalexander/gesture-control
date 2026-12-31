//! Carrying out what the controller asks for: key presses, the cursor, sounds, dictation, and
//! opening apps, links and commands. The system's part is in `sys`.
use crate::sys;
use gesture_core::config::{DictateWith, Dictation};
use gesture_core::controller::{Effect, Reply};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub use sys::system::{ask_for_keys, can_press_keys, front_app, play, running_apps};

/// A running app: its name and its id (a bundle id on a Mac, the program's name on Windows, its
/// window class on Linux).
#[derive(Clone, Debug, PartialEq)]
pub struct AppInfo { pub name: String, pub bundle_id: String }

/// Shows a file in the system's file browser.
pub fn reveal(path: &std::path::Path) { sys::system::reveal(path) }
/// Opens or switches to an app, waiting until the system has started it.
pub fn open_app(id: &str) -> Result<(), String> { ok(run(sys::system::open_app(id), 15)).map(|_| ()) }
/// Where settings and recordings are kept.
pub fn data_dir() -> std::path::PathBuf { sys::system::data_dir() }
/// Where MediaPipe and the models are.
pub fn resources_dir() -> std::path::PathBuf { sys::system::resources_dir() }

/// Carries out quick effects on the main thread. Returns the effect if it belongs on the worker.
pub fn perform_now(effect: Effect) -> Result<Option<Effect>, String> {
    let needs_keys = matches!(effect, Effect::Keys(_) | Effect::Type(_) | Effect::Scroll(_)
        | Effect::MoveCursor { .. } | Effect::Click(_) | Effect::RightClick | Effect::MouseDown);
    if needs_keys && !can_press_keys() { return Err(sys::NO_KEYS.into()) }
    match effect {
        Effect::Sound(s) => play(s),
        Effect::Keys(k) => press(&k, &[true, false])?,
        Effect::MoveCursor { x, y, dragging } => sys::system::move_cursor(x, y, dragging),
        Effect::Click(n) => sys::system::click(n as u32),
        Effect::RightClick => sys::system::right_click(),
        Effect::MouseDown => sys::system::mouse_down(),
        Effect::MouseUp => sys::system::mouse_up(),
        Effect::Type(t) => sys::system::type_text(&t),
        Effect::Scroll(v) => sys::system::scroll(v),
        Effect::PointAtFrontWindow => sys::system::point_at_front_window(),
        other => return Ok(Some(other)),
    }
    Ok(None)
}

// ---- slower things (worker thread) ----
fn press(combo: &str, steps: &[bool]) -> Result<(), String> { sys::system::press(combo, steps) }

pub(crate) fn run(mut command: Command, seconds: u64) -> Result<(Option<i32>, String, String), String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("Couldn't run {program}: {e}"))?;
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| std::thread::spawn(move || {
        let mut s = vec![];
        if let Some(mut p) = pipe { let _ = p.read_to_end(&mut s); }
        String::from_utf8_lossy(&s).into_owned()
    });
    let out = read(child.stdout.take().map(|p| Box::new(p) as _));
    let err = read(child.stderr.take().map(|p| Box::new(p) as _));
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if Instant::now() > deadline => { let _ = child.kill(); let _ = child.wait(); return Err("took too long".into()) }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    Ok((status.code(), out.join().unwrap_or_default(), err.join().unwrap_or_default()))
}
fn ok(r: Result<(Option<i32>, String, String), String>) -> Result<String, String> {
    let (code, out, err) = r?;
    if code == Some(0) { return Ok(out) }
    let text = if err.trim().is_empty() { &out } else { &err };
    Err(text.trim().lines().next().unwrap_or("it failed without saying why").chars().take(160).collect())
}

#[derive(Clone, Copy, PartialEq)]
enum Step { Start, Stop, Cancel }

/// Drives whichever dictation app is set up.
fn dictate(d: &Dictation, step: Step) -> Result<(), String> {
    let keys_ok = || if can_press_keys() { Ok(()) } else { Err(sys::NO_KEYS.to_string()) };
    match d.with {
        DictateWith::Keys => {
            keys_ok()?;
            if d.keys.trim().is_empty() { return Err("choose its shortcut in Settings".into()) }
            match (step, d.hold) {
                (Step::Start, true) => press(&d.keys, &[true]),
                (Step::Start | Step::Stop, false) => press(&d.keys, &[true, false]),
                (Step::Stop, true) => press(&d.keys, &[false]),
                (Step::Cancel, hold) => {
                    if !d.cancel_keys.trim().is_empty() { press(&d.cancel_keys, &[true, false])? }
                    if hold { press(&d.keys, &[false]) } else if d.cancel_keys.trim().is_empty() { press(&d.keys, &[true, false]) } else { Ok(()) }
                }
            }
        }
        DictateWith::Commands => {
            let command = match step { Step::Start => &d.start, Step::Stop => &d.stop, Step::Cancel => &d.cancel };
            if command.trim().is_empty() { return if step == Step::Cancel { Ok(()) } else { Err("set its commands in Settings".into()) } }
            ok(run(sys::system::shell(command), 30)).map(|_| ())
        }
    }
}

/// Blocks until done. Call these one at a time, so dictation always starts before it stops.
pub fn perform_slow(effect: Effect, d: &Dictation) -> Option<Reply> {
    let fail = |what: &str, r: Result<String, String>| r.err().map(|e| Reply::Failed(format!("{what}: {e}")));
    match effect {
        Effect::DictateStart => Some(Reply::DictateStarted(dictate(d, Step::Start))),
        Effect::DictateStop => Some(Reply::Pasted(dictate(d, Step::Stop))),
        Effect::DictateCancel => dictate(d, Step::Cancel).err().map(|e| Reply::Failed(format!("{}: {e}", d.app()))),
        Effect::OpenApp(b) => fail("Couldn't open the app", ok(run(sys::system::open_app(&b), 15))),
        Effect::OpenUrl(u) => fail("Couldn't open the link", ok(run(sys::system::open_url(&u), 15))),
        Effect::Run(c) => fail("Command", ok(run(sys::system::shell(&c), 60))),
        _ => None,
    }
}

