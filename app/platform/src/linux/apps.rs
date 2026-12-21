//! Linux: the installed apps, from their .desktop entries.
use crate::apps::{Installed, MenuCommand};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Apps with a .desktop entry, by name. Read again at most every half minute.
pub fn installed_apps() -> Vec<Installed> {
    static CACHE: Mutex<Option<(Instant, Vec<Installed>)>> = Mutex::new(None);
    let Ok(mut cache) = CACHE.lock() else { return read_all() };
    if let Some((at, list)) = cache.as_ref() && at.elapsed() < Duration::from_secs(30) { return list.clone() }
    let list = read_all();
    *cache = Some((Instant::now(), list.clone()));
    list
}

fn folders() -> Vec<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let mut dirs = vec![std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"))];
    let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(shared.split(':').map(PathBuf::from));
    dirs.push(home.join(".local/share/flatpak/exports/share"));
    dirs.push("/var/lib/flatpak/exports/share".into());
    dirs.into_iter().map(|d| d.join("applications")).collect()
}

fn read_all() -> Vec<Installed> {
    let mut apps = vec![];
    for dir in folders() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            if path.extension().is_some_and(|x| x == "desktop") && let Some(app) = read_entry(&path) { apps.push(app) }
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps.dedup_by(|a, b| a.bundle_id == b.bundle_id);
    apps
}

/// One .desktop file. Its id is the window class its windows have, which is how the app in front
/// is known: StartupWMClass if it says, otherwise the file's name (which most apps match).
fn read_entry(path: &Path) -> Option<Installed> {
    let text = std::fs::read_to_string(path).ok()?;
    let (mut name, mut class, mut in_entry) = (None, None, false);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') { in_entry = line == "[Desktop Entry]"; continue }
        if !in_entry { continue }
        let Some((key, value)) = line.split_once('=') else { continue };
        match (key.trim(), value.trim()) {
            ("Type", t) if t != "Application" => return None,
            ("NoDisplay" | "Hidden", "true") => return None,
            ("Name", v) => name = Some(v.to_string()),
            ("StartupWMClass", v) => class = Some(v.to_lowercase()),
            _ => {}
        }
    }
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let id = class.unwrap_or_else(|| stem.to_lowercase());
    Some(Installed { name: name.unwrap_or(stem), bundle_id: id, path: path.to_string_lossy().into_owned() })
}

pub fn menu_commands(_id: &str) -> Result<Vec<MenuCommand>, String> {
    Err("Reading an app's menu shortcuts works on a Mac so far. Type the shortcut instead".into())
}
