//! The installed apps, and the commands in a running app's menus with their shortcuts.
use crate::sys;

/// An app that can be opened: its name, its id (as `AppInfo` has it) and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed { pub name: String, pub bundle_id: String, pub path: String }

/// A menu command, such as ["File", "New Tab"], and its shortcut if it has one.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuCommand { pub path: Vec<String>, pub keys: Option<String> }

/// Apps in the usual places, by name.
pub fn installed_apps() -> Vec<Installed> { sys::apps::installed_apps() }
/// The commands in a running app's menus. Not every system can read them.
pub fn menu_commands(id: &str) -> Result<Vec<MenuCommand>, String> { sys::apps::menu_commands(id) }
