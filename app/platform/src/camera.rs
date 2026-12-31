//! The camera thread: frames from the system's camera, and MediaPipe finding your hands and face in them.
use crate::mediapipe::{FaceLandmarker, Image, Landmarker};
use crate::sys;
use gesture_core::capture;
use gesture_core::poses::{Limits, Scene};
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

/// One picture from the camera, as RGB bytes.
pub(crate) struct Frame { pub rgb: Vec<u8>, pub width: usize, pub height: usize, pub time: Instant }

/// The cameras, by name.
pub fn names() -> Vec<String> { sys::capture::names() }
/// Asks for camera access if the system needs that. `answer` may be called on any thread.
pub fn request_access(answer: impl Fn(bool) + Send + 'static) { sys::capture::request_access(answer) }
/// Whether access has been given, without asking for it.
pub fn allowed() -> bool { sys::capture::allowed() }

pub struct Update { pub scene: Scene, pub at: Instant }

/// Stops the camera when dropped.
pub struct Tracker { stop: Arc<AtomicBool>, limits: Arc<Mutex<Limits>> }
impl Drop for Tracker { fn drop(&mut self) { self.stop.store(true, Ordering::Relaxed) } }

pub enum Source { Camera(String), /** For testing: lines of "frames image-path", or a .jsonl of tracked points as saved samples have. */ Replay(PathBuf) }

impl Tracker {
    /// How to tell this person's hand shapes apart, from the next frame on.
    pub fn set_limits(&self, limits: Limits) { if let Ok(mut l) = self.limits.lock() { *l = limits } }
    pub fn start(source: Source, resources: PathBuf, send: impl Fn(Result<Update, String>) + Send + 'static) -> Tracker {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let limits = Arc::new(Mutex::new(Limits::default()));
        let shared = limits.clone();
        std::thread::spawn(move || {
            let result = match source {
                Source::Camera(name) => track_camera(&name, &resources, &shared, &stopped, &send),
                Source::Replay(list) if list.extension().is_some_and(|e| e == "jsonl") => replay_points(&list, &shared, &stopped, &send),
                Source::Replay(list) => replay(&list, &resources, &shared, &stopped, &send),
            };
            if let (Err(e), false) = (result, stopped.load(Ordering::Relaxed)) { send(Err(e)) }
        });
        Tracker { stop, limits }
    }
}

/// Finds both hands and your face, remembering the last frame.
struct Finder { hands: Landmarker, face: FaceLandmarker, scene: Scene, limits: Arc<Mutex<Limits>> }
impl Finder {
    fn new(resources: &Path, limits: &Arc<Mutex<Limits>>) -> Result<Finder, String> {
        let library = resources.join(sys::MEDIAPIPE);
        Ok(Finder { hands: Landmarker::new(&library, &resources.join("hand_landmarker.task"))?,
                    face: FaceLandmarker::new(&library, &resources.join("face_landmarker.task"))?, scene: Scene::default(), limits: limits.clone() })
    }
    fn look(&mut self, image: &Image, seconds: f64) -> Result<Scene, String> {
        let hands = self.hands.detect(image, seconds)?;
        let face = self.face.detect(image, seconds)?;
        if let Ok(l) = self.limits.lock() { self.scene.limits = *l }
        self.scene = self.scene.next(&hands, face, image.aspect);
        Ok(self.scene.clone())
    }
}

fn track_camera(name: &str, resources: &Path, limits: &Arc<Mutex<Limits>>, stop: &AtomicBool, send: &dyn Fn(Result<Update, String>)) -> Result<(), String> {
    let mut finder = Finder::new(resources, limits)?;
    let (_session, frames) = sys::capture::open(name)?;
    let (start, mut silent) = (Instant::now(), 0);
    while !stop.load(Ordering::Relaxed) {
        let f = match frames.recv_timeout(Duration::from_millis(500)) {
            Ok(f) => f,
            Err(RecvTimeoutError::Timeout) if silent < 20 => { silent += 1; continue }
            Err(_) => return Err("The camera stopped sending pictures".into()),
        };
        silent = 0;
        let image = finder.hands.rgb_image(&f.rgb, f.width, f.height)?;
        let scene = finder.look(&image, (f.time - start).as_secs_f64())?;
        send(Ok(Update { scene, at: f.time }));
    }
    Ok(())
}

/// Plays tracked points at the speed they were recorded.
fn replay_points(list: &Path, limits: &Mutex<Limits>, stop: &AtomicBool, send: &dyn Fn(Result<Update, String>)) -> Result<(), String> {
    let (start, mut scene) = (Instant::now(), Scene::default());
    for f in std::fs::read_to_string(list).map_err(|e| e.to_string())?.lines().filter_map(capture::Frame::parse) {
        let at = start + Duration::from_secs_f64(f.t.max(0.0));
        std::thread::sleep(at.saturating_duration_since(Instant::now()));
        if stop.load(Ordering::Relaxed) { return Ok(()) }
        if let Ok(l) = limits.lock() { scene.limits = *l }
        scene = scene.next(&f.raw_hands(), f.face(), f.aspect);
        send(Ok(Update { scene: scene.clone(), at }));
    }
    Err("The replay finished".into())
}

fn replay(list: &Path, resources: &Path, limits: &Arc<Mutex<Limits>>, stop: &AtomicBool, send: &dyn Fn(Result<Update, String>)) -> Result<(), String> {
    let mut finder = Finder::new(resources, limits)?;
    let start = Instant::now();
    for line in std::fs::read_to_string(list).map_err(|e| e.to_string())?.lines() {
        let (count, path) = line.split_once(' ').ok_or("Replay lines look like: 30 photo.jpg")?;
        let image = finder.hands.file_image(Path::new(path))?;
        for _ in 0..count.parse::<usize>().map_err(|e| e.to_string())? {
            if stop.load(Ordering::Relaxed) { return Ok(()) }
            let at = Instant::now();
            let scene = finder.look(&image, (at - start).as_secs_f64())?;
            send(Ok(Update { scene, at }));
            std::thread::sleep(Duration::from_millis(33).saturating_sub(at.elapsed()));
        }
    }
    Err("The replay finished".into())
}

