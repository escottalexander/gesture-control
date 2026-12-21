//! Windows: the installed apps, from the Start menu's shortcuts.
use crate::apps::{Installed, MenuCommand};
use std::path::{Path, PathBuf};

/// Apps in the Start menu, for everyone and for you, by name.
pub fn installed_apps() -> Vec<Installed> {
    let roots = [std::env::var_os("ProgramData").map(|d| PathBuf::from(d).join("Microsoft\\Windows\\Start Menu\\Programs")),
                 std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Microsoft\\Windows\\Start Menu\\Programs"))];
    let mut apps = vec![];
    for root in roots.into_iter().flatten() { walk(&root, 0, &mut apps) }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps.dedup_by(|a, b| a.bundle_id.eq_ignore_ascii_case(&b.bundle_id));
    apps
}

fn walk(dir: &Path, depth: usize, apps: &mut Vec<Installed>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() && depth < 3 { walk(&path, depth + 1, apps); continue }
        if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) { continue }
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let lower = name.to_lowercase();
        if lower.contains("uninstall") || lower.contains("readme") || lower.contains("help") { continue }
        // The id is the program's name, as the app in front reports it. Some shortcuts don't say
        // which program they start; those use their own name.
        let Some(target) = std::fs::read(&path).ok().and_then(|b| link_target(&b)) else {
            apps.push(Installed { bundle_id: lower, name, path: path.to_string_lossy().into_owned() });
            continue;
        };
        if !target.to_lowercase().ends_with(".exe") { continue }
        apps.push(Installed { bundle_id: super::system::id_of(Path::new(&target)), name, path: path.to_string_lossy().into_owned() });
    }
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> { Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize) }
fn u32_at(b: &[u8], at: usize) -> Option<usize> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize) }

/// The program a shortcut (.lnk) starts, from its LinkInfo's local path.
fn link_target(b: &[u8]) -> Option<String> {
    if u32_at(b, 0)? != 0x4C { return None }
    let flags = u32_at(b, 0x14)?;
    let mut at = 0x4C;
    if flags & 0x1 != 0 { at += 2 + u16_at(b, at)? } // the item list
    if flags & 0x2 == 0 { return None } // no LinkInfo: an "advertised" shortcut
    let info = at;
    let header = u32_at(b, info + 4)?;
    if u32_at(b, info + 8)? & 0x1 == 0 { return None } // not on a local drive
    if header >= 0x24 {
        let start = info + u32_at(b, info + 0x1C)?;
        let units: Vec<u16> = b.get(start..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        return Some(String::from_utf16_lossy(&units));
    }
    let start = info + u32_at(b, info + 0x10)?;
    let bytes: Vec<u8> = b.get(start..)?.iter().copied().take_while(|&c| c != 0).collect();
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn menu_commands(_id: &str) -> Result<Vec<MenuCommand>, String> {
    Err("Reading an app's menu shortcuts works on a Mac so far. Type the shortcut instead".into())
}
