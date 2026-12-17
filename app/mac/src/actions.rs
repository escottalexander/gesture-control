//! Key presses, scrolling, sounds and other apps. Functions marked "main thread" must be called there.
use gesture_core::controller::{Effect, Reply, Session, Sound};
use gesture_core::keys;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::{NSApplicationActivationPolicy, NSSound, NSWorkspace};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::ffi::c_void;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[repr(C)] #[derive(Clone, Copy)] struct CGPoint { x: f64, y: f64 }
type Ref = *const c_void;
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(source: Ref) -> Ref;
    fn CGEventCreateKeyboardEvent(source: Ref, key: u16, down: bool) -> Ref;
    fn CGEventCreateScrollWheelEvent2(source: Ref, units: u32, count: u32, w1: i32, w2: i32, w3: i32) -> Ref;
    fn CGEventKeyboardSetUnicodeString(event: Ref, len: usize, text: *const u16);
    fn CGEventSetFlags(event: Ref, flags: u64);
    fn CGEventGetLocation(event: Ref) -> CGPoint;
    fn CGEventPost(tap: u32, event: Ref);
    fn CGWarpMouseCursorPosition(p: CGPoint) -> i32;
    fn CGWindowListCopyWindowInfo(options: u32, window: u32) -> *mut NSArray<NSDictionary<NSString, AnyObject>>;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: Ref) -> bool;
    fn CFRelease(r: Ref);
}

// ---- permissions ----
pub fn can_press_keys() -> bool { unsafe { AXIsProcessTrusted() } }
/// Shows the system prompt that leads to the Accessibility settings.
pub fn ask_for_keys() {
    let (key, yes) = (NSString::from_str("AXTrustedCheckOptionPrompt"), NSNumber::new_bool(true));
    unsafe {
        let options: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionaryWithObject: &*yes, forKey: &*key];
        AXIsProcessTrustedWithOptions(Retained::as_ptr(&options).cast());
    }
}

// ---- keys and scrolling ----
fn post(event: Ref) {
    if event.is_null() { return }
    unsafe { CGEventPost(0, event); CFRelease(event) }
}
fn press(combo: &str) -> Result<(), String> {
    let c = keys::parse(combo)?;
    let flags = [(c.cmd, 1u64 << 20), (c.shift, 1 << 17), (c.ctrl, 1 << 18), (c.alt, 1 << 19)]
        .iter().filter(|f| f.0).map(|f| f.1).sum();
    for down in [true, false] {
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
    let needs_keys = matches!(effect, Effect::Keys(_) | Effect::Type(_) | Effect::Scroll(_));
    if needs_keys && !can_press_keys() { return Err("Needs Accessibility permission to press keys and scroll".into()) }
    match effect {
        Effect::Sound(s) => play(s),
        Effect::Keys(k) => press(&k)?,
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
fn send(session: &str, text: &str) -> Result<(), String> {
    let path: PathBuf = std::env::temp_dir().join(format!("gesture-message-{}.txt", std::process::id()));
    std::fs::File::create(&path).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| e.to_string())?;
    // --as-user: these are your own words. Ghostex refuses it from inside a Ghostex session, so
    // the app has to be opened from Finder or the Dock.
    let r = ok(run(&ghostex()?, &["agents", "send", session, "--body-file", &path.to_string_lossy(), "--as-user"], 30));
    let _ = std::fs::remove_file(&path);
    r.map(|_| ())
}

/// Blocks until done. Call these one at a time, so a Hex start always finishes before its stop.
pub fn perform_slow(effect: Effect, hex: &str) -> Option<Reply> {
    let fail = |what: &str, r: Result<String, String>| r.err().map(|e| Reply::Failed(format!("{what}: {e}")));
    match effect {
        Effect::HexStart => Some(Reply::HexStarted(ok(run(hex, &["dictation", "start"], 15)).map(|_| ()))),
        Effect::HexStopAndPaste => Some(Reply::Pasted(ok(run(hex, &["dictation", "stop"], 15)).map(|_| ()))),
        Effect::HexStopAndReturn => Some(Reply::Transcript(match run(hex, &["dictation", "stop", "--print"], 70) {
            Ok((Some(4), ..)) => Ok(String::new()), // no speech heard
            r => ok(r).map(|t| t.trim().to_string()),
        })),
        Effect::HexCancel => fail("Hex", ok(run(hex, &["dictation", "cancel"], 15))),
        Effect::ListSessions => Some(Reply::Sessions(
            ghostex().and_then(|g| ok(run(&g, &["sessions", "--json"], 15))).and_then(|j| parse_sessions(&j)))),
        Effect::FocusSession(id) => fail("Couldn't show that session", ghostex().and_then(|g| ok(run(&g, &["focus", &id], 15)))),
        Effect::Send { session, text } => Some(Reply::Sent(send(&session, &text))),
        Effect::OpenApp(b) => fail("Couldn't open the app", ok(run("/usr/bin/open", &["-b", &b], 15))),
        Effect::OpenUrl(u) => fail("Couldn't open the link", ok(run("/usr/bin/open", &["-u", &u], 15))),
        Effect::Run(c) => fail("Command", ok(run("/bin/zsh", &["-lc", &c], 60))),
        _ => None,
    }
}
