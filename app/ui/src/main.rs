// No console window on Windows. Agents still talk to `--mcp` through the pipes they give it.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod editor;
mod engine;
mod hud;
mod mcp;
mod style;

use gpui::{prelude::*, *};
use std::path::PathBuf;

actions!(gesture_control, [Quit, ShowWindow]);

fn main() {
    // An agent's MCP connection: no window, just passing messages to the running app.
    if std::env::args().any(|a| a == "--mcp") { std::process::exit(mcp::proxy()) }
    // For testing: `--replay list.txt` uses photos instead of the camera, and opens the windows
    // after GESTURE_CONTROL_DELAY seconds on the page named in GESTURE_CONTROL_PAGE.
    let mut args = std::env::args().skip(1);
    let replay = args.find(|a| a == "--replay").and_then(|_| args.next()).map(PathBuf::from);
    // macOS reopens the running app itself; elsewhere, opening it again shows the running copy.
    if cfg!(not(target_os = "macos")) && replay.is_none() && mcp::show_running() { return }

    let app = gpui_platform::application().with_assets(gpui_kit_assets::Assets).with_quit_mode(QuitMode::Explicit);
    app.on_reopen(|cx| if let Some(e) = cx.try_global::<Shared>().map(|s| s.0.clone()) { editor::Editor::show(e, cx) });
    app.run(move |cx| {
        gpui_component::init(cx);
        let engine = cx.new(|cx| engine::Engine::new(replay, cx));
        cx.set_global(Shared(engine.clone()));
        cx.on_action(|_: &Quit, cx| cx.quit());
        let e = engine.clone();
        cx.on_action(move |_: &ShowWindow, cx| editor::Editor::show(e.clone(), cx));
        cx.bind_keys([KeyBinding::new(if cfg!(target_os = "macos") { "cmd-q" } else { "ctrl-q" }, Quit, None),
                      KeyBinding::new(if cfg!(target_os = "macos") { "cmd-0" } else { "ctrl-0" }, ShowWindow, None)]);
        cx.set_menus([
            Menu::new("Gesture Control").items([MenuItem::action("Quit Gesture Control", Quit)]),
            Menu::new("Window").items([MenuItem::action("Show Settings", ShowWindow)]),
        ]);
        let e = engine.clone();
        cx.on_app_quit(move |cx| { e.update(cx, |e, _| e.shutdown()); async {} }).detach();
        let delay = std::env::var("GESTURE_CONTROL_DELAY").ok().and_then(|d| d.parse().ok()).unwrap_or(0.0);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(std::time::Duration::from_secs_f32(delay)).await;
            cx.update(|cx| {
                hud::Hud::open(engine.clone(), cx);
                editor::Editor::show(engine, cx);
                cx.activate(true);
            });
        }).detach();
    });
}

struct Shared(Entity<engine::Engine>);
impl Global for Shared {}
