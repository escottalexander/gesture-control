//! macOS: the installed apps from their bundles, and menu commands through Accessibility.
use crate::apps::{Installed, MenuCommand};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;
use std::ffi::c_void;
use std::path::Path;

/// Apps in the usual folders, by name.
pub fn installed_apps() -> Vec<Installed> {
    let home = std::env::var("HOME").unwrap_or_default();
    let dirs = ["/Applications".to_string(), "/Applications/Utilities".into(), "/System/Applications".into(),
                "/System/Applications/Utilities".into(), format!("{home}/Applications")];
    let mut apps = vec![];
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            if path.extension().is_some_and(|x| x == "app") && let Some(app) = read_app(&path) { apps.push(app) }
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps.dedup_by(|a, b| a.bundle_id.eq_ignore_ascii_case(&b.bundle_id));
    apps
}

fn read_app(path: &Path) -> Option<Installed> {
    let p = NSString::from_str(path.to_str()?);
    unsafe {
        let bundle: Option<Retained<AnyObject>> = msg_send![class!(NSBundle), bundleWithPath: &*p];
        let bundle = bundle?;
        let id: Option<Retained<NSString>> = msg_send![&*bundle, bundleIdentifier];
        let id = id?.to_string();
        let info = |key: &str| -> Option<String> {
            let k = NSString::from_str(key);
            let v: Option<Retained<AnyObject>> = msg_send![&*bundle, objectForInfoDictionaryKey: &*k];
            let v = v?;
            let is_string: bool = msg_send![&*v, isKindOfClass: class!(NSString)];
            is_string.then(|| Retained::cast_unchecked::<NSString>(v).to_string()).filter(|s| !s.trim().is_empty())
        };
        let stem = path.file_stem()?.to_string_lossy().into_owned();
        let name = info("CFBundleDisplayName").or_else(|| info("CFBundleName")).unwrap_or(stem);
        Some(Installed { name, bundle_id: id, path: path.to_string_lossy().into_owned() })
    }
}


type Ref = *const c_void;
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementCopyAttributeValue(element: Ref, attribute: Ref, value: *mut Ref) -> i32;
    fn AXUIElementSetMessagingTimeout(element: Ref, seconds: f32) -> i32;
    fn AXIsProcessTrusted() -> bool;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, i: isize) -> Ref;
    fn CFGetTypeID(r: Ref) -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: Ref, kind: i32, out: *mut i64) -> bool;
    fn CFRetain(r: Ref) -> Ref;
    fn CFRelease(r: Ref);
}

/// Releases what Core Foundation handed over.
struct Owned(Ref);
impl Drop for Owned { fn drop(&mut self) { if !self.0.is_null() { unsafe { CFRelease(self.0) } } } }

fn attribute(el: Ref, name: &str) -> Option<Owned> {
    let key = NSString::from_str(name);
    let mut out: Ref = std::ptr::null();
    let err = unsafe { AXUIElementCopyAttributeValue(el, Retained::as_ptr(&key).cast(), &mut out) };
    (err == 0 && !out.is_null()).then_some(Owned(out))
}
fn text(el: Ref, name: &str) -> Option<String> {
    let v = attribute(el, name)?;
    if unsafe { CFGetTypeID(v.0) != CFStringGetTypeID() } { return None }
    // A CFString is an NSString.
    let s: &NSString = unsafe { &*(v.0 as *const NSString) };
    Some(s.to_string())
}
fn number(el: Ref, name: &str) -> Option<i64> {
    let v = attribute(el, name)?;
    if unsafe { CFGetTypeID(v.0) != CFNumberGetTypeID() } { return None }
    let mut n = 0i64;
    unsafe { CFNumberGetValue(v.0, 4, &mut n) }.then_some(n)
}
fn children(el: Ref) -> Vec<Owned> {
    let Some(list) = attribute(el, "AXChildren") else { return vec![] };
    if unsafe { CFGetTypeID(list.0) != CFArrayGetTypeID() } { return vec![] }
    (0..unsafe { CFArrayGetCount(list.0) }).map(|i| Owned(unsafe { CFRetain(CFArrayGetValueAtIndex(list.0, i)) })).collect()
}

/// Every command in a running app's menus, with its shortcut. Needs Accessibility access, and
/// the app must be open.
pub fn menu_commands(bundle_id: &str) -> Result<Vec<MenuCommand>, String> {
    if !unsafe { AXIsProcessTrusted() } { return Err("Needs Accessibility access".into()) }
    let id = NSString::from_str(bundle_id);
    let running = NSRunningApplication::runningApplicationsWithBundleIdentifier(&id);
    let app = running.iter().next().ok_or_else(|| "That app isn't open. Open it, then try again".to_string())?;
    let pid = app.processIdentifier();
    let root = Owned(unsafe { AXUIElementCreateApplication(pid) });
    unsafe { AXUIElementSetMessagingTimeout(root.0, 1.0) };
    let bar = attribute(root.0, "AXMenuBar").ok_or("Couldn't read that app's menus")?;
    let mut out = vec![];
    // The first menu is Apple's, the same in every app.
    for top in children(bar.0).into_iter().skip(1) {
        let Some(title) = text(top.0, "AXTitle").filter(|t| !t.is_empty()) else { continue };
        walk(&top, vec![title], &mut out, 0);
    }
    Ok(out)
}

fn walk(item: &Owned, path: Vec<String>, out: &mut Vec<MenuCommand>, depth: u32) {
    if depth > 3 || out.len() > 800 { return }
    for menu in children(item.0) {
        for entry in children(menu.0) {
            let Some(title) = text(entry.0, "AXTitle").filter(|t| !t.trim().is_empty()) else { continue };
            let mut here = path.clone();
            here.push(title);
            let has_submenu = !children(entry.0).is_empty();
            if has_submenu { walk(&entry, here, out, depth + 1); continue }
            let ch = text(entry.0, "AXMenuItemCmdChar").unwrap_or_default();
            let code = number(entry.0, "AXMenuItemCmdVirtualKey").map(|c| c as u16);
            let keys = (!ch.is_empty() || code.is_some())
                .then(|| gesture_core::keys::from_menu(&ch, number(entry.0, "AXMenuItemCmdModifiers").unwrap_or(0), code)).flatten();
            out.push(MenuCommand { path: here, keys });
        }
    }
}
