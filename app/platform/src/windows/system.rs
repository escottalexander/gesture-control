//! Windows: key presses, the cursor, scrolling, sounds and other apps, through SendInput and user32.
use super::wide;
use crate::actions::AppInfo;
use gesture_core::controller::Sound;
use gesture_core::keys;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Don't flash a console window when running a command.
const NO_WINDOW: u32 = 0x0800_0000;

// ---- permissions ----
/// Windows lets any app press keys, except into apps running as administrator.
pub fn can_press_keys() -> bool { true }
pub fn ask_for_keys() {}

// ---- keys ----
fn send(inputs: &[INPUT]) {
    if inputs.is_empty() { return }
    unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
}
fn key_input(vk: u16, up: bool) -> INPUT {
    // Arrows and the keys above them are "extended", as on a real keyboard; without it, they act as the number pad.
    let extended = matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x5C | 0x5D | 0xA3 | 0xA5);
    let flags = if up { KEYEVENTF_KEYUP } else { 0 } | if extended { KEYEVENTF_EXTENDEDKEY } else { 0 };
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

/// The virtual key code for a key name, as `keys` writes them.
fn virtual_key(name: &str) -> Option<u16> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.clone().next()) {
        return match c {
            'a'..='z' => Some(c.to_ascii_uppercase() as u16), '0'..='9' => Some(c as u16),
            ';' => Some(0xBA), '=' => Some(0xBB), ',' => Some(0xBC), '-' => Some(0xBD), '.' => Some(0xBE),
            '/' => Some(0xBF), '`' => Some(0xC0), '[' => Some(0xDB), '\\' => Some(0xDC), ']' => Some(0xDD), '\'' => Some(0xDE),
            _ => None,
        };
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=24).contains(n)) { return Some(0x6F + n) }
    Some(match name {
        "return" => 0x0D, "tab" => 0x09, "space" => 0x20, "backspace" => 0x08, "escape" => 0x1B, "delete" => 0x2E,
        "insert" => 0x2D, "home" => 0x24, "end" => 0x23, "pageup" => 0x21, "pagedown" => 0x22,
        "left" => 0x25, "up" => 0x26, "right" => 0x27, "down" => 0x28, "print" => 0x2C, "menu" => 0x5D,
        _ => return None,
    })
}
/// A modifier pressed on its own, such as "right control", as a virtual key code.
fn lone_key(name: &str) -> Option<u16> {
    Some(match keys::lone_modifier_name(name)? {
        "left control" => 0xA2, "right control" => 0xA3, "left shift" => 0xA0, "right shift" => 0xA1,
        "left option" => 0xA4, "right option" => 0xA5, "left command" => 0x5B, "right command" => 0x5C,
        _ => return None,
    })
}

/// Presses (true) and lets go (false) of a shortcut, in that order.
pub fn press(combo: &str, steps: &[bool]) -> Result<(), String> {
    if let Some(vk) = lone_key(combo) {
        for &down in steps { send(&[key_input(vk, !down)]) }
        return Ok(());
    }
    if keys::lone_modifier_name(combo).is_some() { return Err(format!("Windows has no \"{combo}\" key")) }
    let c = keys::parse(combo)?;
    let key = virtual_key(&c.key).ok_or_else(|| format!("Windows has no \"{}\" key", c.key))?;
    let held: Vec<u16> = [(c.ctrl || c.cmd, 0x11), (c.shift, 0x10), (c.alt, 0x12), (c.sup, 0x5B)]
        .iter().filter(|m| m.0).map(|m| m.1).collect();
    for &down in steps {
        let mut list = vec![];
        if down {
            list.extend(held.iter().map(|&m| key_input(m, false)));
            list.push(key_input(key, false));
        } else {
            list.push(key_input(key, true));
            list.extend(held.iter().rev().map(|&m| key_input(m, true)));
        }
        send(&list);
    }
    Ok(())
}
pub fn type_text(text: &str) {
    let mut list = vec![];
    for unit in text.encode_utf16() {
        for up in [false, true] {
            let flags = KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 };
            list.push(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 } } });
        }
    }
    send(&list);
}

// ---- the mouse ----
fn mouse_input(flags: u32, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}
/// Scrolls by a number of pixels, up when positive. A notch of the wheel is 120; smaller steps scroll smoothly.
pub fn scroll(pixels: f32) {
    static LEFT: Mutex<f32> = Mutex::new(0.0);
    let Ok(mut left) = LEFT.lock() else { return };
    *left += pixels * 1.2;
    let whole = left.trunc();
    *left -= whole;
    if whole != 0.0 { send(&[mouse_input(MOUSEEVENTF_WHEEL, whole as i32)]) }
}
fn cursor() -> POINT {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    p
}
/// Moves the cursor by that much. Windows keeps it on a screen. Fractions are kept for next time.
pub fn move_cursor(x: f32, y: f32, _dragging: bool) {
    static LEFT: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));
    let Ok(mut left) = LEFT.lock() else { return };
    let (dx, dy) = (left.0 + x, left.1 + y);
    *left = (dx.fract(), dy.fract());
    let p = cursor();
    unsafe { SetCursorPos(p.x + dx.trunc() as i32, p.y + dy.trunc() as i32) };
}
pub fn click(n: u32) {
    for _ in 0..n.max(1) { send(&[mouse_input(MOUSEEVENTF_LEFTDOWN, 0), mouse_input(MOUSEEVENTF_LEFTUP, 0)]) }
}
pub fn right_click() { send(&[mouse_input(MOUSEEVENTF_RIGHTDOWN, 0), mouse_input(MOUSEEVENTF_RIGHTUP, 0)]) }
pub fn mouse_down() { send(&[mouse_input(MOUSEEVENTF_LEFTDOWN, 0)]) }
pub fn mouse_up() { send(&[mouse_input(MOUSEEVENTF_LEFTUP, 0)]) }

/// Scrolling goes to the window under the pointer, so move it over the front window if needed.
pub fn point_at_front_window() {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() || GetWindowRect(w, &mut r) == 0 || r.bottom - r.top < 200 { return }
        let p = cursor();
        if !(r.left < p.x && p.x < r.right && r.top < p.y && p.y < r.bottom) {
            SetCursorPos((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        }
    }
}

// ---- other apps ----
/// The program behind a window: its path.
fn program_of(w: HWND) -> Option<PathBuf> {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(w, &mut pid);
        if pid == 0 { return None }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() { return None }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}
/// An app's id on Windows: its program's name, such as "chrome" or "code".
pub(crate) fn id_of(program: &Path) -> String {
    program.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}
/// The name a program gives itself, such as "Google Chrome", or its file name.
/// Remembered, since the app in front is checked on every camera frame.
pub(crate) fn name_of(program: &Path) -> String {
    static NAMES: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());
    if let Ok(names) = NAMES.lock() && let Some((_, n)) = names.iter().find(|(p, _)| p == program) { return n.clone() }
    let name = description(program).unwrap_or_else(|| gesture_core::controller::capital(&id_of(program)));
    if let Ok(mut names) = NAMES.lock() { names.push((program.to_path_buf(), name.clone())) }
    name
}
fn description(program: &Path) -> Option<String> {
    let path = wide(&program.to_string_lossy());
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
        if size == 0 { return None }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 { return None }
        // The first language listed, then its FileDescription.
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        if VerQueryValueW(data.as_ptr().cast(), wide("\\VarFileInfo\\Translation").as_ptr(), &mut ptr, &mut len) == 0 || len < 4 { return None }
        let lang = *(ptr as *const u16);
        let page = *(ptr as *const u16).add(1);
        let key = wide(&format!("\\StringFileInfo\\{lang:04x}{page:04x}\\FileDescription"));
        if VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut ptr, &mut len) == 0 || len == 0 { return None }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr as *const u16, len as usize));
        Some(text.trim_end_matches('\0').trim().to_string()).filter(|t| !t.is_empty())
    }
}

pub fn front_app() -> Option<AppInfo> {
    let program = program_of(unsafe { GetForegroundWindow() })?;
    Some(AppInfo { bundle_id: id_of(&program), name: name_of(&program) })
}
/// Apps with a window on the taskbar, by name.
pub fn running_apps() -> Vec<AppInfo> {
    unsafe extern "system" fn each(w: HWND, list: LPARAM) -> i32 {
        unsafe {
            let tool = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0;
            if IsWindowVisible(w) != 0 && GetWindow(w, GW_OWNER).is_null() && GetWindowTextLengthW(w) > 0 && !tool {
                (*(list as *mut Vec<HWND>)).push(w);
            }
        }
        1
    }
    let mut windows: Vec<HWND> = vec![];
    unsafe { EnumWindows(Some(each), &mut windows as *mut Vec<HWND> as LPARAM) };
    let mut apps: Vec<AppInfo> = windows.into_iter().filter_map(program_of)
        .map(|p| AppInfo { bundle_id: id_of(&p), name: name_of(&p) }).collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps.dedup_by(|a, b| a.bundle_id == b.bundle_id);
    apps
}
pub fn play(sound: Sound) {
    let alias = match sound {
        Sound::Wake => "SystemAsterisk", Sound::Select => "MenuCommand", Sound::Ready => "SystemNotification",
        Sound::Sent => "SystemExclamation", Sound::Cancel => "SystemExit", Sound::Error => "SystemHand",
    };
    let name = wide(alias);
    unsafe { PlaySoundW(name.as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_ASYNC | SND_NODEFAULT) };
}

// ---- opening things ----
/// `cmd /C start "" "target"`, which opens files, shortcuts, programs and links as Explorer would.
fn start(target: &str) -> Command {
    let mut c = Command::new("cmd");
    c.raw_arg(format!("/C start \"\" \"{}\"", target.replace('"', ""))).creation_flags(NO_WINDOW);
    c
}
/// Opens an app by its id: its Start menu shortcut if it has one, otherwise the program by name.
pub fn open_app(id: &str) -> Command {
    let installed = super::apps::installed_apps().into_iter().find(|a| a.bundle_id.eq_ignore_ascii_case(id));
    start(&installed.map_or_else(|| id.to_string(), |a| a.path))
}
pub fn open_url(url: &str) -> Command { start(url) }
/// Shows a file in File Explorer.
pub fn reveal(path: &Path) {
    let _ = Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}
pub fn shell(line: &str) -> Command {
    let mut c = Command::new("cmd");
    c.raw_arg(format!("/C {line}")).creation_flags(NO_WINDOW);
    c
}
/// Settings and recordings: %APPDATA%\Gesture Control.
pub fn data_dir() -> PathBuf { PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Gesture Control") }
/// MediaPipe and the models sit next to the program.
pub fn resources_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default()
}
