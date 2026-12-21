//! macOS: key presses, the cursor, scrolling, sounds and other apps, through Core Graphics and AppKit.
//! Functions marked "main thread" must be called there.
use crate::actions::AppInfo;
use gesture_core::controller::Sound;
use gesture_core::keys;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::{NSApplicationActivationPolicy, NSSound, NSWorkspace};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;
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
pub fn press(combo: &str, steps: &[bool]) -> Result<(), String> {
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
pub fn type_text(text: &str) {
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
pub fn scroll(pixels: f32) { unsafe { post(CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 1, pixels as i32, 0, 0)) } }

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
pub fn move_cursor(x: f32, y: f32, dragging: bool) {
    let (mut ids, mut n) = ([0u32; 16], 0);
    unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n) };
    let screens: Vec<CGRect> = ids[..(n as usize).min(16)].iter().map(|&d| unsafe { CGDisplayBounds(d) }).collect();
    let c = cursor();
    put_cursor(on_screen(CGPoint { x: c.x + x as f64, y: c.y + y as f64 }, &screens), dragging);
}

/// Scroll events go to whatever is under the pointer, so move it over the front window if needed.
pub fn point_at_front_window() {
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

pub fn click(n: u32) { let at = cursor(); mouse(1, at, n as i64); mouse(2, at, n as i64) }
pub fn right_click() { let at = cursor(); mouse(3, at, 1); mouse(4, at, 1) }
pub fn mouse_down() { mouse(1, cursor(), 1) }
pub fn mouse_up() { mouse(2, cursor(), 1) }

// ---- opening things ----
pub fn open_app(bundle_id: &str) -> Command { let mut c = Command::new("/usr/bin/open"); c.args(["-b", bundle_id]); c }
pub fn open_url(url: &str) -> Command { let mut c = Command::new("/usr/bin/open"); c.args(["-u", url]); c }
/// Shows a file in Finder.
pub fn reveal(path: &Path) { let _ = Command::new("/usr/bin/open").arg("-R").arg(path).spawn(); }
/// Runs a line as the login shell would, so the PATH matches Terminal's.
pub fn shell(line: &str) -> Command { let mut c = Command::new("/bin/zsh"); c.args(["-lc", line]); c }
/// Settings and recordings live here.
pub fn data_dir() -> PathBuf { PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Gesture Control") }
/// The models and MediaPipe, in the app bundle's Resources folder.
pub fn resources_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent().and_then(|p| p.parent()).map(|p| p.join("Resources")).unwrap_or_default()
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
