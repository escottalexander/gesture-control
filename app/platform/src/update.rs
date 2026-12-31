//! Updating the app: asks GitHub for its releases, downloads the file for this system, proves it's
//! ours and complete, and puts it in place of the running copy. The running copy isn't touched
//! until the new one is unpacked, checked and has started once to say its version.
//!
//! What proves it: on a Mac, Apple's check that the app is signed by the same developer as this
//! copy. On Windows and Linux the files aren't signed, so it's GitHub's own checksum for the file,
//! read over HTTPS: that catches a damaged or swapped download, but not somebody who can publish
//! releases in the repository.
#[cfg(not(target_os = "macos"))]
use crate::sys;
use gesture_core::update::{File, Release, Version, offer, SYSTEM};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const PAGE: &str = "https://github.com/escottalexander/gesture-control/releases/latest";

// ---- where updates come from ----

pub struct Source { list: String, files: String, pub test: bool }
impl Source {
    pub fn github() -> Source {
        Source { list: "https://api.github.com/repos/escottalexander/gesture-control/releases?per_page=30".into(),
                 files: "https://github.com/escottalexander/gesture-control/releases/download".into(), test: false }
    }
    /// For testing: made-up releases served by this computer itself, and nowhere else.
    pub fn local(port: u16) -> Source {
        Source { list: format!("http://127.0.0.1:{port}/releases"), files: format!("http://127.0.0.1:{port}/download"), test: true }
    }
    /// GitHub, or the port on this computer named in GESTURE_CONTROL_UPDATES.
    pub fn find() -> Source {
        std::env::var("GESTURE_CONTROL_UPDATES").ok().and_then(|p| p.parse().ok()).map_or_else(Source::github, Source::local)
    }
    /// curl, as Homebrew uses it: no settings file of the user's, only HTTPS even after a redirect.
    fn curl(&self) -> Command {
        let mut c = tool(if cfg!(target_os = "macos") { "/usr/bin/curl" } else { "curl" });
        let scheme = if self.test { "=http" } else { "=https" };
        c.args(["-q", "-sS", "-L", "--max-redirs", "5", "--proto", scheme, "--proto-redir", scheme, "--connect-timeout", "15"]);
        if self.test { c.args(["--noproxy", "*"]); }
        c
    }
}

/// A command with no window of its own. On Windows, one that comes with it.
fn tool(name: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32");
        let mut c = Command::new(if Path::new(name).is_absolute() { PathBuf::from(name) } else { system.join(format!("{name}.exe")) });
        c.creation_flags(0x0800_0000);
        c
    }
    #[cfg(not(windows))]
    Command::new(name)
}

/// The version to offer, if there is a newer one with a file for this system.
pub fn check(source: &Source, current: Version) -> Result<Option<Release>, String> {
    let mut c = source.curl();
    c.args(["--max-time", "30", "--max-filesize", "8000000", "-H", "Accept: application/vnd.github+json", "-w", "\n%{http_code}", &source.list]);
    let (code, out, _) = crate::actions::run(c, 40).map_err(|_| "Couldn't ask GitHub: this needs curl.")?;
    if code != Some(0) { return Err(curl_says(code).into()) }
    let (body, status) = out.rsplit_once('\n').unwrap_or((&out, ""));
    match status {
        "200" => offer(body, current, SYSTEM, &source.files),
        "403" | "429" => Err("GitHub isn't answering this connection for now. Try again in an hour.".into()),
        s => Err(format!("GitHub couldn't answer (error {s}). Try again later.")),
    }
}
fn curl_says(code: Option<i32>) -> &'static str {
    match code {
        Some(22) => "GitHub didn't have the file. Try again later.",
        Some(23) => "The download couldn't be saved. The disk may be full.",
        Some(63) => "The download is bigger than GitHub said, so it wasn't installed.",
        Some(35 | 51 | 58 | 60 | 77 | 83 | 91) => "The connection couldn't be trusted, so nothing was downloaded.",
        Some(18 | 28 | 55 | 56 | 92) => "The connection was lost. Nothing was changed.",
        _ => "Couldn't reach GitHub. Check the connection and try again.",
    }
}

// ---- this copy ----

/// The app as installed: the bundle on a Mac, the program's folder elsewhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Place { pub root: PathBuf, pub exe: PathBuf }

/// Why this copy can't update itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stuck { Moved, NoWrite, NotOurs }
impl Stuck {
    pub fn text(self) -> &'static str {
        match self {
            Stuck::Moved => "macOS runs a freshly downloaded app from a temporary place. Quit, move Gesture Control to your Applications folder, open it from there and update then.",
            Stuck::NoWrite if cfg!(target_os = "macos") => "This copy is in a folder you can't change, so it can't update itself. Update it the way it was installed, such as with Homebrew, or ask whoever looks after this computer.",
            Stuck::NoWrite => "This copy is in a folder you can't change, so it can't update itself. Download the new version, or ask whoever looks after this computer.",
            Stuck::NotOurs => "This copy was built or packaged by someone else, so it can't update itself. The new version is on the download page.",
        }
    }
}

impl Place {
    pub fn find() -> Result<Place, Stuck> {
        let exe = std::env::current_exe().and_then(|e| e.canonicalize()).map_err(|_| Stuck::NotOurs)?;
        Place::of(plain(exe))
    }
    /// Checks that this is a copy we released, somewhere we may change.
    pub fn of(exe: PathBuf) -> Result<Place, Stuck> {
        if exe.components().any(|c| c.as_os_str() == "AppTranslocation") { return Err(Stuck::Moved) }
        #[cfg(target_os = "macos")]
        let root = exe.ancestors().nth(3).filter(|b| b.extension().is_some_and(|x| x == "app") && signed_by_us(b)).ok_or(Stuck::NotOurs)?.to_path_buf();
        #[cfg(not(target_os = "macos"))]
        let root = exe.parent().filter(|d| d.join(sys::MEDIAPIPE).is_file()).ok_or(Stuck::NotOurs)?.to_path_buf();
        // The bundle is swapped for another in the folder it's in; elsewhere, files change inside the folder.
        let changes = if cfg!(target_os = "macos") { root.parent().unwrap_or(&root) } else { &root };
        if !can_write(changes) || !may_write(&root) { return Err(Stuck::NoWrite) }
        Ok(Place { root, exe })
    }
}
/// Without the `\\?\` that Windows puts in front of a full path, which some programs can't read.
fn plain(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) { Some(s) if s.as_bytes().get(1) == Some(&b':') => s.into(), _ => p }
}
/// Tries it, with a file since that's what an update writes. Answers for permissions, read-only disks and whatever else.
fn can_write(folder: &Path) -> bool {
    let probe = folder.join(format!(".gesture-control-{}", std::process::id()));
    std::fs::File::create_new(&probe).is_ok() && std::fs::remove_file(&probe).is_ok()
}
#[cfg(unix)]
fn may_write(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" { fn access(path: *const std::ffi::c_char, mode: i32) -> i32; }
    std::ffi::CString::new(path.as_os_str().as_bytes()).is_ok_and(|p| unsafe { access(p.as_ptr(), 2) } == 0)
}
#[cfg(not(unix))]
fn may_write(_: &Path) -> bool { true }

// ---- getting the new version ----

pub enum Step { Downloading(f32), Checking }
/// The new version, unpacked and proven.
#[derive(Debug)]
pub struct Ready { app: PathBuf, pub version: Version }

/// Downloads, checks and unpacks a release into `work`, touching nothing else.
pub fn prepare(source: &Source, release: &Release, place: &Place, work: &Path, cancel: &AtomicBool, tell: impl Fn(Step)) -> Result<Ready, String> {
    let (archive, unpacked) = (work.join(&release.file.name), work.join("new"));
    let saved = |e: std::io::Error| format!("The download couldn't be saved: {e}");
    let _ = std::fs::remove_dir_all(work);
    std::fs::create_dir_all(&unpacked).map_err(saved)?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(work, std::fs::Permissions::from_mode(0o700)).map_err(saved)?; }
    let done = (|| {
        download(source, &release.file, &archive, cancel, &tell)?;
        tell(Step::Checking);
        if !is_file(&archive, &release.file).map_err(saved)? {
            return Err("The download is damaged or isn't the file GitHub lists, so it wasn't installed.".to_string());
        }
        let app = unpack(&archive, &unpacked)?;
        let _ = std::fs::remove_file(&archive);
        prove(&app, release.version, place)?;
        if cancel.load(Ordering::Relaxed) { return Err("Stopped.".into()) }
        Ok(Ready { app, version: release.version })
    })();
    if done.is_err() { let _ = std::fs::remove_dir_all(work); }
    done
}

fn download(source: &Source, file: &File, to: &Path, cancel: &AtomicBool, tell: &impl Fn(Step)) -> Result<(), String> {
    // Gives up after half a minute of nearly nothing arriving, however long the whole takes.
    let mut curl = source.curl().args(["-f", "--speed-limit", "1000", "--speed-time", "30", "--max-filesize", &file.size.to_string(), "-o"]).arg(to).arg(&file.url)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_| "Couldn't download: this needs curl.")?;
    loop {
        tell(Step::Downloading(std::fs::metadata(to).map_or(0.0, |m| m.len() as f32 / file.size as f32).min(1.0)));
        match curl.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(s)) => return Err(curl_says(s.code()).into()),
            Ok(None) if cancel.load(Ordering::Relaxed) => { let _ = curl.kill(); let _ = curl.wait(); return Err("Stopped.".into()) }
            Ok(None) => std::thread::sleep(Duration::from_millis(150)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn is_file(path: &Path, file: &File) -> std::io::Result<bool> {
    if std::fs::metadata(path)?.len() != file.size { return Ok(false) }
    let mut hash = Sha256::new();
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0; 1 << 16];
    loop {
        let n = std::io::Read::read(&mut f, &mut buf)?;
        if n == 0 { break }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>() == file.sha256)
}

/// Unpacks into an empty folder and gives back the one app or folder that was inside.
fn unpack(archive: &Path, into: &Path) -> Result<PathBuf, String> {
    let mut c = if cfg!(target_os = "macos") { let mut c = tool("/usr/bin/ditto"); c.args(["-x", "-k"]).arg(archive).arg(into); c }
        else { let mut c = tool("tar"); c.arg("-xf").arg(archive).arg("-C").arg(into); c };
    let bad = "The download couldn't be unpacked, so it wasn't installed.";
    if !c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) { return Err(bad.into()) }
    let inside: Vec<_> = std::fs::read_dir(into).map_err(|_| bad)?.flatten().collect();
    match &inside[..] {
        [one] if one.file_type().is_ok_and(|t| t.is_dir()) => Ok(one.path()),
        _ => Err(bad.into()),
    }
}

/// Refuses anything that isn't the version promised, made by us, and able to run here.
fn prove(app: &Path, version: Version, place: &Place) -> Result<(), String> {
    let exe = app.join(place.exe.strip_prefix(&place.root).map_err(|e| e.to_string())?);
    #[cfg(target_os = "macos")]
    {
        if !signed_by_us(app) { return Err("The download isn't signed by Gesture Control's developer, so it wasn't installed.".into()) }
        // Releases aren't notarized so far. Once they are, one that isn't would be a step back.
        if satisfies(&place.root, "notarized") && !satisfies(app, "notarized") {
            return Err("Apple hasn't checked the download the way it checked this copy, so it wasn't installed.".into());
        }
        let info = |key: &str| said(tool("/usr/bin/plutil").args(["-extract", key, "raw", "-o", "-"]).arg(app.join("Contents/Info.plist")));
        if info("CFBundleShortVersionString") != Some(version.to_string()) { return Err(wrong(version)) }
        let numbers = |s: Option<String>| s.map(|s| s.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>());
        let (needs, has) = (info("LSMinimumSystemVersion"), said(tool("/usr/bin/sw_vers").arg("-productVersion")));
        if numbers(needs.clone()) > numbers(has) { return Err(format!("Version {version} needs macOS {} or later.", needs.unwrap_or_default())) }
    }
    #[cfg(not(target_os = "macos"))]
    for f in [sys::MEDIAPIPE, "hand_landmarker.task", "face_landmarker.task"] {
        if !app.join(f).is_file() { return Err(format!("The download has no {f}, so it wasn't installed.")) }
    }
    // Starting it catches a computer it can't run on, while the old version is still in place.
    match said(tool(&exe.to_string_lossy()).arg("--version")) {
        Some(v) if v == version.to_string() => Ok(()),
        Some(_) => Err(wrong(version)),
        None => Err(format!("Version {version} doesn't run on this computer, so it wasn't installed.")),
    }
}
fn wrong(version: Version) -> String { format!("The download isn't version {version} as promised, so it wasn't installed.") }
/// What a quick command prints, if it works.
fn said(c: &mut Command) -> Option<String> {
    let mut quick = tool(&c.get_program().to_string_lossy());
    quick.args(c.get_args());
    match crate::actions::run(quick, 20) { Ok((Some(0), out, _)) => Some(out.trim().to_string()), _ => None }
}

/// Signed with Apple's help by the developer of the released app, and unchanged since.
#[cfg(target_os = "macos")]
fn signed_by_us(app: &Path) -> bool {
    satisfies(app, "identifier \"com.escottalexander.gesture-control\" and anchor apple generic and certificate leaf[subject.OU] = \"6VLDXZ4A6S\"")
}
#[cfg(target_os = "macos")]
fn satisfies(app: &Path, requirement: &str) -> bool {
    tool("/usr/bin/codesign").args(["--verify", "--deep", "--strict", &format!("-R={requirement}")]).arg(app)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

// ---- putting it in place ----

/// Swaps the new version in for this copy, which keeps running until it quits. On an error, this
/// copy is as it was.
pub fn install(ready: &Ready, place: &Place, work: &Path) -> Result<(), String> {
    let mark = work.join("installed");
    std::fs::write(&mark, ready.version.to_string()).map_err(|e| format!("The update couldn't be installed: {e}"))?;
    #[cfg(target_os = "macos")]
    let done = swap_apps(&ready.app, &place.root);
    #[cfg(not(target_os = "macos"))]
    let done = swap_files(&ready.app, &place.root, place.exe.file_name().unwrap_or_default().as_ref());
    done.map_err(|e| {
        let _ = std::fs::remove_dir_all(work);
        if e.kind() != std::io::ErrorKind::PermissionDenied { return format!("The update couldn't be installed: {e}. Nothing was changed.") }
        if cfg!(target_os = "macos") { "macOS didn't let Gesture Control replace itself, so nothing was changed. Allow it under Privacy & Security › App Management, or update it the way it was installed.".into() }
        else { "The system didn't let Gesture Control replace its files, so nothing was changed.".into() }
    })
}

/// Trades the two bundles' places in one step, so there's an app there at every moment.
#[cfg(target_os = "macos")]
fn swap_apps(new: &Path, old: &Path) -> std::io::Result<()> {
    let failed = |e: std::io::Error, what: &str| std::io::Error::new(e.kind(), format!("{what} ({e})"));
    match exchange(new, old) {
        Ok(()) => {}
        // Another disk, or one that can't trade places: copy it next to the app first.
        Err(e) if matches!(e.raw_os_error(), Some(18 | 22 | 45)) => {
            let near = beside(old);
            let _ = std::fs::remove_dir_all(&near);
            std::fs::create_dir(&near)?;
            let (copy, aside) = (near.join("new.app"), near.join("old.app"));
            let done = (|| {
                if !tool("/usr/bin/ditto").arg(new).arg(&copy).status()?.success() || !signed_by_us(&copy) { return Err(std::io::Error::other("the copy failed")) }
                if exchange(&copy, old).is_ok() { return Ok(()) }
                std::fs::rename(old, &aside)?;
                std::fs::rename(&copy, old).inspect_err(|_| { let _ = std::fs::rename(&aside, old); })
            })();
            if done.is_err() { let _ = std::fs::remove_dir_all(&near); }
            done?;
        }
        Err(e) => return Err(failed(e, "the app couldn't be replaced")),
    }
    Ok(())
}
#[cfg(target_os = "macos")]
fn beside(app: &Path) -> PathBuf { app.with_file_name(".Gesture Control update") }
#[cfg(target_os = "macos")]
fn exchange(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" { fn renamex_np(from: *const std::ffi::c_char, to: *const std::ffi::c_char, flags: u32) -> i32; }
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let (a, b) = (c(a)?, c(b)?);
    if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 2) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) } // 2 trades places
}

/// Where the files being replaced wait until the new version has started, and the mark in there
/// that says the update finished.
const ASIDE: &str = ".gesture-control-old";
const DONE: &str = "finished";

/// Replaces the files that differ, the program itself last. Files of the person's own in the
/// folder stay. Windows lets a running program be moved aside but not replaced, hence the detour.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn swap_files(new: &Path, root: &Path, exe: &Path) -> std::io::Result<()> {
    let aside = root.join(ASIDE);
    undo_files(root, exe)?;
    let mut names: Vec<PathBuf> = std::fs::read_dir(new)?.map(|e| e.map(|e| PathBuf::from(e.file_name()))).collect::<Result<_, _>>()?;
    names.retain(|n| {
        let mine = root.join(n);
        // The menu entry may have been changed to say where the program is.
        !(mine.exists() && (n.extension().is_some_and(|x| x == "desktop") || same(&mine, &new.join(n))))
    });
    names.sort_by_key(|n| n == exe);
    std::fs::create_dir_all(&aside)?;
    let done = names.iter().try_for_each(|n| {
        let (from, to, coming) = (new.join(n), root.join(n), aside.join("coming"));
        std::fs::copy(&from, &coming)?; // the slow part, and it may be another disk
        if to.exists() { std::fs::rename(&to, aside.join(n))?; }
        std::fs::rename(&coming, &to).inspect_err(|_| { let _ = std::fs::rename(aside.join(n), &to); })
    });
    match done {
        Ok(()) => { let _ = std::fs::write(aside.join(DONE), ""); }
        Err(_) => undo_files(root, exe)?,
    }
    done
}
/// Puts back what an update that didn't finish had moved aside, and clears up after one that did.
pub fn undo_files(root: &Path, exe: &Path) -> std::io::Result<()> {
    let aside = root.join(ASIDE);
    if !aside.is_dir() { return Ok(()) }
    let finished = aside.join(DONE).exists() || aside.join(exe).exists();
    for e in std::fs::read_dir(&aside)?.flatten().filter(|e| e.file_name() != DONE) {
        if finished || e.file_name() == "coming" { std::fs::remove_file(e.path())?; } else { std::fs::rename(e.path(), root.join(e.file_name()))?; }
    }
    // The mark goes last, so files still in use then are cleared up another time, not put back.
    std::fs::remove_dir_all(&aside)
}
fn same(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let open = |p| std::fs::File::open(p).map(std::io::BufReader::new);
    let (Ok(la), Ok(lb), Ok(a), Ok(b)) = (std::fs::metadata(a), std::fs::metadata(b), open(a), open(b)) else { return false };
    la.len() == lb.len() && a.bytes().zip(b.bytes()).all(|(x, y)| matches!((x, y), (Ok(x), Ok(y)) if x == y))
}

/// When the app starts: clears up after an update, finished or not. Gives the version an update
/// had just put in place, if this is the first start since.
pub fn settle(work: &Path) -> Option<Version> {
    let installed = std::fs::read_to_string(work.join("installed")).ok().and_then(|v| Version::parse(&v));
    let _ = std::fs::remove_dir_all(work);
    let exe = std::env::current_exe().and_then(|e| e.canonicalize()).ok()?;
    #[cfg(target_os = "macos")]
    if let Some(app) = exe.ancestors().nth(3) { let _ = std::fs::remove_dir_all(beside(app)); }
    #[cfg(not(target_os = "macos"))]
    if let (Some(root), Some(name)) = (exe.parent(), exe.file_name()) { let _ = undo_files(root, name.as_ref()); }
    installed
}

// ---- starting again ----

/// Starts the app at `place` once this one has quit, the way this one was started.
pub fn reopen(place: &Place) -> std::io::Result<()> {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == "--after") { args.drain(i..(i + 2).min(args.len())); }
    let me = std::process::id().to_string();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::process::CommandExt;
        // Through `open`, so the new copy stands on its own and macOS ties its permissions to it.
        let mut c = Command::new("/bin/sh");
        c.args(["-c", "n=0; while kill -0 \"$1\" 2>/dev/null && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done; shift; open \"$@\" || { sleep 2; open \"$@\"; }", "sh", &me]);
        for (k, v) in std::env::vars().filter(|(k, _)| k.starts_with("GESTURE_CONTROL_")) { c.arg("--env").arg(format!("{k}={v}")); }
        c.arg(&place.root);
        if !args.is_empty() { c.arg("--args").args(args); }
        c.process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut c = Command::new(&place.exe);
        c.args(["--after", &me]).args(args).current_dir(&place.root);
        #[cfg(unix)]
        { use std::os::unix::process::CommandExt; c.process_group(0); }
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ())
    }
}

/// With `--after <process>` among the arguments, waits for that process to end first.
pub fn wait_for_old() {
    let mut args = std::env::args().skip_while(|a| a != "--after").skip(1);
    let Some(pid) = args.next().and_then(|p| p.parse::<u32>().ok()) else { return };
    let until = Instant::now() + Duration::from_secs(30);
    while running(pid) && Instant::now() < until { std::thread::sleep(Duration::from_millis(100)) }
}
#[cfg(windows)]
fn running(pid: u32) -> bool {
    use windows_sys::Win32::{Foundation::{CloseHandle, WAIT_TIMEOUT}, System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE}};
    unsafe {
        let p = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if p.is_null() { return false }
        let on = WaitForSingleObject(p, 0) == WAIT_TIMEOUT;
        CloseHandle(p);
        on
    }
}
#[cfg(target_os = "linux")]
fn running(pid: u32) -> bool { Path::new("/proc").join(pid.to_string()).exists() }
#[cfg(target_os = "macos")]
fn running(_: u32) -> bool { false }
