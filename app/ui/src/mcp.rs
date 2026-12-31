//! The MCP server: lets agents such as Claude see and change everything the settings window can,
//! record and trim gestures of their own, and watch what gets recognized.
//!
//! The app listens on a socket in its folder, readable only by you. `gesture-control --mcp`
//! connects an agent's standard input and output to it, opening the app first if need be.
use crate::engine::{support_dir, CameraState, Changed, Engine, Job, Logged, Mode, CAPTURE_SECONDS};
use gesture_core::config::{Action, AppProfile, Combo, Config, Gesture, Tweak, STARTERS, new_app, starter};
use gesture_core::controller::describe;
use gesture_core::custom::{Kind, Parts};
use gesture_core::recognizer::Event;
use gesture_platform::{actions, apps};
use gpui::Context;
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub fn socket_path() -> PathBuf { support_dir().join("agent.sock") }

type Jobs = async_channel::Sender<Job>;
type Answer = Result<Value, String>;

// ---- the connection ----

/// Starts listening, unless another copy of the app already is.
pub fn serve(jobs: Jobs) {
    let path = socket_path();
    if UnixStream::connect(&path).is_ok() { return }
    let _ = std::fs::create_dir_all(support_dir());
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else { return };
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)); }
    std::thread::spawn(move || for stream in listener.incoming().flatten() {
        let jobs = jobs.clone();
        std::thread::spawn(move || connection(stream, jobs));
    });
}

/// One agent: a JSON-RPC message per line each way. Each request gets its own thread, since
/// recording or watching can take a while.
fn connection(stream: UnixStream, jobs: Jobs) {
    let Ok(reader) = stream.try_clone() else { return };
    let out = Arc::new(Mutex::new(stream));
    for line in BufReader::new(reader).lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() { continue }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            send(&out, json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Not JSON"}}));
            continue;
        };
        let Some(id) = message.get("id").cloned() else { continue }; // a notification: nothing to answer
        let (out, jobs) = (out.clone(), jobs.clone());
        std::thread::spawn(move || {
            let reply = match handle(&message, &jobs) {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err((code, text)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": text}}),
            };
            send(&out, reply);
        });
    }
}

fn send(out: &Mutex<UnixStream>, v: Value) {
    if let Ok(mut s) = out.lock() { let _ = writeln!(s, "{v}"); let _ = s.flush(); }
}

const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

fn handle(message: &Value, jobs: &Jobs) -> Result<Value, (i64, String)> {
    let params = message.get("params").cloned().unwrap_or(json!({}));
    match message["method"].as_str().unwrap_or("") {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            let version = PROTOCOLS.into_iter().find(|v| *v == asked).unwrap_or(PROTOCOLS[0]);
            Ok(json!({"protocolVersion": version, "capabilities": {"tools": {"listChanged": false}, "prompts": {"listChanged": false}},
                      "serverInfo": {"name": "gesture-control", "title": "Gesture Control", "version": env!("CARGO_PKG_VERSION")},
                      "instructions": INSTRUCTIONS}))
        }
        "ping" => Ok(json!({})),
        // Opening the app again shows the running copy's window instead of starting another.
        "gesture/show" => on_main(jobs, |_, cx| { let e = cx.entity(); cx.defer(move |cx| crate::editor::Editor::show(e, cx)) })
            .map(|_| json!({})).map_err(|e| (-32000, e)),
        "tools/list" => Ok(json!({"tools": tools()})),
        "prompts/list" => Ok(json!({"prompts": [{"name": "set_up_app", "title": "Set up gestures for an app",
            "description": "Walks through giving an app its own gestures, from its real menu shortcuts.",
            "arguments": [{"name": "app", "description": "The app's name, such as Figma", "required": true}]}]})),
        "prompts/get" => {
            if params["name"].as_str() != Some("set_up_app") { return Err((-32602, "Unknown prompt".into())) }
            let app = params["arguments"]["app"].as_str().unwrap_or("the app").to_string();
            Ok(json!({"description": format!("Set up gestures for {app}"),
                      "messages": [{"role": "user", "content": {"type": "text", "text": set_up_prompt(&app)}}]}))
        }
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(match call(name, &args, jobs) {
                Ok(v) => json!({"content": [{"type": "text", "text": text(&v)}], "isError": false}),
                Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
            })
        }
        m => Err((-32601, format!("Unknown method \"{m}\""))),
    }
}

fn text(v: &Value) -> String {
    match v { Value::String(s) => s.clone(), v => serde_json::to_string_pretty(&tidy(v.clone())).unwrap_or_default() }
}
/// Settings are stored as 32-bit numbers: 1.1 would otherwise show as 1.100000023841858.
fn tidy(v: Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => json!((n.as_f64().unwrap_or(0.0) * 10000.0).round() / 10000.0),
        Value::Array(a) => Value::Array(a.into_iter().map(tidy).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, tidy(v))).collect()),
        v => v,
    }
}

/// Runs `f` with the engine, on the app's main thread, and waits for its answer.
fn on_main<T: Send + 'static>(jobs: &Jobs, f: impl FnOnce(&mut Engine, &mut Context<Engine>) -> T + Send + 'static) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    jobs.send_blocking(Box::new(move |e, cx| { let _ = tx.send(f(e, cx)); })).map_err(|_| "Gesture Control is closing".to_string())?;
    rx.recv_timeout(Duration::from_secs(10)).map_err(|_| "Gesture Control didn't answer".to_string())
}

/// Changes the settings and saves them, as the settings window would.
fn edit(jobs: &Jobs, f: impl FnOnce(&mut Config) -> Answer + Send + 'static) -> Answer {
    on_main(jobs, move |e, cx| {
        if let Some(err) = &e.config_error { return Err(format!("The settings file has a mistake, so changes are off until it's fixed: {err}")) }
        let mut c = e.ctl.config.clone();
        let v = f(&mut c)?;
        e.edit(cx, |config| *config = c);
        match &e.save_error { Some(s) => Err(s.clone()), None => Ok(v) }
    })?
}

fn config(jobs: &Jobs) -> Result<Config, String> { on_main(jobs, |e, _| e.ctl.config.clone()) }

fn wait(seconds: f64) { std::thread::sleep(Duration::from_secs_f64(seconds)) }

// ---- reading arguments ----

fn opt(args: &Value, key: &str) -> Option<String> { args.get(key).and_then(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) }
fn need(args: &Value, key: &str) -> Result<String, String> { opt(args, key).ok_or(format!("\"{key}\" is needed")) }
fn number(args: &Value, key: &str, default: f64, low: f64, high: f64) -> Result<f64, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_f64().filter(|n| (low..=high).contains(n)).ok_or(format!("\"{key}\" must be a number from {low} to {high}")),
    }
}

/// An action, or `None` for null: back to the shared setting.
fn action_arg(args: &Value, key: &str) -> Result<Option<Action>, String> {
    match args.get(key) {
        None => Err(format!("\"{key}\" is needed: an action such as \"keys cmd+k\", or null to clear it")),
        Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Action::parse_steps(s).map(Some),
        Some(Value::Array(steps)) => {
            let line = steps.iter().map(|s| s.as_str().unwrap_or("").to_string()).collect::<Vec<_>>().join("; ");
            Action::parse_steps(&line).map(Some)
        }
        _ => Err(format!("\"{key}\" must be text, a list of steps, or null")),
    }
}

/// A gesture by its name ("thumb left", "custom 3") or, for your own, by what you called it.
fn gesture(c: &Config, text: &str) -> Result<Gesture, String> {
    let t = text.trim().to_lowercase();
    if let Some(g) = Gesture::parse(&t) && c.all_gestures().contains(&g) { return Ok(g) }
    if let Some(x) = c.custom.iter().find(|x| x.replaces.is_none() && x.name.to_lowercase() == t) { return Ok(Gesture::Custom(x.id)) }
    let names: Vec<String> = c.all_gestures().iter().map(|g| g.name()).collect();
    Err(format!("No gesture called \"{text}\". These exist: {}", names.join(", ")))
}

fn parts(text: &str) -> Result<Parts, String> {
    Parts::ALL.into_iter().find(|p| serde_json::to_value(p).ok().and_then(|v| v.as_str().map(|s| s == text)).unwrap_or(false))
        .ok_or(format!("\"parts\" must be one of: one-hand, two-hands, face, hand-and-face"))
}

/// An app's own settings, added if it has none yet.
fn app_mut<'a>(c: &'a mut Config, bundle: &str) -> &'a mut AppProfile {
    if c.app(bundle).is_none() {
        let name = actions::running_apps().into_iter().find(|a| a.bundle_id.eq_ignore_ascii_case(bundle)).map_or_else(|| gesture_core::config::app_name(bundle), |a| a.name);
        c.apps.push(new_app(bundle, &name, None));
    }
    c.apps.iter_mut().find(|a| a.bundle_id.eq_ignore_ascii_case(bundle)).expect("just added")
}

// ---- describing things ----

fn gesture_json(c: &Config, g: Gesture, app: Option<&str>) -> Value {
    let custom = match g { Gesture::Custom(id) => c.custom(id), _ => None };
    let mine = custom.or_else(|| c.version_of(g));
    let profile = app.and_then(|b| c.app(b));
    let show = |a: Option<&Action>| a.map(|a| a.to_string());
    let role = [(c.controls.turn_on, "turning gestures on"), (c.controls.cursor, "moving the cursor"), (c.controls.scroll_with.gesture(), "scrolling")]
        .into_iter().find(|(x, _)| *x == Some(g)).map(|(_, r)| r);
    let tweak = c.tweak(g);
    json!({
        "gesture": g.name(),
        "name": c.gesture_name(g),
        "how": gesture_core::demo::gesture(g, mine, 0.0).caption,
        "all_apps": show(c.everywhere.get(&g)),
        "all_apps_with_modifier": show(c.everywhere_modified.get(&g)),
        "in_app": profile.map(|p| show(p.gestures.get(&g))),
        "in_app_with_modifier": profile.map(|p| show(p.modified.get(&g))),
        "does": c.action(app.unwrap_or(""), g).map(describe),
        "used_for": role,
        "can_be_held": c.can_hold(g),
        "tweaks": if tweak == Tweak::default() { Value::Null } else { serde_json::to_value(&tweak).unwrap_or_default() },
        "recorded": mine.map(|x| json!({"id": x.id, "parts": x.parts, "kind": x.kind, "tries": x.samples.len(),
                                        "seconds": x.seconds, "replaces": x.replaces.map(|r| r.name())})),
    })
}

fn event_json(c: &Config, event: Event, app: &str, t: f64) -> Value {
    let t = (t * 100.0).round() / 100.0;
    match event {
        Event::Do(g) => json!({"t": t, "event": "gesture", "gesture": g.name(), "name": c.gesture_name(g), "app": app,
                               "does": c.action(app, g).map(describe)}),
        Event::End(g) => json!({"t": t, "event": "let go", "gesture": g.name()}),
        Event::NearMiss(g, why) => json!({"t": t, "event": "near miss", "gesture": g.name(), "why": format!("{why:?}")}),
        Event::Wake => json!({"t": t, "event": "turned on"}),
        Event::Sleep => json!({"t": t, "event": "turned off"}),
        Event::Fist => json!({"t": t, "event": "fist: throw away"}),
        e => json!({"t": t, "event": format!("{e:?}")}),
    }
}

fn camera(e: &Engine) -> String {
    match &e.camera { CameraState::Off => "off".into(), CameraState::Starting => "starting".into(), CameraState::On => "on".into(),
                      CameraState::Problem(p) => format!("stopped: {p}") }
}

fn draft_json(e: &Engine, frames: bool) -> Value {
    let Some(d) = &e.draft else { return json!({"draft": null, "note": "No recorded gesture is waiting. Use record_gesture."}) };
    let tries: Vec<Value> = d.recorder.tries().iter().enumerate().map(|(i, t)| {
        let start = t.times.first().copied().unwrap_or(0.0);
        let at = |k: usize| ((t.times.get(k).copied().unwrap_or(start) - start) * 100.0).round() / 100.0;
        let mut v = json!({"try": i + 1, "frames": t.clip.len(), "kept": [t.kept.0, t.kept.1], "kept_seconds": at(t.kept.1) - at(t.kept.0)});
        if frames {
            v["frame_detail"] = t.clip.iter().enumerate().map(|(k, s)| {
                let hand = s.hand.as_ref().map(|h| { let (x, y) = h.center(); json!({"pose": h.pose.label(), "x": (x / h.aspect * 100.0).round() / 100.0, "y": (y * 100.0).round() / 100.0}) });
                json!({"frame": k, "t": at(k), "hand": hand, "two_hands": s.other.is_some(), "face": s.face.is_some()})
            }).collect();
        }
        v
    }).collect();
    json!({"name": d.custom.name, "parts": d.custom.parts, "kind": d.custom.kind, "replaces": d.custom.replaces.map(|g| g.name()),
           "action": d.action.as_ref().map(|a| a.to_string()), "notes": d.notes, "tries": tries,
           "matched_since_recorded": d.matches,
           "next": "Have the person try it (test_draft), trim or redo a try if needed, then keep_draft or discard_draft."})
}

fn fit_json(e: &Engine) -> Value {
    let table = |lines: Vec<(String, String, String)>| lines.into_iter().map(|(what, standard, theirs)| json!({"limit": what, "standard": standard, "theirs": theirs})).collect::<Vec<_>>();
    let c = &e.ctl.config;
    let waiting = e.fitted.as_ref().map(|(_, o)| json!({"limits": table(o.lines.clone()),
        "swipes_counted": {"standard": o.standard.caught, "theirs": o.fitted.caught, "of": o.standard.swipes},
        "everyday_movements_taken_for_swipes": {"standard": o.standard.fooled, "theirs": o.fitted.fooled, "of": o.standard.everyday}}));
    json!({"kept": table(gesture_core::fit::describe(c, &c.fit)), "waiting_to_be_kept": waiting,
           "recording": if let Mode::Fit(f) = &e.mode { Some(json!({"step": f.step() + 1, "of": f.steps().len(), "doing": f.ask().map(|a| a.title()), "problem": f.problem()})) } else { None },
           "note": "Only these numbers are ever stored. keep_fit saves what's waiting, reset_fit goes back to the standard limits."})
}

/// Waits while the person records, then describes what came of it.
fn wait_for_recording(jobs: &Jobs) -> Answer {
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        let state = on_main(jobs, |e, _| match &e.mode { Mode::Create(r) => Err(r.prompt()), _ => Ok(e.draft.is_some()) })?;
        match state {
            Ok(true) => return on_main(jobs, |e, _| draft_json(e, false)),
            Ok(false) => return Err("Recording stopped before it finished: the camera stopped, or it was cancelled in the window.".into()),
            Err(prompt) if Instant::now() > until => return Ok(json!({"still_recording": true, "asking": prompt,
                "note": "A try didn't work and is being asked for again. Call get_draft in a little while."})),
            Err(_) => wait(0.25),
        }
    }
}

// ---- the tools ----

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description, "inputSchema": {"type": "object", "properties": properties, "required": required}})
}

fn tools() -> Vec<Value> {
    let gesture = json!({"type": "string", "description": "A gesture's name from list_gestures, such as \"thumb left\" or \"custom 2\", or the name given to one of your own."});
    let app = json!({"type": "string", "description": "An app's id (find_app gives it): a bundle id such as com.apple.Safari on a Mac, the program's name such as chrome on Windows, the window class such as firefox on Linux. For that app only; leave out for all apps."});
    let bundle = json!({"type": "string", "description": "The app's id, from find_app."});
    let starter_ids: Vec<&str> = STARTERS.iter().map(|s| s.id).collect();
    let action = json!({"type": ["string", "array", "null"], "items": {"type": "string"},
        "description": "An action, such as \"keys cmd+k\" (see list_actions); several steps as a list or joined with \";\". null clears it, so the shared setting applies."});
    let try_n = json!({"type": "integer", "minimum": 1, "maximum": 3, "description": "Which try, from 1."});
    vec![
        tool("get_status", "What Gesture Control is doing right now: camera, whether gestures are on, the app in front, any recording in progress, problems, and whether a newer version is out (only the person can install it, with Update in the window).", json!({}), &[]),
        tool("list_gestures", "Every gesture, built in and recorded, with how to do it and what it does, plus combos. With app, also that app's own settings and what each does there.", json!({"app": app}), &[]),
        tool("list_actions", "The kinds of action a gesture can do and how to write them, the system's ready-made shortcuts and text-editing ones, and every key name.", json!({}), &[]),
        tool("set_action", "Sets what a gesture does, in all apps or one app, and optionally only while the other hand holds the modifier pose (a fist by default).",
             json!({"gesture": gesture, "action": action, "app": app, "with_modifier": {"type": "boolean"}}), &["gesture", "action"]),
        tool("set_combo", "Sets what two gestures one after the other do (the second within 1.5 s). null removes the combo.",
             json!({"first": gesture, "then": gesture, "action": action, "app": app}), &["first", "then", "action"]),
        tool("list_apps", "Apps with their own gesture settings, and apps running now with their app ids.", json!({}), &[]),
        tool("find_app", "Finds installed apps by name and gives their app ids, and whether each is open. Use it rather than guessing an app id.",
             json!({"name": {"type": "string", "description": "All or part of the app's name, such as \"figma\"."}}), &["name"]),
        tool("list_app_shortcuts", "Every command in an app's menus with its keyboard shortcut, read from the app itself, plus which of its shortcuts gestures already press. The app must be open: open=true opens it first.",
             json!({"bundle_id": bundle, "open": {"type": "boolean"}, "all": {"type": "boolean", "description": "Include commands without a shortcut."}}), &["bundle_id"]),
        tool("suggest_setup", "Proposes gestures for an app from its own menu shortcuts and the gestures still free there, with a starter set if one fits. Changes nothing: show the person the proposal, then save what they agree to with set_action.",
             json!({"bundle_id": bundle, "open": {"type": "boolean"}}), &["bundle_id"]),
        tool("list_starters", "Ready-made sets of gestures for kinds of app (web browser, slides, documents, chat), to put on any app.", json!({}), &[]),
        tool("apply_starter", "Puts a starter set's gestures on an app (adding the app if need be), replacing only the gestures the set covers.",
             json!({"bundle_id": bundle, "starter": {"type": "string", "enum": starter_ids}}), &["bundle_id", "starter"]),
        tool("try_action", "Brings an app to the front and does an action there once, so the person can see it does the right thing before it goes on a gesture. Ask first: it really presses the keys.",
             json!({"bundle_id": bundle, "action": action}), &["bundle_id", "action"]),
        tool("add_app", "Gives an app its own gesture settings, empty or from a starter set.", json!({"bundle_id": bundle, "starter": {"type": "string", "enum": starter_ids}}), &["bundle_id"]),
        tool("remove_app", "Removes an app's own gesture settings, so it uses the shared ones.", json!({"bundle_id": {"type": "string"}}), &["bundle_id"]),
        tool("get_settings", "All other settings: controls (turning on and off, cursor, clicking, scrolling, modifier hand, tilting the hand to move the cursor on), timing, motion, dictation, panel and camera. Gesture actions are in list_gestures.", json!({}), &[]),
        tool("update_settings", "Changes settings by their dotted names from get_settings, such as {\"controls.turn_cursor\": false, \"timing.wake_hold\": 1.2, \"dictation.with\": \"keys\"}. null returns one to its default.",
             json!({"changes": {"type": "object"}}), &["changes"]),
        tool("update_gesture", "Tunes one gesture: switch it off, how long to hold it (seconds), how far to swipe (palm lengths), how forgiving one of your own is (leeway: below 1 stricter, above 1 looser), only_mine (only your recorded version counts), or rename one of your own. null returns a value to the shared setting.",
             json!({"gesture": gesture, "off": {"type": ["boolean", "null"]}, "hold": {"type": ["number", "null"]}, "distance": {"type": ["number", "null"]},
                    "leeway": {"type": ["number", "null"]}, "only_mine": {"type": ["boolean", "null"]}, "name": {"type": "string"}}), &["gesture"]),
        tool("delete_gesture", "Deletes one of your own recorded gestures, and everything set for it.", json!({"gesture": gesture}), &["gesture"]),
        tool("record_gesture", "Records a new gesture from the person doing it in front of the camera: 3 seconds relaxed, then three tries, each after a countdown of beeps (a hold is 1 s, a movement 2.5 s). Tell the person what to do before calling. Waits until done and returns the recording to look over; nothing is kept until keep_draft. replaces records the person's own way of doing a built-in gesture.",
             json!({"name": {"type": "string"}, "parts": {"type": "string", "enum": ["one-hand", "two-hands", "face", "hand-and-face"]},
                    "kind": {"type": "string", "enum": ["hold", "move"], "description": "hold: a shape held still. move: a movement."},
                    "replaces": gesture, "action": action}), &["name", "parts", "kind"]),
        tool("fit_to_person", "Fits the limits of the basic gestures to the person: they do each swipe three times, a few everyday movements that shouldn't count, then the other gestures, about two minutes in all, following beeps and the floating panel. Use it when gestures are hard to do or ordinary movements set them off. Tell the person first. Returns after at most 4 minutes; nothing changes until keep_fit. With only=\"resting\" they just rest their chin or cheek on a hand twice, about 20 seconds, for when that sets something off; with only=\"tilting\" they pinch and tilt their hand to each side twice, to learn how far is comfortable for moving the cursor on. Everything fitted before stays.", json!({"only": {"type": "string", "enum": ["resting", "tilting"]}}), &[]),
        tool("get_fit", "The limits fitted to the person, any waiting to be kept, and how far a recording has got.", json!({}), &[]),
        tool("keep_fit", "Keeps the limits just fitted.", json!({}), &[]),
        tool("reset_fit", "Throws away fitted limits, kept or waiting, and goes back to the standard ones.", json!({}), &[]),
        tool("get_draft", "The recorded gesture waiting to be kept: its tries, which frames of each are used, notes about clashes, and with frames=true where the hand was in every frame, for trimming.",
             json!({"frames": {"type": "boolean"}}), &[]),
        tool("redo_try", "Records one try of the waiting gesture again, keeping the others. Tell the person first.", json!({"try": try_n}), &["try"]),
        tool("trim_try", "Uses only frames from..to (counted from 0) of one try of the waiting gesture, cutting fidgeting before or after it.",
             json!({"try": try_n, "from": {"type": "integer", "minimum": 0}, "to": {"type": "integer", "minimum": 1}}), &["try", "from", "to"]),
        tool("test_draft", "Counts how many times the person does the waiting gesture in the next few seconds, without it doing anything. Tell them to try it, and to try near misses.",
             json!({"seconds": {"type": "number", "minimum": 1, "maximum": 30}}), &[]),
        tool("keep_draft", "Keeps the waiting gesture, optionally setting what it does in all apps.", json!({"action": action}), &[]),
        tool("discard_draft", "Throws away the waiting gesture.", json!({}), &[]),
        tool("watch", "Watches for the given seconds and returns every gesture recognized, near misses, and what each did. Use it to check that the person's gestures work.",
             json!({"seconds": {"type": "number", "minimum": 1, "maximum": 120}, "stop_after_first": {"type": "boolean"}}), &[]),
        tool("set_gestures_on", "Turns gesture recognition on or off, as the person's turn-on and turn-off gestures do.", json!({"on": {"type": "boolean"}}), &["on"]),
        tool("run_action", "Does an action right now, as a gesture would, to try it out: \"keys cmd+t\", \"open com.apple.Safari\" and so on.", json!({"action": action}), &["action"]),
        tool("record_samples", "Saves what the camera tracks (points only, never pictures) while the person does gestures, for analyze_samples. Tell them what to do first. Waits until done.",
             json!({"seconds": {"type": "number", "minimum": 3, "maximum": 120}, "label": {"type": "string"}}), &[]),
        tool("analyze_samples", "Plays saved samples through the recognizer with the current settings and reports what was recognized, how often hands were seen, and scrolling. Leave out path for the newest.",
             json!({"path": {"type": "string"}, "app": app}), &[]),
        tool("list_samples", "Saved sample recordings, newest first.", json!({}), &[]),
    ]
}

const INSTRUCTIONS: &str = "Gesture Control turns hand and face gestures seen by the computer's camera into actions: shortcuts, typing, opening apps, \
dictation and more, in all apps or per app. Start with get_status and list_gestures. Change what gestures do with set_action and \
set_combo, other settings with update_settings, and check the result by asking the person to do the gesture while you call watch. \
To make a new gesture, tell the person what to do, call record_gesture, look at the notes, have them try it with test_draft, \
trim_try or redo_try if a try went wrong, then keep_draft with an action. Recording needs the person in front of the camera. \
To set up an app: find_app for its app id, suggest_setup (or list_app_shortcuts) to see its real commands, agree a mapping with the \
person, save it with set_action and app, and try_action anything uncertain. The set_up_app prompt walks through it. \
Dictation is optional and works with any dictation app: set dictation.with to \"keys\" with dictation.keys, or to \"commands\" \
with dictation.start, dictation.stop and dictation.cancel, using update_settings.";

fn set_up_prompt(app: &str) -> String {
    format!("Help me set up hand gestures for {app} in Gesture Control.\n\n\
1. Call find_app to get {app}'s app id. If there are several matches, ask me which.\n\
2. Call suggest_setup with open=true. It reads {app}'s own menu shortcuts and lists the gestures that are still free there.\n\
3. Show me the proposal as a short table (gesture, what it does, shortcut) and ask what I use most in {app}; adjust it with me. \
Prefer swipes for moving between things, finger counts for the commands I use most, and leave dictation, undo and the editing gestures alone \
unless I ask.\n\
4. Save what I agree to with set_action, passing app as the app id.\n\
5. Offer to try one or two with try_action, and then to check the gestures themselves: ask me to do one while you call watch.\n\
Keep everything I already set in other apps as it is.")
}

/// Commands worth a gesture, most useful first: how a menu command's name starts, and what kind it is.
const USEFUL: &[(&str, &str)] = &[
    ("show previous tab", "previous"), ("select previous tab", "previous"), ("previous tab", "previous"), ("go back", "previous"), ("back", "previous"),
    ("previous", "previous"),
    ("show next tab", "next"), ("select next tab", "next"), ("next tab", "next"), ("go forward", "next"), ("forward", "next"), ("next", "next"),
    ("find", "find"), ("search", "find"), ("quick open", "find"), ("go to file", "find"), ("jump to", "find"),
    ("new tab", "new"), ("new window", "new"), ("new", "new"), ("send", "send"),
    ("toggle sidebar", "view"), ("show sidebar", "view"), ("hide sidebar", "view"), ("zoom in", "view"), ("zoom out", "view"),
    ("reload", "view"), ("refresh", "view"), ("play", "play"), ("pause", "play"), ("save", "save"), ("close tab", "close"),
];

fn read_menus(bundle: &str, open: bool) -> Result<Vec<apps::MenuCommand>, String> {
    match apps::menu_commands(bundle) {
        Err(e) if open && e.contains("isn't open") => {
            actions::open_app(bundle)?;
            for _ in 0..20 { wait(0.5); if let Ok(list) = apps::menu_commands(bundle) && !list.is_empty() { return Ok(list) } }
            apps::menu_commands(bundle)
        }
        r => r,
    }
}

fn suggest(c: &Config, bundle: &str, commands: &[apps::MenuCommand]) -> Value {
    use Gesture::*;
    let taken: Vec<Gesture> = c.app(bundle).map(|a| a.gestures.keys().copied().collect()).unwrap_or_default();
    // Editing, dictation and the like are worth keeping the same everywhere.
    let keep = [Chin, ThumbsUp, ThumbsDown, ThumbLeft, RockOn, BothPalms];
    let free: Vec<Gesture> = [SwipeLeft, SwipeRight, SwipeUp, SwipeDown, One, Two].into_iter()
        .filter(|g| !taken.contains(g) && !c.is_control(*g) && !c.tweak(*g).off).collect();
    let mut scored: Vec<(usize, &str, String, String)> = commands.iter().filter_map(|m| {
        let keys = m.keys.clone()?;
        let name = m.path.last()?.to_lowercase().trim_end_matches(['…', '.']).trim().to_string();
        let (rank, kind) = USEFUL.iter().enumerate().find(|(_, (start, _))| name.starts_with(start)).map(|(i, (_, k))| (i, *k))?;
        Some((rank, kind, m.path.join(" > "), keys))
    }).collect();
    scored.sort_by_key(|s| s.0);
    scored.dedup_by(|a, b| a.3 == b.3);
    let mut proposal = vec![];
    let mut used = vec![];
    let mut give = |g: Gesture, pick: &dyn Fn(&(usize, &str, String, String)) -> bool, proposal: &mut Vec<Value>| {
        if !free.contains(&g) { return }
        if let Some(s) = scored.iter().find(|s| !used.contains(&s.3) && pick(s)) {
            used.push(s.3.clone());
            proposal.push(json!({"gesture": g.name(), "command": s.2, "action": format!("keys {}", s.3)}));
        }
    };
    // Swipes move between things; finger counts for the commands used most.
    give(SwipeLeft, &|s| s.1 == "previous", &mut proposal);
    give(SwipeRight, &|s| s.1 == "next", &mut proposal);
    give(One, &|s| s.1 == "find", &mut proposal);
    give(Two, &|s| s.1 == "new", &mut proposal);
    give(SwipeUp, &|s| s.1 == "view", &mut proposal);
    give(SwipeDown, &|s| s.1 == "view" || s.1 == "play", &mut proposal);
    let names: Vec<String> = commands.iter().filter_map(|m| m.path.last().map(|s| s.to_lowercase())).collect();
    let has = |w: &str| names.iter().any(|n| n.contains(w));
    let fits = if has("new tab") && has("reopen closed tab") || has("new tab") && has("bookmark") { Some("browser") }
        else if has("slideshow") || has("play slideshow") || has("start presentation") { Some("slides") } else { None };
    json!({"proposal": proposal, "free_gestures": free.iter().map(|g| g.name()).collect::<Vec<_>>(),
           "kept_the_same_everywhere": keep.iter().map(|g| g.name()).collect::<Vec<_>>(),
           "starter_that_fits": fits,
           "other_commands_with_shortcuts": scored.iter().filter(|s| !used.contains(&s.3)).take(25).map(|s| json!({"command": s.2, "action": format!("keys {}", s.3)})).collect::<Vec<_>>(),
           "note": "Nothing is saved yet. Show the person, then save with set_action (app = this app id). list_app_shortcuts has every command."})
}

fn call(name: &str, args: &Value, jobs: &Jobs) -> Answer {
    if !on_main(jobs, |e, _| e.ctl.config.agents)? {
        return Err("Agents are turned off in Gesture Control's Settings, under Agents.".into());
    }
    match name {
        "get_status" => on_main(jobs, |e, cx| {
            let updater = cx.global::<crate::update::Shared>().0.read(cx);
            let view = e.view();
            let mode = match &e.mode { Mode::Normal => "normal".to_string(), Mode::TryOut(b) => format!("trying out {b}'s gestures"), Mode::Create(r) => format!("recording a gesture: {}", r.prompt()),
                Mode::Fit(f) => format!("fitting gestures to the person: {}", f.ask().map_or("done".into(), |a| a.title())) };
            json!({"version": crate::update::current().to_string(), "newer_version": updater.offer.as_ref().map(|o| o.version.to_string()),
                   "can_press_keys": actions::can_press_keys(), "camera_allowed": gesture_platform::camera::allowed(),
                   "camera": camera(e), "gestures_on": e.ctl.rec.awake, "paused_looking_away": e.ctl.rec.paused, "mode": mode,
                   "front_app": actions::front_app().map(|a| json!({"name": a.name, "bundle_id": a.bundle_id})),
                   "panel": view.map(|v| json!({"title": v.title, "message": v.message})),
                   "modifier_held": e.ctl.rec.modified, "dictating": e.ctl.is_recording(),
                   "saving_samples_seconds_left": e.capturing(), "gesture_waiting_to_be_kept": e.draft.is_some(),
                   "settings_file": crate::engine::config_path(), "settings_problem": e.config_error, "save_problem": e.save_error})
        }),
        "list_gestures" => {
            let c = config(jobs)?;
            let app = opt(args, "app");
            let combo = |x: &Combo, app: Option<&str>| json!({"first": x.first.name(), "then": x.then.name(), "action": x.action.to_string(), "app": app});
            let mut combos: Vec<Value> = c.combos.iter().map(|x| combo(x, None)).collect();
            for a in &c.apps { combos.extend(a.combos.iter().map(|x| combo(x, Some(&a.bundle_id)))) }
            Ok(json!({"gestures": c.all_gestures().into_iter().map(|g| gesture_json(&c, g, app.as_deref())).collect::<Vec<_>>(),
                      "combos": combos, "modifier_pose": c.controls.modifier.name(),
                      "note": "An app's own setting wins over all_apps. Gestures in used_for do nothing else."}))
        }
        "list_actions" => {
            let (keys, lone) = gesture_core::keys::key_names();
            let named = |list: &[(&str, &str)]| list.iter().map(|(n, k)| json!({"name": n, "action": format!("keys {k}")})).collect::<Vec<_>>();
            Ok(json!({
                "kinds": [
                    {"action": "keys <shortcut>", "example": "keys cmd+shift+t", "does": "Presses a shortcut. Modifiers: cmd, ctrl, alt, shift, super. On Windows and Linux cmd means Ctrl and super is the Windows or Super key. Deleting keys repeat while a held gesture is held."},
                    {"action": "type <text>", "example": "type On my way", "does": "Types text."},
                    {"action": "send", "does": "Presses Return, to send what was dictated."},
                    {"action": "open <app id>", "example": "open com.apple.Safari", "does": "Opens or switches to an app."},
                    {"action": "url <link>", "example": "url https://example.com", "does": "Opens a link."},
                    {"action": "run <command>", "example": "run say hello", "does": "Runs a shell command."},
                    {"action": "record", "does": "Dictates while the gesture is held (held gestures only, and not as one of several steps)."},
                    {"action": "toggle recording", "does": "Starts dictating, or finishes if already dictating."},
                    {"action": "click"}, {"action": "double click"},
                    {"action": "show gestures", "does": "Shows what every gesture does, while held."},
                    {"action": "turn off", "does": "Turns gestures off."},
                    {"action": "nothing", "does": "Does nothing, even where all apps sets something."},
                ],
                "several_steps": "Join actions with \";\", such as \"keys cmd+l; type news; keys return\".",
                "system": named(gesture_core::keys::system()), "editing_text": named(gesture_core::keys::editing()),
                "keys": keys, "modifier_keys_alone": lone,
            }))
        }
        "set_action" => {
            let (g, action, app, modified) = (need(args, "gesture")?, action_arg(args, "action")?, opt(args, "app"), args["with_modifier"].as_bool().unwrap_or(false));
            edit(jobs, move |c| {
                let g = gesture(c, &g)?;
                if let Some(a) = &action && a.needs_holding() && !c.can_hold(g) { return Err(format!("\"{a}\" needs a gesture that is held, and {} isn't", g.name())) }
                if c.is_control(g) { return Err(format!("{} is used under Controls, so it can't do anything else. Change that with update_settings first.", g.name())) }
                let map = match app.as_deref() {
                    Some(b) => { let p = app_mut(c, b); if modified { &mut p.modified } else { &mut p.gestures } }
                    None => if modified { &mut c.everywhere_modified } else { &mut c.everywhere },
                };
                match action { Some(a) => { map.insert(g, a); } None => { map.remove(&g); } }
                Ok(gesture_json(c, g, app.as_deref()))
            })
        }
        "set_combo" => {
            let (first, then, action, app) = (need(args, "first")?, need(args, "then")?, action_arg(args, "action")?, opt(args, "app"));
            edit(jobs, move |c| {
                let (first, then) = (gesture(c, &first)?, gesture(c, &then)?);
                if action.as_ref().is_some_and(|a| a.needs_holding()) { return Err("A combo can't dictate while held".into()) }
                let list = match app.as_deref() { Some(b) => &mut app_mut(c, b).combos, None => &mut c.combos };
                list.retain(|x| !(x.first == first && x.then == then));
                let set = action.as_ref().map(|a| a.to_string());
                if let Some(a) = action { list.push(Combo { first, then, action: a }) }
                Ok(json!({"first": first.name(), "then": then.name(), "action": set, "app": app}))
            })
        }
        "list_apps" => on_main(jobs, |e, _| json!({
            "with_own_settings": e.ctl.config.apps.iter().map(|a| json!({"name": a.name, "bundle_id": a.bundle_id, "gestures_set": a.gestures.len() + a.modified.len()})).collect::<Vec<_>>(),
            "running": actions::running_apps().into_iter().map(|a| json!({"name": a.name, "bundle_id": a.bundle_id})).collect::<Vec<_>>(),
        })),
        "find_app" => {
            let want = need(args, "name")?.to_lowercase();
            let running: Vec<String> = actions::running_apps().into_iter().map(|a| a.bundle_id.to_lowercase()).collect();
            let mut found: Vec<Value> = apps::installed_apps().into_iter()
                .filter(|a| a.name.to_lowercase().contains(&want) || a.bundle_id.to_lowercase().contains(&want))
                .map(|a| json!({"name": a.name, "bundle_id": a.bundle_id, "open": running.contains(&a.bundle_id.to_lowercase()), "path": a.path})).collect();
            found.sort_by_key(|v| v["name"].as_str().map_or(true, |n| n.to_lowercase() != want));
            if found.is_empty() { return Err(format!("No installed app matches \"{want}\". list_apps shows the apps open now.")) }
            Ok(json!({"apps": found}))
        }
        "list_app_shortcuts" => {
            let (b, open, all) = (need(args, "bundle_id")?, args["open"].as_bool().unwrap_or(false), args["all"].as_bool().unwrap_or(false));
            let commands = read_menus(&b, open)?;
            let c = config(jobs)?;
            let pressed: Vec<String> = c.all_gestures().into_iter().filter_map(|g| match c.action(&b, g) { Some(Action::Keys(k)) => Some(k.clone()), _ => None }).collect();
            let list: Vec<Value> = commands.iter().filter(|m| all || m.keys.is_some()).map(|m| json!({"command": m.path.join(" > "),
                "action": m.keys.as_ref().map(|k| format!("keys {k}")), "shown_as": m.keys.as_ref().and_then(|k| gesture_core::keys::parse(k).ok()).map(|c| c.symbols()),
                "a_gesture_presses_it": m.keys.as_ref().is_some_and(|k| pressed.contains(k))})).collect();
            let name = actions::running_apps().into_iter().find(|a| a.bundle_id.eq_ignore_ascii_case(&b)).map_or_else(|| gesture_core::config::app_name(&b), |a| a.name);
            Ok(json!({"app": name, "commands": list}))
        }
        "suggest_setup" => {
            let (b, open) = (need(args, "bundle_id")?, args["open"].as_bool().unwrap_or(false));
            let commands = read_menus(&b, open)?;
            let c = config(jobs)?;
            Ok(suggest(&c, &b, &commands))
        }
        "list_starters" => Ok(json!({"starters": STARTERS.iter().map(|s| json!({"id": s.id, "name": s.name, "about": s.about,
            "gestures": s.gestures().iter().map(|(g, a)| (g.name(), Value::String(a.to_string()))).collect::<Map<_, _>>()})).collect::<Vec<_>>()})),
        "apply_starter" => {
            let (b, id) = (need(args, "bundle_id")?, need(args, "starter")?);
            let s = starter(&id).ok_or(format!("No starter called \"{id}\"; list_starters has them"))?;
            edit(jobs, move |c| {
                let p = app_mut(c, &b);
                p.gestures.extend(s.gestures());
                Ok(json!({"app": p.name, "bundle_id": p.bundle_id, "gestures": p.gestures.iter().map(|(g, a)| (g.name(), Value::String(a.to_string()))).collect::<Map<_, _>>()}))
            })
        }
        "try_action" => {
            let b = need(args, "bundle_id")?;
            let a = action_arg(args, "action")?.ok_or("\"action\" is needed")?;
            actions::open_app(&b)?;
            for _ in 0..20 { if actions::front_app().is_some_and(|f| f.bundle_id.eq_ignore_ascii_case(&b)) { break } wait(0.15) }
            wait(0.4);
            on_main(jobs, move |e, _| {
                let said = describe(&a);
                let effects = e.ctl.do_action(a, e.now)?;
                e.carry_out(effects);
                Ok(json!({"did": said, "in": gesture_core::config::app_name(&b)}))
            })?
        }
        "add_app" => {
            let b = need(args, "bundle_id")?;
            let s = match opt(args, "starter") { Some(id) => Some(starter(&id).ok_or(format!("No starter called \"{id}\"; list_starters has them"))?), None => None };
            edit(jobs, move |c| { let p = app_mut(c, &b); if let Some(s) = s { p.gestures.extend(s.gestures()) } Ok(json!({"name": p.name, "bundle_id": p.bundle_id, "gestures": p.gestures.iter().map(|(g, a)| (g.name(), Value::String(a.to_string()))).collect::<Map<_, _>>()})) })
        }
        "remove_app" => {
            let b = need(args, "bundle_id")?;
            edit(jobs, move |c| {
                let before = c.apps.len();
                c.apps.retain(|a| !a.bundle_id.eq_ignore_ascii_case(&b));
                if c.apps.len() == before { Err(format!("{b} has no settings of its own")) } else { Ok(json!({"removed": b})) }
            })
        }
        "get_settings" => {
            let c = config(jobs)?;
            let mut v = serde_json::to_value(&c).map_err(|e| e.to_string())?;
            if let Some(m) = v.as_object_mut() { for k in HIDDEN { m.remove(*k); } }
            Ok(json!({"settings": v, "note": "Change these with update_settings, using dotted names such as \"controls.steady_walk\". What gestures do is in list_gestures."}))
        }
        "update_settings" => {
            let changes = args.get("changes").and_then(Value::as_object).cloned().ok_or("\"changes\" must be an object of setting names and values")?;
            edit(jobs, move |c| update_settings(c, &changes))
        }
        "update_gesture" => {
            let (g, args) = (need(args, "gesture")?, args.clone());
            edit(jobs, move |c| {
                let g = gesture(c, &g)?;
                if let Some(name) = opt(&args, "name") {
                    let Gesture::Custom(id) = g else { return Err("Only your own gestures can be renamed".into()) };
                    if let Some(x) = c.custom.iter_mut().find(|x| x.id == id) { x.name = name }
                }
                let mut t = c.tweak(g);
                let num = |key: &str, low: f64, high: f64| -> Result<Option<Option<f64>>, String> {
                    match args.get(key) {
                        None => Ok(None),
                        Some(Value::Null) => Ok(Some(None)),
                        Some(v) => v.as_f64().filter(|n| (low..=high).contains(n)).map(|n| Some(Some(n))).ok_or(format!("\"{key}\" must be from {low} to {high}")),
                    }
                };
                let flag = |key: &str| -> Result<Option<bool>, String> {
                    match args.get(key) { None => Ok(None), Some(Value::Null) => Ok(Some(false)), Some(v) => v.as_bool().map(Some).ok_or(format!("\"{key}\" must be true or false")) }
                };
                if let Some(v) = flag("off")? { t.off = v }
                if let Some(v) = flag("only_mine")? {
                    if v && c.version_of(g).is_none() { return Err(format!("There's no recorded version of {} yet", g.name())) }
                    t.only_mine = v;
                }
                if let Some(v) = num("hold", 0.1, 5.0)? { t.hold = v }
                if let Some(v) = num("distance", 0.3, 4.0)? {
                    if v.is_some() && !g.is_swipe() { return Err("Only swipes have a distance".into()) }
                    t.distance = v.map(|d| d as f32);
                }
                if let Some(v) = num("leeway", 0.3, 3.0)? {
                    if v.is_some() && !matches!(g, Gesture::Custom(_)) && c.version_of(g).is_none() { return Err("Only recorded gestures have leeway".into()) }
                    t.leeway = v.map(|d| d as f32);
                }
                if t == Tweak::default() { c.tweaks.remove(&g); } else { c.tweaks.insert(g, t); }
                Ok(gesture_json(c, g, None))
            })
        }
        "delete_gesture" => {
            let g = need(args, "gesture")?;
            edit(jobs, move |c| {
                let Gesture::Custom(id) = gesture(c, &g)? else { return Err("Only your own recorded gestures can be deleted. Built-in ones can be switched off with update_gesture.".into()) };
                let name = c.gesture_name(Gesture::Custom(id));
                c.remove_custom(id);
                Ok(json!({"deleted": name}))
            })
        }
        "record_gesture" => {
            let name = need(args, "name")?;
            let parts = parts(&need(args, "parts")?)?;
            let kind = match need(args, "kind")?.as_str() { "hold" => Kind::Hold, "move" => Kind::Move, _ => return Err("\"kind\" must be hold or move".into()) };
            let replaces = opt(args, "replaces");
            let action = if args.get("action").is_some() { action_arg(args, "action")? } else { None };
            if replaces.is_some() && action.is_some() { return Err("A recorded version of a built-in gesture does what that gesture does, so leave out action".into()) }
            on_main(jobs, move |e, cx| {
                if e.camera != CameraState::On { return Err(format!("The camera is {}", camera(e))) }
                if matches!(e.mode, Mode::Create(_) | Mode::Fit(_)) { return Err("A gesture is already being recorded".to_string()) }
                let replaces = match replaces {
                    Some(r) => match Gesture::parse(&r.to_lowercase()) {
                        Some(g) if !matches!(g, Gesture::Custom(_)) => Some(g),
                        _ => return Err(format!("\"{r}\" isn't a built-in gesture")),
                    },
                    None => None,
                };
                e.start_recorder(&name, parts, kind, replaces, cx);
                Ok(())
            })??;
            let result = wait_for_recording(jobs)?;
            if let Some(a) = action { on_main(jobs, move |e, _| if let Some(d) = e.draft.as_mut() { d.action = Some(a) })?; }
            if result.get("still_recording").is_some() { Ok(result) } else { on_main(jobs, |e, _| draft_json(e, false)) }
        }
        "fit_to_person" => {
            use gesture_core::fit::{Ask, REST, steps};
            let only = match opt(args, "only").as_deref() { None => None, Some("resting") => Some(REST), Some("tilting") => Some(Ask::Tilt), Some(o) => return Err(format!("\"only\" can be resting or tilting, not \"{o}\"")) };
            on_main(jobs, move |e, cx| {
                if e.camera != CameraState::On { return Err(format!("The camera is {}", camera(e))) }
                if matches!(e.mode, Mode::Create(_) | Mode::Fit(_)) { return Err("Something is already being recorded".to_string()) }
                if only.is_some_and(|a| !steps(&e.ctl.config).contains(&a)) { return Err("That is switched off in the settings, so there is nothing to fit".to_string()) }
                match only { Some(a) => e.start_fitting_just(a, cx), None => e.start_fitting(cx) }
                Ok(())
            })??;
            let until = Instant::now() + Duration::from_secs(240);
            while Instant::now() < until && on_main(jobs, |e, _| matches!(e.mode, Mode::Fit(_)))? { wait(0.25) }
            on_main(jobs, |e, _| fit_json(e))
        }
        "get_fit" => on_main(jobs, |e, _| fit_json(e)),
        "keep_fit" => on_main(jobs, |e, cx| {
            let Some(fit) = e.fitted.as_ref().map(|(_, o)| o.fit.clone()) else { return Err("Nothing is waiting to be kept. Use fit_to_person.".to_string()) };
            e.keep_fit(fit, cx);
            Ok(fit_json(e))
        })?,
        "reset_fit" => on_main(jobs, |e, cx| { e.keep_fit(gesture_core::fit::Fit::default(), cx); fit_json(e) }),
        "get_draft" => { let frames = args["frames"].as_bool().unwrap_or(false); on_main(jobs, move |e, _| draft_json(e, frames)) }
        "redo_try" => {
            let i = number(args, "try", 0.0, 1.0, 3.0)? as usize;
            on_main(jobs, move |e, cx| {
                let Some(d) = &e.draft else { return Err("No recorded gesture is waiting".to_string()) };
                if i == 0 || i > d.recorder.tries().len() { return Err(format!("There are tries 1 to {}", d.recorder.tries().len())) }
                if e.camera != CameraState::On { return Err(format!("The camera is {}", camera(e))) }
                e.redo_try(i - 1, cx);
                Ok(())
            })??;
            wait_for_recording(jobs)
        }
        "trim_try" => {
            let i = number(args, "try", 0.0, 1.0, 3.0)? as usize;
            let (from, to) = (number(args, "from", -1.0, 0.0, 10000.0)?, number(args, "to", -1.0, 0.0, 10000.0)?);
            if from < 0.0 || to < 0.0 { return Err("\"from\" and \"to\" are needed".into()) }
            on_main(jobs, move |e, cx| {
                let others = e.ctl.config.custom.clone();
                let Some(d) = e.draft.as_mut() else { return Err("No recorded gesture is waiting".to_string()) };
                d.recorder.trim(i.saturating_sub(1), from as usize, to as usize)?;
                let (c, notes) = d.recorder.finish(d.custom.id, &others).ok_or("The recording isn't finished")?;
                (d.custom, d.notes) = (c, notes);
                cx.emit(Changed);
                Ok(draft_json(e, false))
            })?
        }
        "test_draft" => {
            let seconds = number(args, "seconds", 8.0, 1.0, 30.0)?;
            let before = on_main(jobs, |e, _| e.draft.as_ref().map(|d| d.matches))?.ok_or("No recorded gesture is waiting")?;
            wait(seconds);
            let after = on_main(jobs, |e, _| e.draft.as_ref().map(|d| d.matches))?.ok_or("The recorded gesture went away")?;
            Ok(json!({"seconds": seconds, "matched": after - before}))
        }
        "keep_draft" => {
            let action = if args.get("action").is_some() { action_arg(args, "action")? } else { None };
            on_main(jobs, move |e, cx| {
                let Some(d) = e.draft.as_mut() else { return Err("No recorded gesture is waiting".to_string()) };
                if action.is_some() && d.custom.replaces.is_some() { return Err("A recorded version of a built-in gesture does what that gesture does, so leave out action".to_string()) }
                if let Some(a) = action { d.action = Some(a) }
                let (id, name, replaces) = (d.custom.id, d.custom.name.clone(), d.custom.replaces);
                e.keep_draft(cx);
                if let Some(s) = &e.save_error { return Err(s.clone()) }
                Ok(json!({"kept": name, "gesture": replaces.map_or(format!("custom {id}"), |g| g.name()),
                          "does": e.ctl.config.everywhere.get(&Gesture::Custom(id)).map(describe)}))
            })?
        }
        "discard_draft" => on_main(jobs, |e, cx| { let had = e.draft.take().is_some(); cx.emit(Changed); json!({"discarded": had}) }),
        "watch" => {
            let seconds = number(args, "seconds", 10.0, 1.0, 120.0)?;
            let first = args["stop_after_first"].as_bool().unwrap_or(false);
            let (start, from, problem) = on_main(jobs, |e, _| (e.log.back().map_or(0, |l| l.n), e.now, (e.camera != CameraState::On).then(|| camera(e))))?;
            if let Some(p) = problem { return Err(format!("The camera is {p}")) }
            let until = Instant::now() + Duration::from_secs_f64(seconds);
            let events = loop {
                wait(0.1);
                let events = on_main(jobs, move |e, _| e.log.iter().filter(|l| l.n > start).map(|l: &Logged| event_json(&e.ctl.config, l.event, &l.app, l.t - from)).collect::<Vec<_>>())?;
                if Instant::now() > until || first && !events.is_empty() { break events }
            };
            let on = on_main(jobs, |e, _| e.ctl.rec.awake)?;
            Ok(json!({"seconds": seconds, "events": events, "gestures_on_now": on}))
        }
        "set_gestures_on" => {
            let on = args["on"].as_bool().ok_or("\"on\" must be true or false")?;
            on_main(jobs, move |e, cx| { e.ctl.rec.awake = on; cx.emit(Changed); json!({"gestures_on": on}) })
        }
        "run_action" => {
            let a = action_arg(args, "action")?.ok_or("\"action\" is needed")?;
            on_main(jobs, move |e, _| {
                let said = describe(&a);
                let effects = e.ctl.do_action(a, e.now)?;
                e.carry_out(effects);
                Ok(json!({"did": said}))
            })?
        }
        "record_samples" => {
            let seconds = number(args, "seconds", CAPTURE_SECONDS, 3.0, 120.0)?;
            let label = opt(args, "label").unwrap_or("agent".into());
            on_main(jobs, move |e, cx| {
                if e.camera != CameraState::On { return Err(format!("The camera is {}", camera(e))) }
                if e.capturing().is_some() { return Err("Samples are already being saved".to_string()) }
                e.start_capture(&label, seconds, cx);
                e.save_error.clone().map_or(Ok(()), Err)
            })??;
            let until = Instant::now() + Duration::from_secs_f64(seconds + 20.0);
            while on_main(jobs, |e, _| e.capturing().is_some())? {
                if Instant::now() > until { return Err("Saving samples didn't finish".into()) }
                wait(0.25);
            }
            let path = on_main(jobs, |e, _| e.last_capture.clone())?;
            Ok(json!({"path": path, "seconds": seconds, "next": "analyze_samples shows what was recognized."}))
        }
        "analyze_samples" => {
            let path = match opt(args, "path") { Some(p) => PathBuf::from(p), None => samples().first().map(|(p, _)| p.clone()).ok_or("There are no saved samples")? };
            let text = std::fs::read_to_string(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
            let c = config(jobs)?;
            let app = opt(args, "app").unwrap_or_default();
            let r = gesture_core::replay::replay(&text, &c, &app);
            Ok(json!({"path": path, "seconds": r.seconds, "hands_seen": format!("{:.0}% of frames", 100.0 * r.hand_seen),
                      "two_hands_seen": format!("{:.0}% of frames", 100.0 * r.two_hands_seen),
                      "scrolled_seconds": {"up": r.scrolled.0, "down": r.scrolled.1},
                      "events": r.events.iter().map(|(t, ev)| event_json(&c, *ev, &app, *t)).collect::<Vec<_>>()}))
        }
        "list_samples" => Ok(json!({"samples": samples().into_iter().map(|(p, bytes)| json!({"path": p, "bytes": bytes})).collect::<Vec<_>>()})),
        _ => Err(format!("Unknown tool \"{name}\"")),
    }
}

/// Settings that have tools of their own.
const HIDDEN: &[&str] = &["version", "head_cursor_gone", "everywhere", "everywhere_modified", "apps", "combos", "tweaks", "custom"];

fn update_settings(c: &mut Config, changes: &Map<String, Value>) -> Answer {
    let mut doc = toml::Value::try_from(&*c).map_err(|e| e.to_string())?;
    for (path, value) in changes {
        let keys: Vec<&str> = path.split('.').collect();
        if HIDDEN.contains(&keys[0]) { return Err(format!("\"{path}\" has tools of its own: set_action, set_combo, update_gesture")) }
        let mut table = doc.as_table_mut().expect("settings are a table");
        for k in &keys[..keys.len() - 1] {
            table = table.entry(k.to_string()).or_insert(toml::Value::Table(Default::default())).as_table_mut().ok_or(format!("\"{path}\" isn't a setting"))?;
        }
        let last = keys[keys.len() - 1].to_string();
        match to_toml(value) { Some(v) => { table.insert(last, v); } None => { table.remove(&last); } }
    }
    let text = toml::to_string(&doc).map_err(|e| e.to_string())?;
    let mut new = Config::parse(&text)?;
    new.custom = std::mem::take(&mut c.custom);
    // Unknown names are dropped when read, so look for each one in what came back.
    let back = toml::Value::try_from(&new).map_err(|e| e.to_string())?;
    let mut now = Map::new();
    for path in changes.keys() {
        let found = path.split('.').try_fold(&back, |v, k| v.get(k));
        match (found, &changes[path]) {
            (Some(v), _) => { now.insert(path.clone(), serde_json::to_value(v).unwrap_or_default()); }
            (None, Value::Null) => { now.insert(path.clone(), Value::Null); }
            (None, _) => return Err(format!("There's no setting \"{path}\". See get_settings.")),
        }
    }
    *c = new;
    Ok(json!({"now": now}))
}

fn to_toml(v: &Value) -> Option<toml::Value> {
    Some(match v {
        Value::Null => return None,
        Value::Bool(b) => toml::Value::Boolean(*b),
        Value::Number(n) => n.as_i64().map(toml::Value::Integer).unwrap_or(toml::Value::Float(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => toml::Value::String(s.clone()),
        Value::Array(a) => toml::Value::Array(a.iter().filter_map(to_toml).collect()),
        Value::Object(o) => toml::Value::Table(o.iter().filter_map(|(k, v)| Some((k.clone(), to_toml(v)?))).collect()),
    })
}

fn samples() -> Vec<(PathBuf, u64)> {
    let mut v: Vec<(PathBuf, u64, std::time::SystemTime)> = std::fs::read_dir(support_dir().join("samples")).into_iter().flatten().flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| { let m = e.metadata().ok()?; Some((e.path(), m.len(), m.modified().ok()?)) }).collect();
    v.sort_by(|a, b| b.2.cmp(&a.2));
    v.into_iter().map(|(p, n, _)| (p, n)).collect()
}

// ---- the agent's end ----

/// Asks a copy of the app that's already running to show its window. False if none is running.
pub fn show_running() -> bool {
    let Ok(mut stream) = UnixStream::connect(socket_path()) else { return false };
    if writeln!(stream, "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "gesture/show"})).is_err() { return false }
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).is_ok_and(|n| n > 0)
}

/// `gesture-control --mcp`: passes messages between the agent and the app, opening the app if it isn't running.
pub fn proxy() -> i32 {
    let path = socket_path();
    let mut stream = UnixStream::connect(&path);
    if stream.is_err() {
        launch();
        let until = Instant::now() + Duration::from_secs(20);
        while stream.is_err() && Instant::now() < until {
            wait(0.2);
            stream = UnixStream::connect(&path);
        }
    }
    let Ok(stream) = stream else {
        eprintln!("Couldn't reach Gesture Control. Open the app, check Settings > Agents, and try again.");
        return 1;
    };
    let Ok(mut to_app) = stream.try_clone() else { return 1 };
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to_app);
        let _ = to_app.shutdown(std::net::Shutdown::Write);
    });
    let mut from_app = stream;
    let mut out = std::io::stdout().lock();
    let _ = std::io::copy(&mut from_app, &mut out);
    let _ = out.flush();
    0
}

fn launch() {
    let Ok(exe) = std::env::current_exe() else { return };
    #[cfg(target_os = "macos")]
    if let Some(bundle) = exe.ancestors().nth(3).filter(|b| b.extension().is_some_and(|x| x == "app")) {
        let _ = std::process::Command::new("/usr/bin/open").arg("-g").arg(bundle).status();
        return;
    }
    use std::process::Stdio;
    let _ = std::process::Command::new(exe).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

/// How to add Gesture Control to an agent, for the Settings page.
pub fn command() -> String {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or("gesture-control".into());
    format!("claude mcp add --scope user gesture-control -- \"{exe}\" --mcp")
}
