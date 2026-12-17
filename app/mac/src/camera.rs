//! Webcam frames from AVFoundation, and the thread that finds your hands and face in them.
use crate::mediapipe::{FaceLandmarker, Image, Landmarker};
use block2::RcBlock;
use gesture_core::poses::Scene;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject};
use objc2::{AllocAnyThread, DefinedClass, class, define_class, msg_send};
use objc2_foundation::{NSArray, NSObjectProtocol, NSString};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}
#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" { fn CMSampleBufferGetImageBuffer(sample: *const c_void) -> *const c_void; }
#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferLockBaseAddress(b: *const c_void, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(b: *const c_void, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(b: *const c_void) -> *const u8;
    fn CVPixelBufferGetBytesPerRow(b: *const c_void) -> usize;
    fn CVPixelBufferGetWidth(b: *const c_void) -> usize;
    fn CVPixelBufferGetHeight(b: *const c_void) -> usize;
}
unsafe extern "C" { fn dispatch_queue_create(label: *const i8, attr: *const c_void) -> *mut AnyObject; }

struct Frame { rgb: Vec<u8>, width: usize, height: usize, time: Instant }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and the class has no Drop.
        #[unsafe(super(NSObject))]
        #[name = "GestureFrameReceiver"]
        #[ivars = SyncSender<Frame>]
        struct FrameReceiver;

        unsafe impl NSObjectProtocol for FrameReceiver {}

        impl FrameReceiver {
            #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
            fn on_frame(&self, _output: *mut AnyObject, sample: *mut c_void, _connection: *mut AnyObject) {
                if let Some(frame) = unsafe { copy_frame(sample) } {
                    let _ = self.ivars().try_send(frame); // if tracking is behind, drop the frame
                }
            }
        }
    );

unsafe fn copy_frame(sample: *const c_void) -> Option<Frame> {
    unsafe {
        let buffer = CMSampleBufferGetImageBuffer(sample);
        if buffer.is_null() || CVPixelBufferLockBaseAddress(buffer, 1) != 0 { return None }
        let (base, stride) = (CVPixelBufferGetBaseAddress(buffer), CVPixelBufferGetBytesPerRow(buffer));
        let (width, height) = (CVPixelBufferGetWidth(buffer), CVPixelBufferGetHeight(buffer));
        let mut rgb = Vec::with_capacity(width * height * 3);
        if !base.is_null() {
            for y in 0..height {
                let row = std::slice::from_raw_parts(base.add(y * stride), width * 4);
                for p in row.chunks_exact(4) { rgb.extend_from_slice(&[p[2], p[1], p[0]]) }
            }
        }
        CVPixelBufferUnlockBaseAddress(buffer, 1);
        (rgb.len() == width * height * 3 && width > 0).then(|| Frame { rgb, width, height, time: Instant::now() })
    }
}

fn video() -> Retained<NSString> { NSString::from_str("vide") }

fn devices() -> Vec<Retained<AnyObject>> {
    unsafe {
        let list: Option<Retained<NSArray<AnyObject>>> = msg_send![class!(AVCaptureDevice), devicesWithMediaType: &*video()];
        list.map(|l| l.to_vec()).unwrap_or_default()
    }
}
fn device_name(d: &AnyObject) -> String {
    let name: Retained<NSString> = unsafe { msg_send![d, localizedName] };
    name.to_string()
}
pub fn names() -> Vec<String> { devices().iter().map(|d| device_name(d)).collect() }

/// Asks for camera access if needed. `answer` may be called on any thread.
pub fn request_access(answer: impl Fn(bool) + Send + 'static) {
    let block = RcBlock::new(move |ok: Bool| answer(ok.as_bool()));
    unsafe { let _: () = msg_send![class!(AVCaptureDevice), requestAccessForMediaType: &*video(), completionHandler: &*block]; }
}

struct Session { session: Retained<AnyObject>, _receiver: Retained<FrameReceiver>, _queue: Retained<AnyObject> }

impl Session {
    fn start(camera: &str) -> Result<(Session, Receiver<Frame>), String> {
        let all = devices();
        let device = all.iter().find(|d| device_name(d) == camera).cloned().or_else(|| unsafe {
            msg_send![class!(AVCaptureDevice), defaultDeviceWithMediaType: &*video()]
        }).ok_or("No camera found")?;
        let (tx, rx) = sync_channel(1);
        unsafe {
            let mut error: *mut AnyObject = std::ptr::null_mut();
            let input: Option<Retained<AnyObject>> =
                msg_send![class!(AVCaptureDeviceInput), deviceInputWithDevice: &*device, error: &mut error];
            let input = input.ok_or("Couldn't open the camera. Another app may be using it")?;
            let session: Retained<AnyObject> = msg_send![class!(AVCaptureSession), new];
            let preset = NSString::from_str("AVCaptureSessionPreset640x480");
            let ok: bool = msg_send![&*session, canSetSessionPreset: &*preset];
            if ok { let _: () = msg_send![&*session, setSessionPreset: &*preset]; }

            let output: Retained<AnyObject> = msg_send![class!(AVCaptureVideoDataOutput), new];
            let number: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithUnsignedInt: 0x42475241u32]; // BGRA
            let key = NSString::from_str("PixelFormatType");
            let settings: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionaryWithObject: &*number, forKey: &*key];
            let _: () = msg_send![&*output, setVideoSettings: &*settings];
            let _: () = msg_send![&*output, setAlwaysDiscardsLateVideoFrames: true];

            let this = FrameReceiver::alloc().set_ivars(tx);
            let receiver: Retained<FrameReceiver> = msg_send![super(this), init];
            let queue = Retained::from_raw(dispatch_queue_create(c"gesture.camera".as_ptr(), std::ptr::null())).ok_or("No queue")?;
            let _: () = msg_send![&*output, setSampleBufferDelegate: &*receiver, queue: &*queue];

            let can: bool = msg_send![&*session, canAddInput: &*input];
            let can_out: bool = msg_send![&*session, canAddOutput: &*output];
            if !can || !can_out { return Err("The camera can't be used right now".into()) }
            let _: () = msg_send![&*session, addInput: &*input];
            let _: () = msg_send![&*session, addOutput: &*output];
            let _: () = msg_send![&*session, startRunning];
            Ok((Session { session, _receiver: receiver, _queue: queue }, rx))
        }
    }
}
impl Drop for Session { fn drop(&mut self) { unsafe { let _: () = msg_send![&*self.session, stopRunning]; } } }

pub struct Update { pub scene: Scene, pub at: Instant }

/// Stops the camera when dropped.
pub struct Tracker { stop: Arc<AtomicBool> }
impl Drop for Tracker { fn drop(&mut self) { self.stop.store(true, Ordering::Relaxed) } }

pub enum Source { Camera(String), /** For testing: lines of "frames image-path". */ Replay(PathBuf) }

impl Tracker {
    pub fn start(source: Source, resources: PathBuf, send: impl Fn(Result<Update, String>) + Send + 'static) -> Tracker {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            let result = match source {
                Source::Camera(name) => track_camera(&name, &resources, &stopped, &send),
                Source::Replay(list) => replay(&list, &resources, &stopped, &send),
            };
            if let (Err(e), false) = (result, stopped.load(Ordering::Relaxed)) { send(Err(e)) }
        });
        Tracker { stop }
    }
}

/// Finds both hands and your face, remembering the last frame.
struct Finder { hands: Landmarker, face: FaceLandmarker, scene: Scene }
impl Finder {
    fn new(resources: &Path) -> Result<Finder, String> {
        let library = resources.join("libmediapipe.dylib");
        Ok(Finder { hands: Landmarker::new(&library, &resources.join("hand_landmarker.task"))?,
                    face: FaceLandmarker::new(&library, &resources.join("face_landmarker.task"))?, scene: Scene::default() })
    }
    fn look(&mut self, image: &Image, seconds: f64) -> Result<Scene, String> {
        let hands = self.hands.detect(image, seconds)?;
        let face = self.face.detect(image, seconds)?;
        self.scene = self.scene.next(&hands, face, image.aspect);
        Ok(self.scene.clone())
    }
}

fn track_camera(name: &str, resources: &Path, stop: &AtomicBool, send: &dyn Fn(Result<Update, String>)) -> Result<(), String> {
    let mut finder = Finder::new(resources)?;
    let (_session, frames) = Session::start(name)?;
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

fn replay(list: &Path, resources: &Path, stop: &AtomicBool, send: &dyn Fn(Result<Update, String>)) -> Result<(), String> {
    let mut finder = Finder::new(resources)?;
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

