//! The whole way from asking for a new version to running it, with made-up releases served by this
//! computer: good, damaged, cut off, mislabelled, not ours, and with nowhere to put them.
//!
//! This program plays the app too: copied into a folder as `gesture-control`, it says the version
//! in the file next to it. On a Mac, releases have to be signed by the developer, which only their
//! computer can do, so here it's checked that others are refused.
use gesture_core::update::{Version, SYSTEM};
use gesture_platform::update::{self, Place, Source, Step, Stuck};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EXE: &str = if cfg!(windows) { "gesture-control.exe" } else { "gesture-control" };
const LIBRARY: &str = if cfg!(windows) { "libmediapipe.dll" } else if cfg!(target_os = "linux") { "libmediapipe.so" } else { "libmediapipe.dylib" };

fn main() {
    let exe = std::env::current_exe().unwrap();
    let beside = |f: &str| std::fs::read_to_string(exe.with_file_name(f)).unwrap_or_default();
    match std::env::args().nth(1).as_deref() {
        Some("--version") => if beside("version").is_empty() { std::process::exit(1) } else { return println!("{}", beside("version")) },
        Some("--stay") => return std::thread::sleep(Duration::from_secs(20)),
        // What the app does after an update: starts the copy that's now in its place, and quits.
        Some("--reopen") => { update::reopen(&Place::find().unwrap()).unwrap(); return std::thread::sleep(Duration::from_secs(1)) }
        Some("--after") => {
            let began = Instant::now();
            update::wait_for_old();
            return std::fs::write(exe.with_file_name("started"), format!("{} {} {:?}", beside("version"), began.elapsed().as_millis(), std::env::args().skip(3).collect::<Vec<_>>())).unwrap();
        }
        _ => {}
    }
    let tests: &[(&str, fn(&Path))] = &[
        ("asking", asking), ("files go in and come back out", files), ("an update cut off halfway is undone", cut_off),
        #[cfg(target_os = "macos")] ("only our own signature will do", not_ours),
        #[cfg(not(target_os = "macos"))] ("a good update", good),
        #[cfg(not(target_os = "macos"))] ("bad updates change nothing", bad),
        #[cfg(not(target_os = "macos"))] ("no write access", no_write),
        #[cfg(not(target_os = "macos"))] ("opens again after quitting", opens_again),
    ];
    for (i, (name, test)) in tests.iter().enumerate() {
        let dir = std::env::temp_dir().join(format!("gesture-control-updating-{}-{i}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        test(&dir.canonicalize().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
        println!("{name}: ok");
    }
}

/// A web server that answers with `releases` and `file`, sending only `sent` bytes of the file.
#[derive(Default)]
struct Shop { status: u16, releases: String, file: Vec<u8>, sent: usize, slow: bool, elsewhere: Option<&'static str> }
fn serve(shop: Shop) -> (Source, Arc<Mutex<Shop>>, u16) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let shop = Arc::new(Mutex::new(shop));
    let mine = shop.clone();
    std::thread::spawn(move || for mut s in listener.incoming().flatten() {
        let mine = mine.clone();
        std::thread::spawn(move || {
            let mut buf = [0; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let asked = String::from_utf8_lossy(&buf[..n]).into_owned();
            let path = asked.split(' ').nth(1).unwrap_or("").to_string();
            let shop = mine.lock().unwrap();
            let (status, more, body) = if path == "/releases" { (shop.status, String::new(), shop.releases.clone().into_bytes()) }
                // GitHub sends downloads on to another address.
                else if path.starts_with("/download") { (302, format!("Location: {}\r\n", shop.elsewhere.unwrap_or("/file")), vec![]) }
                else { (200, String::new(), shop.file.clone()) };
            let (sent, slow) = if path == "/file" { (shop.sent, shop.slow) } else { (body.len(), false) };
            drop(shop);
            let _ = write!(s, "HTTP/1.1 {status} x\r\nContent-Length: {}\r\n{more}Connection: close\r\n\r\n", body.len());
            for part in body[..sent.min(body.len())].chunks(1 << 16) { if s.write_all(part).is_err() { return } if slow { std::thread::sleep(Duration::from_millis(50)) } }
        });
    });
    (Source::local(port), shop, port)
}
fn listing(port: u16, version: &str, file: &[u8]) -> String {
    use sha2::Digest;
    let sha: String = sha2::Sha256::digest(file).iter().map(|b| format!("{b:02x}")).collect();
    let name = format!("Gesture-Control-{version}-{SYSTEM}");
    serde_json::json!([{"tag_name": format!("v{version}"), "draft": false, "prerelease": false, "body": "Better.", "assets": [
        {"name": name, "state": "uploaded", "size": file.len(), "digest": format!("sha256:{sha}"), "browser_download_url": format!("http://127.0.0.1:{port}/download/v{version}/{name}")}]}]).to_string()
}
fn put(dir: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(dir).unwrap();
    for (n, text) in files { std::fs::write(dir.join(n), text).unwrap() }
}
/// Every file in a folder and what's in it, except the program.
fn look(dir: &Path) -> Vec<(String, String)> {
    let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name() != EXE)
        .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(e.path()).unwrap_or("folder".into()))).collect();
    v.sort();
    v
}
#[allow(dead_code)]
fn run(exe: &Path, arg: &str) -> Child { Command::new(exe).arg(arg).spawn().unwrap() }
const NOW: Version = Version(0, 8, 0);

fn asking(_: &Path) {
    let (source, shop, port) = serve(Shop { status: 200, ..Default::default() });
    let ask = |status: u16, releases: String| { (shop.lock().unwrap().status, shop.lock().unwrap().releases) = (status, releases); update::check(&source, NOW) };
    assert_eq!(ask(200, listing(port, "0.9.0", b"x")).unwrap().unwrap().version, Version(0, 9, 0));
    assert_eq!(ask(200, listing(port, "0.8.0", b"x")).unwrap(), None);
    assert_eq!(ask(200, listing(port, "0.7.0", b"x")).unwrap(), None, "an older one is never offered");
    assert!(ask(403, "{}".into()).unwrap_err().contains("an hour"));
    assert!(ask(500, "".into()).unwrap_err().contains("500"));
    assert!(ask(200, "<html>Sign in to the wifi</html>".into()).is_err());
    assert!(update::check(&Source::local(1), NOW).unwrap_err().contains("reach GitHub"));
}

fn files(dir: &Path) {
    let (new, root) = (dir.join("new"), dir.join("app"));
    put(&new, &[("a", "new a"), ("b", "same"), ("c", "new c"), (EXE, "new"), ("x.desktop", "new")]);
    let old = [("a", "old a"), ("b", "same"), (EXE, "old"), ("mine.txt", "mine"), ("x.desktop", "changed")];
    put(&root, &old);
    update::swap_files(&new, &root, EXE.as_ref()).unwrap();
    assert_eq!(std::fs::read_to_string(root.join(EXE)).unwrap(), "new");
    update::undo_files(&root, EXE.as_ref()).unwrap(); // finished, so this only clears up
    assert_eq!(std::fs::read_to_string(root.join(EXE)).unwrap(), "new");
    let want = [("a", "new a"), ("b", "same"), ("c", "new c"), ("mine.txt", "mine"), ("x.desktop", "changed")];
    assert_eq!(look(&root), want.map(|(a, b)| (a.to_string(), b.to_string())));
    // The program can't be replaced: everything goes back.
    let root = dir.join("app2");
    put(&root, &old);
    std::fs::remove_file(new.join(EXE)).unwrap();
    std::fs::create_dir(new.join(EXE)).unwrap();
    let before = look(&root);
    assert!(update::swap_files(&new, &root, EXE.as_ref()).is_err());
    assert_eq!(std::fs::read_to_string(root.join(EXE)).unwrap(), "old");
    assert_eq!(look(&root).into_iter().filter(|(n, _)| n != "c").collect::<Vec<_>>(), before);
}

fn cut_off(dir: &Path) {
    let aside = dir.join(".gesture-control-old");
    put(dir, &[("a", "new a"), (EXE, "old")]);
    put(&aside, &[("a", "old a"), ("coming", "half of")]);
    update::undo_files(dir, EXE.as_ref()).unwrap();
    assert_eq!(look(dir), [("a".to_string(), "old a".to_string())]);
}

#[cfg(target_os = "macos")]
fn not_ours(dir: &Path) {
    let app = dir.join("Gesture Control.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    let exe = app.join("Contents/MacOS").join(EXE);
    std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    std::fs::write(app.join("Contents/Info.plist"), "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>com.escottalexander.gesture-control</string><key>CFBundleExecutable</key><string>gesture-control</string><key>CFBundleShortVersionString</key><string>0.9.0</string></dict></plist>").unwrap();
    assert!(Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&app).status().unwrap().success());
    // A copy someone built themselves isn't updated from here.
    assert_eq!(Place::of(exe.clone()).unwrap_err(), Stuck::NotOurs);
    let zip = dir.join("x.zip");
    assert!(Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).arg(&app).arg(&zip).status().unwrap().success());
    let place = Place { root: app, exe };
    let e = fetch(dir, &std::fs::read(zip).unwrap(), &place, |_| {}).unwrap_err();
    assert!(e.contains("isn't signed by"), "{e}");
    assert_eq!(Place::of("/private/var/folders/x/AppTranslocation/1/d/Gesture Control.app/Contents/MacOS/gesture-control".into()).unwrap_err(), Stuck::Moved);
}

/// Offers `file` as version 0.9.0 and gets it ready to install.
fn fetch(dir: &Path, file: &[u8], place: &Place, change: impl FnOnce(&mut Shop)) -> Result<update::Ready, String> {
    let (source, shop, port) = serve(Shop { status: 200, file: file.to_vec(), sent: file.len(), ..Default::default() });
    shop.lock().unwrap().releases = listing(port, "0.9.0", file);
    change(&mut shop.lock().unwrap());
    let release = update::check(&source, NOW)?.unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    if shop.lock().unwrap().slow { let c = cancel.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(400)); c.store(true, Ordering::Relaxed) }); }
    let steps = Mutex::new(vec![]);
    let r = update::prepare(&source, &release, place, &dir.join("work"), &cancel, |s| steps.lock().unwrap().push(match s { Step::Downloading(_) => "download", Step::Checking => "check" }));
    if r.is_ok() { assert_eq!(steps.lock().unwrap().last(), Some(&"check")) } else { assert!(!dir.join("work").exists(), "a failure leaves nothing behind") }
    r
}

/// A copy of the app as unpacked from a release, saying it's `version`.
#[allow(dead_code)]
fn app(root: &Path, version: &str) -> Place {
    put(root, &[("version", version), (LIBRARY, "library"), ("hand_landmarker.task", version), ("face_landmarker.task", "face")]);
    std::fs::copy(std::env::current_exe().unwrap(), root.join(EXE)).unwrap();
    // Programs differ between versions; bytes added at the end don't stop one running.
    std::fs::OpenOptions::new().append(true).open(root.join(EXE)).unwrap().write_all(version.as_bytes()).unwrap();
    Place { root: root.into(), exe: root.join(EXE) }
}
#[allow(dead_code)]
fn pack(dir: &Path, version: &str, change: impl FnOnce(&Path)) -> Vec<u8> {
    let name = "Gesture-Control-0.9.0";
    app(&dir.join(name), version);
    change(&dir.join(name));
    let tar = if cfg!(windows) { PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/tar.exe") } else { "tar".into() };
    let out = dir.join(if cfg!(windows) { "x.zip" } else { "x.tar.gz" });
    assert!(Command::new(tar).current_dir(dir).args(["-a", "-cf"]).arg(out.file_name().unwrap()).arg(name).status().unwrap().success());
    std::fs::remove_dir_all(dir.join(name)).unwrap();
    std::fs::read(out).unwrap()
}
#[allow(dead_code)]
fn version_of(place: &Place) -> String { String::from_utf8(Command::new(&place.exe).arg("--version").output().unwrap().stdout).unwrap().trim().into() }

#[cfg(not(target_os = "macos"))]
fn good(dir: &Path) {
    let place = app(&dir.join("app"), "0.8.0");
    put(&place.root, &[("mine.txt", "mine")]);
    assert_eq!(Place::of(place.exe.clone()).unwrap(), place);
    let mut running = run(&place.exe, "--stay");
    let ready = fetch(dir, &pack(dir, "0.9.0", |_| {}), &place, |_| {}).unwrap();
    assert_eq!(version_of(&place), "0.8.0", "nothing changes before installing");
    update::install(&ready, &place, &dir.join("work")).unwrap();
    assert_eq!(version_of(&place), "0.9.0");
    assert!(running.try_wait().unwrap().is_none(), "the old one keeps running");
    let _ = running.kill();
    let _ = running.wait();
    assert_eq!(update::settle(&dir.join("work")), Some(Version(0, 9, 0)));
    assert!(!dir.join("work").exists());
    update::undo_files(&place.root, EXE.as_ref()).unwrap();
    assert_eq!(version_of(&place), "0.9.0");
    assert_eq!(look(&place.root).iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["face_landmarker.task", "hand_landmarker.task", LIBRARY, "mine.txt", "version"]);
}

#[cfg(not(target_os = "macos"))]
fn bad(dir: &Path) {
    let place = app(&dir.join("app"), "0.8.0");
    let before = look(&place.root);
    let file = pack(dir, "0.9.0", |_| {});
    let refused = |file: &[u8], change: fn(&mut Shop), why: &str| {
        let e = fetch(dir, file, &place, change).unwrap_err();
        assert!(e.contains(why), "wanted \"{why}\", got \"{e}\"");
        assert_eq!((look(&place.root), version_of(&place)), (before.clone(), "0.8.0".into()));
    };
    refused(&file, |s| { let middle = s.file.len() / 2; s.file[middle] ^= 1 }, "damaged");
    refused(&file, |s| { s.file.truncate(1000); s.sent = 1000 }, "damaged");
    refused(&file, |s| s.sent /= 2, "connection was lost");
    refused(&file, |s| s.slow = true, "Stopped");
    refused(&file, |s| s.elsewhere = Some("file:///etc/hosts"), "reach GitHub");
    refused(&pack(dir, "0.7.0", |_| {}), |_| {}, "isn't version 0.9.0");
    refused(&pack(dir, "0.9.0", |d| std::fs::remove_file(d.join("version")).unwrap()), |_| {}, "doesn't run");
    refused(&pack(dir, "0.9.0", |d| std::fs::remove_file(d.join(LIBRARY)).unwrap()), |_| {}, "has no");
    refused(b"not an archive", |_| {}, "unpacked");
}

#[cfg(not(target_os = "macos"))]
fn no_write(dir: &Path) {
    let place = app(&dir.join("app"), "0.8.0");
    let lock = |on: bool| {
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&place.root, std::fs::Permissions::from_mode(if on { 0o555 } else { 0o755 })).unwrap(); }
        #[cfg(windows)]
        { let mut c = Command::new("icacls"); c.arg(update_path(&place.root)); if on { c.args(["/deny", "*S-1-1-0:(WD,AD)"]) } else { c.args(["/remove:d", "*S-1-1-0"]) }; assert!(c.status().unwrap().success()) }
    };
    lock(true);
    let found = Place::of(place.exe.clone());
    lock(false);
    assert_eq!(found, Err(Stuck::NoWrite));
    std::fs::remove_file(place.root.join(LIBRARY)).unwrap();
    assert_eq!(Place::of(place.exe.clone()), Err(Stuck::NotOurs));
}
#[cfg(windows)]
fn update_path(p: &Path) -> String { p.to_string_lossy().trim_start_matches(r"\\?\").to_string() }

#[cfg(not(target_os = "macos"))]
fn opens_again(dir: &Path) {
    let place = app(&dir.join("app"), "0.9.0");
    let _ = run(&place.exe, "--reopen").wait();
    let started = place.root.join("started");
    let until = Instant::now() + Duration::from_secs(10);
    while !started.exists() && Instant::now() < until { std::thread::sleep(Duration::from_millis(50)) }
    std::thread::sleep(Duration::from_millis(100));
    let said = std::fs::read_to_string(started).unwrap();
    let parts: Vec<&str> = said.splitn(3, ' ').collect();
    assert!(parts[0] == "0.9.0" && parts[1].parse::<u32>().unwrap() > 500 && parts[2] == "[\"--reopen\"]", "{said}");
}
