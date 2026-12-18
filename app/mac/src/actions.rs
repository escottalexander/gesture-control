//! Key presses, the cursor, scrolling, sounds and other apps. Functions marked "main thread" must be called there.
use gesture_core::controller::{Effect, Reply, Session, Sound};
use gesture_core::config::{DictateWith, Dictation};
use gesture_core::keys;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::{NSApplicationActivationPolicy, NSSound, NSWorkspace};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::ffi::c_void;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[repr(C)] #[derive(Clone, Copy, Debug, PartialEq)] struct CGPoint { x: f64, y: f64 }
#[repr(C)] #[derive(Clone, Copy, Debug)] struct CGRect { x: f64, y: f64, w: f64, h: f64 }
type Ref = *const c_void;
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(source: Ref) -> Ref;
    fn CGEventCreateKeyboardEvent(source: Ref, key: u16, down: bool) -> Ref;
    fn CGEventCreateScrollWheelEvent2(source: Ref, units: u32, count: u32, w1: i32, w2: i32, w3: i32) -> Ref;
    fn CGEventKeyboardSetUnicodeString(event: Ref, len: usize, text: *const u16);
    fn CGEventSetFlags(event: Ref, flags: u64);
    fn CGEventGetLocation(event: Ref) -> CGPoint;
    fn CGEventCreateMouseEvent(source: Ref, kind: u32, at: CGPoint, button: u32) -> Ref;
    fn CGEventSetIntegerValueField(event: Ref, field: u32, value: i64);
    fn CGGetActiveDisplayList(max: u32, list: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGEventPost(tap: u32, event: Ref);
    fn CGWarpMouseCursorPosition(p: CGPoint) -> i32;
    fn CGWindowListCopyWindowInfo(options: u32, window: u32) -> *mut NSArray<NSDictionary<NSString, AnyObject>>;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: Ref) -> bool;
    fn CFRelease(r: Ref);
}

// ---- permissions ----
pub fn can_press_keys() -> bool { unsafe { AXIsProcessTrusted() } }
/// Adds the app to the Accessibility list and opens it. macOS shows its own prompt only the first
/// time, so the settings page is always opened as well.
pub fn ask_for_keys() {
    let (key, yes) = (NSString::from_str("AXTrustedCheckOptionPrompt"), NSNumber::new_bool(true));
    unsafe {
        let options: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionaryWithObject: &*yes, forKey: &*key];
        AXIsProcessTrustedWithOptions(Retained::as_ptr(&options).cast());
    }
    let _ = Command::new("/usr/bin/open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility").spawn();
}

// ---- keys and scrolling ----
fn post(event: Ref) {
    if event.is_null() { return }
    unsafe { CGEventPost(0, event); CFRelease(event) }
}
fn press(combo: &str, steps: &[bool]) -> Result<(), String> {
    if let Some((code, flags)) = keys::lone_modifier(combo) {
        for &down in steps {
            unsafe {
                let e = CGEventCreateKeyboardEvent(std::ptr::null(), code, down);
                if !e.is_null() { CGEventSetFlags(e, if down { flags } else { 0 }) }
                post(e);
            }
        }
        return Ok(());
    }
    let c = keys::parse(combo)?;
    let flags = [(c.cmd, 1u64 << 20), (c.shift, 1 << 17), (c.ctrl, 1 << 18), (c.alt, 1 << 19)]
        .iter().filter(|f| f.0).map(|f| f.1).sum::<u64>() | c.special_flags();
    for &down in steps {
        unsafe {
            let e = CGEventCreateKeyboardEvent(std::ptr::null(), c.code, down);
            if !e.is_null() { CGEventSetFlags(e, flags) }
            post(e);
        }
    }
    Ok(())
}
fn type_text(text: &str) {
    // Events hold about 20 characters each; splitting by character keeps emoji whole.
    for ch in text.chars() {
        let mut buf = [0u16; 2];
        let units = ch.encode_utf16(&mut buf);
        for down in [true, false] {
            unsafe {
                let e = CGEventCreateKeyboardEvent(std::ptr::null(), 0, down);
                if !e.is_null() { CGEventSetFlags(e, 0); CGEventKeyboardSetUnicodeString(e, units.len(), units.as_ptr()) }
                post(e);
            }
        }
    }
}
fn scroll(pixels: f32) { unsafe { post(CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 1, pixels as i32, 0, 0)) } }

// ---- the cursor ----
/// Where we last put the cursor. Reading it back straight after a move can give the old place.
static CURSOR: Mutex<Option<(CGPoint, Instant)>> = Mutex::new(None);

fn cursor() -> CGPoint {
    if let Ok(c) = CURSOR.lock() && let Some((p, at)) = *c && at.elapsed() < Duration::from_millis(120) { return p }
    unsafe {
        let e = CGEventCreate(std::ptr::null());
        if e.is_null() { return CGPoint { x: 0.0, y: 0.0 } }
        let p = CGEventGetLocation(e);
        CFRelease(e);
        p
    }
}
fn mouse(kind: u32, at: CGPoint, clicks: i64) {
    // Right button events are 3 and 4; the rest use the left button.
    let button = if matches!(kind, 3 | 4) { 1 } else { 0 };
    unsafe {
        let e = CGEventCreateMouseEvent(std::ptr::null(), kind, at, button);
        if !e.is_null() {
            if clicks > 0 { CGEventSetIntegerValueField(e, 1, clicks) }
            // A Control key still held from a shortcut would turn this into a right click.
            CGEventSetFlags(e, 0);
        }
        post(e);
    }
}
fn put_cursor(at: CGPoint, dragging: bool) {
    mouse(if dragging { 6 } else { 5 }, at, 0);
    if let Ok(mut c) = CURSOR.lock() { *c = Some((at, Instant::now())) }
}
/// Keeps a point on one of the screens.
fn on_screen(p: CGPoint, screens: &[CGRect]) -> CGPoint {
    let inside = |s: &CGRect| CGPoint { x: p.x.clamp(s.x, s.x + s.w - 1.0), y: p.y.clamp(s.y, s.y + s.h - 1.0) };
    screens.iter().map(inside).min_by(|a, b| (a.x - p.x).hypot(a.y - p.y).total_cmp(&(b.x - p.x).hypot(b.y - p.y))).unwrap_or(p)
}
fn move_cursor(x: f32, y: f32, dragging: bool) {
    let (mut ids, mut n) = ([0u32; 16], 0);
    unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n) };
    let screens: Vec<CGRect> = ids[..(n as usize).min(16)].iter().map(|&d| unsafe { CGDisplayBounds(d) }).collect();
    let c = cursor();
    put_cursor(on_screen(CGPoint { x: c.x + x as f64, y: c.y + y as f64 }, &screens), dragging);
}

/// Scroll events go to whatever is under the pointer, so move it over the front window if needed.
fn point_at_front_window() {
    let Some(pid) = NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| a.processIdentifier()) else { return };
    unsafe {
        let Some(list) = Retained::from_raw(CGWindowListCopyWindowInfo(1 | 16, 0)) else { return };
        for w in list.iter() {
            let num = |d: &NSDictionary<NSString, AnyObject>, k: &str| -> f64 {
                d.objectForKey(&NSString::from_str(k)).map_or(0.0, |v| msg_send![&*v, doubleValue])
            };
            let Some(b) = w.objectForKey(&NSString::from_str("kCGWindowBounds")) else { continue };
            let b: Retained<NSDictionary<NSString, AnyObject>> = Retained::cast_unchecked(b);
            let (x, y, wd, h) = (num(&b, "X"), num(&b, "Y"), num(&b, "Width"), num(&b, "Height"));
            if num(&w, "kCGWindowOwnerPID") as i32 != pid || num(&w, "kCGWindowLayer") != 0.0 || h < 200.0 { continue }
            let e = CGEventCreate(std::ptr::null());
            if e.is_null() { return }
            let p = CGEventGetLocation(e);
            CFRelease(e);
            if !(x < p.x && p.x < x + wd && y < p.y && p.y < y + h) {
                CGWarpMouseCursorPosition(CGPoint { x: x + wd / 2.0, y: y + h / 2.0 });
            }
            return;
        }
    }
}

// ---- other apps (main thread) ----
#[derive(Clone, Debug, PartialEq)]
pub struct AppInfo { pub name: String, pub bundle_id: String }

pub fn front_app() -> Option<AppInfo> {
    let a = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    Some(AppInfo { bundle_id: a.bundleIdentifier()?.to_string(), name: a.localizedName()?.to_string() })
}
/// Apps with a Dock icon, by name.
pub fn running_apps() -> Vec<AppInfo> {
    let mut apps: Vec<AppInfo> = NSWorkspace::sharedWorkspace().runningApplications().iter()
        .filter(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .filter_map(|a| Some(AppInfo { bundle_id: a.bundleIdentifier()?.to_string(), name: a.localizedName()?.to_string() }))
        .collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps.dedup_by(|a, b| a.bundle_id == b.bundle_id);
    apps
}
pub fn play(sound: Sound) {
    let name = match sound {
        Sound::Wake => "Tink", Sound::Select => "Pop", Sound::Ready => "Glass",
        Sound::Sent => "Hero", Sound::Cancel => "Bottle", Sound::Error => "Basso",
    };
    if let Some(s) = NSSound::soundNamed(&NSString::from_str(name)) { s.stop(); s.play(); }
}

/// Carries out quick effects on the main thread. Returns the effect if it belongs on the worker.
pub fn perform_now(effect: Effect) -> Result<Option<Effect>, String> {
    let needs_keys = matches!(effect, Effect::Keys(_) | Effect::Type(_) | Effect::Scroll(_)
        | Effect::MoveCursor { .. } | Effect::Click(_) | Effect::RightClick | Effect::MouseDown);
    if needs_keys && !can_press_keys() { return Err("Needs Accessibility access. Click Allow in the Gesture Control window".into()) }
    match effect {
        Effect::Sound(s) => play(s),
        Effect::Keys(k) => press(&k, &[true, false])?,
        Effect::MoveCursor { x, y, dragging } => move_cursor(x, y, dragging),
        Effect::Click(n) => { let at = cursor(); mouse(1, at, n as i64); mouse(2, at, n as i64) }
        Effect::RightClick => { let at = cursor(); mouse(3, at, 1); mouse(4, at, 1) }
        Effect::MouseDown => mouse(1, cursor(), 1),
        Effect::MouseUp => mouse(2, cursor(), 1),
        Effect::Type(t) => type_text(&t),
        Effect::Scroll(v) => scroll(v),
        Effect::PointAtFrontWindow => point_at_front_window(),
        other => return Ok(Some(other)),
    }
    Ok(None)
}

// ---- slower things (worker thread) ----
fn run(program: &str, args: &[&str], seconds: u64) -> Result<(Option<i32>, String, String), String> {
    let mut child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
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

fn ghostex() -> Result<String, String> {
    let home = std::env::var("HOME").unwrap_or_default();
    ["/opt/homebrew/bin/ghostex".to_string(), "/usr/local/bin/ghostex".into(), format!("{home}/.local/bin/ghostex")]
        .into_iter().find(|p| std::path::Path::new(p).exists()).ok_or("Ghostex isn't installed".into())
}
pub fn parse_sessions(json: &str) -> Result<Vec<Session>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(v["sessions"].as_array().ok_or("unexpected reply")?.iter()
        .filter(|s| s["agentName"].is_string())
        .filter_map(|s| Some(Session { id: s["globalRef"].as_str()?.into(),
                                       title: s["title"].as_str().unwrap_or("Untitled").into() })).collect())
}
#[derive(Clone, Copy, PartialEq)]
enum Step { Start, Stop, Cancel }

/// Drives whichever dictation app is set up.
fn dictate(hex: &str, d: &Dictation, step: Step) -> Result<(), String> {
    let keys_ok = || if can_press_keys() { Ok(()) } else { Err("needs Accessibility access".to_string()) };
    match d.with {
        DictateWith::Hex => {
            let word = match step { Step::Start => "start", Step::Stop => "stop", Step::Cancel => "cancel" };
            ok(run(hex, &["dictation", word], 15)).map(|_| ())
        }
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
            ok(run("/bin/zsh", &["-lc", command], 30)).map(|_| ())
        }
    }
}

/// Blocks until done. Call these one at a time, so a Hex start always finishes before its stop.
/// `hex` is where Hex is.
pub fn perform_slow(effect: Effect, hex: &str, d: &Dictation) -> Option<Reply> {
    let fail = |what: &str, r: Result<String, String>| r.err().map(|e| Reply::Failed(format!("{what}: {e}")));
    match effect {
        Effect::DictateStart => Some(Reply::DictateStarted(dictate(hex, d, Step::Start))),
        Effect::DictateStop => Some(Reply::Pasted(dictate(hex, d, Step::Stop))),
        Effect::DictateCancel => dictate(hex, d, Step::Cancel).err().map(|e| Reply::Failed(format!("{}: {e}", d.app()))),
        Effect::ListSessions => Some(Reply::Sessions(
            ghostex().and_then(|g| ok(run(&g, &["sessions", "--json"], 15))).and_then(|j| parse_sessions(&j)))),
        Effect::FocusSession(id) => fail("Couldn't show that session", ghostex().and_then(|g| ok(run(&g, &["focus", &id], 15)))),
        Effect::OpenApp(b) => fail("Couldn't open the app", ok(run("/usr/bin/open", &["-b", &b], 15))),
        Effect::OpenUrl(u) => fail("Couldn't open the link", ok(run("/usr/bin/open", &["-u", &u], 15))),
        Effect::Run(c) => fail("Command", ok(run("/bin/zsh", &["-lc", &c], 60))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_stays_on_a_screen() {
        let screens = [CGRect { x: 0.0, y: 0.0, w: 1000.0, h: 600.0 }, CGRect { x: 1000.0, y: 100.0, w: 500.0, h: 500.0 }];
        let at = |x, y| { let p = on_screen(CGPoint { x, y }, &screens); (p.x, p.y) };
        assert_eq!(at(1200.0, 300.0), (1200.0, 300.0));
        assert_eq!(at(-50.0, 700.0), (0.0, 599.0));
        assert_eq!(at(1200.0, 50.0), (1200.0, 100.0));
    }
}
