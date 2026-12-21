//! Linux: key presses and the mouse through enigo (X11), the app in front from the window
//! manager, sounds from the desktop's sound theme.
//!
//! Wayland doesn't let apps press keys in other apps or see which one is in front, so on Wayland
//! gestures work in apps that run through XWayland, and "all apps" settings are used everywhere.
use crate::actions::AppInfo;
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use gesture_core::controller::Sound;
use gesture_core::keys;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, Window};
use x11rb::rust_connection::RustConnection;

thread_local! {
    static ENIGO: RefCell<Option<Enigo>> = const { RefCell::new(None) };
    static X: RefCell<Option<(RustConnection, Window)>> = const { RefCell::new(None) };
}

fn with_enigo<T>(f: impl FnOnce(&mut Enigo) -> T) -> Result<T, String> {
    ENIGO.with(|e| {
        let mut e = e.borrow_mut();
        if e.is_none() { *e = Some(Enigo::new(&Settings::default()).map_err(|err| format!("Can't press keys here: {err}"))?) }
        Ok(f(e.as_mut().expect("just made")))
    })
}

/// Only an X11 session lets one app press keys in another.
fn on_x11() -> bool { std::env::var_os("DISPLAY").is_some() }

// ---- permissions ----
pub fn can_press_keys() -> bool { on_x11() }
pub fn ask_for_keys() {}

// ---- keys ----
/// The X keysym for a key name, as `keys` writes them.
fn keysym(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.clone().next()) {
        return c.is_ascii_graphic().then_some(c.to_ascii_lowercase() as u32);
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) { return Some(0xFFBD + n) }
    Some(match name {
        "return" => 0xFF0D, "tab" => 0xFF09, "space" => 0x20, "backspace" => 0xFF08, "escape" => 0xFF1B, "delete" => 0xFFFF,
        "insert" => 0xFF63, "home" => 0xFF50, "end" => 0xFF57, "pageup" => 0xFF55, "pagedown" => 0xFF56,
        "left" => 0xFF51, "up" => 0xFF52, "right" => 0xFF53, "down" => 0xFF54, "print" => 0xFF61, "menu" => 0xFF67,
        _ => return None,
    })
}
fn lone_key(name: &str) -> Option<u32> {
    Some(match keys::lone_modifier_name(name)? {
        "left control" => 0xFFE3, "right control" => 0xFFE4, "left shift" => 0xFFE1, "right shift" => 0xFFE2,
        "left option" => 0xFFE9, "right option" => 0xFFEA, "left command" => 0xFFEB, "right command" => 0xFFEC,
        _ => return None,
    })
}

/// Presses (true) and lets go (false) of a shortcut, in that order.
pub fn press(combo: &str, steps: &[bool]) -> Result<(), String> {
    let direction = |down: bool| if down { Direction::Press } else { Direction::Release };
    if let Some(sym) = lone_key(combo) {
        return with_enigo(|e| steps.iter().try_for_each(|&down| e.key(Key::Other(sym), direction(down))))?.map_err(|e| e.to_string());
    }
    if keys::lone_modifier_name(combo).is_some() { return Err(format!("Linux has no \"{combo}\" key")) }
    let c = keys::parse(combo)?;
    let key = keysym(&c.key).ok_or_else(|| format!("Linux has no \"{}\" key", c.key))?;
    let held: Vec<Key> = [(c.ctrl || c.cmd, Key::Control), (c.shift, Key::Shift), (c.alt, Key::Alt), (c.sup, Key::Meta)]
        .into_iter().filter(|m| m.0).map(|m| m.1).collect();
    with_enigo(|e| -> Result<(), enigo::InputError> {
        for &down in steps {
            if down {
                for m in &held { e.key(*m, Direction::Press)? }
                e.key(Key::Other(key), Direction::Press)?;
            } else {
                e.key(Key::Other(key), Direction::Release)?;
                for m in held.iter().rev() { e.key(*m, Direction::Release)? }
            }
        }
        Ok(())
    })?.map_err(|e| e.to_string())
}
pub fn type_text(text: &str) { let _ = with_enigo(|e| e.text(text)); }

// ---- the mouse ----
/// Scrolls by a number of pixels, up when positive. X11 scrolls in steps of the wheel, so the
/// pixels add up to whole steps.
pub fn scroll(pixels: f32) {
    static LEFT: Mutex<f32> = Mutex::new(0.0);
    let Ok(mut left) = LEFT.lock() else { return };
    *left += pixels / 60.0;
    let steps = left.trunc();
    *left -= steps;
    // enigo scrolls down for positive numbers.
    if steps != 0.0 { let _ = with_enigo(|e| e.scroll(-steps as i32, Axis::Vertical)); }
}
pub fn move_cursor(x: f32, y: f32, _dragging: bool) {
    static LEFT: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));
    let Ok(mut left) = LEFT.lock() else { return };
    let (dx, dy) = (left.0 + x, left.1 + y);
    *left = (dx.fract(), dy.fract());
    let _ = with_enigo(|e| e.move_mouse(dx.trunc() as i32, dy.trunc() as i32, Coordinate::Rel));
}
pub fn click(n: u32) { let _ = with_enigo(|e| (0..n.max(1)).try_for_each(|_| e.button(Button::Left, Direction::Click))); }
pub fn right_click() { let _ = with_enigo(|e| e.button(Button::Right, Direction::Click)); }
pub fn mouse_down() { let _ = with_enigo(|e| e.button(Button::Left, Direction::Press)); }
pub fn mouse_up() { let _ = with_enigo(|e| e.button(Button::Left, Direction::Release)); }

/// Scrolling goes to the window under the pointer, so move it over the front window if needed.
pub fn point_at_front_window() {
    let _ = with_x(|conn, root| -> Option<()> {
        let w = active_window(conn, root)?;
        let g = conn.get_geometry(w).ok()?.reply().ok()?;
        let at = conn.translate_coordinates(w, root, 0, 0).ok()?.reply().ok()?;
        let p = conn.query_pointer(root).ok()?.reply().ok()?;
        let (x, y, w2, h) = (at.dst_x as i32, at.dst_y as i32, g.width as i32, g.height as i32);
        let (px, py) = (p.root_x as i32, p.root_y as i32);
        if h >= 200 && !(x < px && px < x + w2 && y < py && py < y + h) {
            let _ = with_enigo(|e| e.move_mouse(x + w2 / 2, y + h / 2, Coordinate::Abs));
        }
        Some(())
    });
}

// ---- other apps ----
fn with_x<T>(f: impl FnOnce(&RustConnection, Window) -> Option<T>) -> Option<T> {
    if !on_x11() { return None }
    X.with(|x| {
        let mut x = x.borrow_mut();
        if x.is_none() {
            let (conn, screen) = x11rb::connect(None).ok()?;
            let root = conn.setup().roots.get(screen)?.root;
            *x = Some((conn, root));
        }
        let (conn, root) = x.as_ref()?;
        let answer = f(conn, *root);
        if answer.is_none() && conn.flush().is_err() { *x = None } // reconnect next time
        answer
    })
}
fn atom(conn: &RustConnection, name: &[u8]) -> Option<u32> { Some(conn.intern_atom(false, name).ok()?.reply().ok()?.atom) }
fn active_window(conn: &RustConnection, root: Window) -> Option<Window> {
    let reply = conn.get_property(false, root, atom(conn, b"_NET_ACTIVE_WINDOW")?, AtomEnum::WINDOW, 0, 1).ok()?.reply().ok()?;
    reply.value32()?.next().filter(|&w| w != 0)
}
/// A window's class, such as "firefox": the id apps go by on Linux.
fn class_of(conn: &RustConnection, w: Window) -> Option<String> {
    let reply = conn.get_property(false, w, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256).ok()?.reply().ok()?;
    let parts: Vec<&[u8]> = reply.value.split(|&b| b == 0).filter(|p| !p.is_empty()).collect();
    parts.last().map(|c| String::from_utf8_lossy(c).to_lowercase())
}
fn info(class: String) -> AppInfo {
    let name = super::apps::installed_apps().into_iter().find(|a| a.bundle_id == class).map(|a| a.name)
        .unwrap_or_else(|| gesture_core::controller::capital(&class));
    AppInfo { bundle_id: class, name }
}

pub fn front_app() -> Option<AppInfo> {
    // Checked on every camera frame, so the name is only looked up when the app changes.
    static LAST: Mutex<Option<AppInfo>> = Mutex::new(None);
    let class = with_x(|conn, root| class_of(conn, active_window(conn, root)?))?;
    let mut last = LAST.lock().ok()?;
    if last.as_ref().is_none_or(|a| a.bundle_id != class) { *last = Some(info(class)) }
    last.clone()
}
/// Apps with a window, by name.
pub fn running_apps() -> Vec<AppInfo> {
    let classes = with_x(|conn, root| {
        let list = conn.get_property(false, root, atom(conn, b"_NET_CLIENT_LIST")?, AtomEnum::WINDOW, 0, 1024).ok()?.reply().ok()?;
        Some(list.value32()?.filter_map(|w| class_of(conn, w)).collect::<Vec<_>>())
    }).unwrap_or_default();
    let mut apps: Vec<AppInfo> = classes.into_iter().map(info).collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps.dedup_by(|a, b| a.bundle_id == b.bundle_id);
    apps
}
/// Sounds from the freedesktop sound theme, which most desktops have.
pub fn play(sound: Sound) {
    let id = match sound {
        Sound::Wake => "message", Sound::Select => "button-pressed", Sound::Ready => "bell",
        Sound::Sent => "complete", Sound::Cancel => "dialog-warning", Sound::Error => "dialog-error",
    };
    let quiet = |c: &mut Command| { c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()); };
    let mut c = Command::new("canberra-gtk-play");
    c.args(["-i", id]);
    quiet(&mut c);
    if c.spawn().is_err() {
        let mut p = Command::new("paplay");
        p.arg(format!("/usr/share/sounds/freedesktop/stereo/{id}.oga"));
        quiet(&mut p);
        let _ = p.spawn();
    }
}

// ---- opening things ----
/// Opens an app by its id: its .desktop entry if it has one, otherwise the program by name.
pub fn open_app(id: &str) -> Command {
    match super::apps::installed_apps().into_iter().find(|a| a.bundle_id.eq_ignore_ascii_case(id)) {
        Some(app) => {
            let entry = Path::new(&app.path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let mut c = Command::new("sh");
            c.args(["-c", "gtk-launch \"$1\" 2>/dev/null || gio launch \"$2\"", "sh", &entry, &app.path]);
            c
        }
        None => { let mut c = Command::new("sh"); c.args(["-c", "setsid \"$1\" >/dev/null 2>&1 &", "sh", id]); c }
    }
}
pub fn open_url(url: &str) -> Command { let mut c = Command::new("xdg-open"); c.arg(url); c }
/// Shows a file in the file manager: its folder, since not every file manager can point at a file.
pub fn reveal(path: &Path) {
    let folder = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    let _ = Command::new("xdg-open").arg(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}
/// Runs a line in a login shell, so the PATH matches the terminal's.
pub fn shell(line: &str) -> Command { let mut c = Command::new("sh"); c.args(["-lc", line]); c }
/// Settings and recordings: ~/.config/gesture-control, or wherever XDG_CONFIG_HOME says.
pub fn data_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"))
        .join("gesture-control")
}
/// MediaPipe and the models: next to the program, or in ../share/gesture-control when installed.
pub fn resources_dir() -> PathBuf {
    let dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default();
    let shared = dir.join("../share/gesture-control");
    if !dir.join(super::MEDIAPIPE).exists() && shared.join(super::MEDIAPIPE).exists() { shared } else { dir }
}
