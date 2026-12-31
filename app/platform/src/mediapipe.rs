//! MediaPipe's hand and face landmarkers through its C interface, loaded at runtime.
//! Struct layouts follow mediapipe 1.4.0; the library ships with the app so the two always match.
use gesture_core::poses::{Face, Landmark as Mark, Point};
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_float, c_int, c_void};
use std::{path::Path, ptr};

#[repr(C)]
struct BaseOptions {
    model_buffer: *const c_char, model_buffer_len: u32, model_path: *const c_char, file_descriptor: c_int,
    delegate: c_int, host_environment: c_int, host_system: c_int, host_version: *const c_char,
    ca_bundle_path: *const c_char, app_id: *const c_char, app_version: *const c_char, npu_dir: *const c_char,
    cpu_threads: c_int, cpu_xnnpack: bool, gpu_kernel_path: *const c_char, gpu_model_dir: *const c_char,
    gpu_token: *const c_char, gpu_backend: c_int, litert_runtime: usize, litert_gpu: usize, litert_context: *mut c_void,
}
#[repr(C)]
struct Options {
    base: BaseOptions, running_mode: c_int, num_hands: c_int, min_detection: c_float, min_presence: c_float,
    min_tracking: c_float, callback: Option<unsafe extern "C" fn()>, callback_data: *mut c_void,
}
#[repr(C)]
struct Landmark { x: f32, y: f32, z: f32, has_visibility: bool, visibility: f32, has_presence: bool, presence: f32, name: *const c_char }
#[repr(C)]
struct Landmarks { items: *const Landmark, count: u32 }
#[repr(C)]
struct HandResult {
    handedness: *const c_void, handedness_count: u32, hands: *const Landmarks, hands_count: u32,
    world: *const c_void, world_count: u32,
}

#[repr(C)]
struct FaceOptions {
    base: BaseOptions, running_mode: c_int, num_faces: c_int, min_detection: c_float, min_presence: c_float,
    min_tracking: c_float, expressions: bool, matrixes: bool, callback: Option<unsafe extern "C" fn()>, callback_data: *mut c_void,
}
#[repr(C)]
struct Category { index: c_int, score: f32, name: *const c_char, display_name: *const c_char }
#[repr(C)]
struct Categories { items: *const Category, count: u32 }
#[repr(C)]
struct FaceResult {
    faces: *const Landmarks, faces_count: u32, expressions: *const Categories, expressions_count: u32,
    matrixes: *const c_void, matrixes_count: u32,
}

type Handle = *mut c_void;
type Err = *mut c_char;
type Create = unsafe extern "C" fn(*const Options, *mut Handle, *mut Err) -> c_int;
type Detect = unsafe extern "C" fn(Handle, Handle, *const c_void, i64, *mut HandResult, *mut Err) -> c_int;
type CloseResult = unsafe extern "C" fn(*mut HandResult);
type FaceCreate = unsafe extern "C" fn(*const FaceOptions, *mut Handle, *mut Err) -> c_int;
type FaceDetect = unsafe extern "C" fn(Handle, Handle, *const c_void, i64, *mut FaceResult, *mut Err) -> c_int;
type FaceCloseResult = unsafe extern "C" fn(*mut FaceResult);
type Close = unsafe extern "C" fn(Handle, *mut Err) -> c_int;
type ImageFromBytes = unsafe extern "C" fn(c_int, c_int, c_int, *const u8, c_int, *mut Handle, *mut Err) -> c_int;
type ImageFromFile = unsafe extern "C" fn(*const c_char, *mut Handle, *mut Err) -> c_int;
type ImageSize = unsafe extern "C" fn(Handle) -> c_int;
type ImageFree = unsafe extern "C" fn(Handle);
type ErrorFree = unsafe extern "C" fn(Err);

pub struct Landmarker {
    handle: Handle, detect: Detect, close_result: CloseResult, close: Close, from_bytes: ImageFromBytes,
    from_file: ImageFromFile, width: ImageSize, height: ImageSize, image_free: ImageFree, error_free: ErrorFree,
    last_ms: i64, _lib: Library,
}

pub struct Image<'a> { handle: Handle, free: ImageFree, pub aspect: f32, _pixels: std::marker::PhantomData<&'a [u8]> }
impl Drop for Image<'_> { fn drop(&mut self) { unsafe { (self.free)(self.handle) } } }

fn check(status: c_int, err: Err, free: ErrorFree) -> Result<(), String> {
    let text = if err.is_null() { String::new() } else {
        let t = unsafe { CStr::from_ptr(err) }.to_string_lossy().into_owned();
        unsafe { free(err) };
        t
    };
    if status == 0 { Ok(()) } else { Err(format!("MediaPipe error {status}: {text}")) }
}

fn base_options(model: &CStr) -> BaseOptions {
    // SAFETY: every field is a number, a bool or a pointer that may be null.
    let mut base: BaseOptions = unsafe { std::mem::zeroed() };
    base.model_path = model.as_ptr();
    base.file_descriptor = -1;
    base.delegate = 1; // CPU
    base.host_system = 2; // Mac
    base
}

impl Landmarker {
    pub fn new(library: &Path, model: &Path) -> Result<Landmarker, String> {
        let show = |e: libloading::Error| format!("Couldn't load MediaPipe: {e}");
        let path = CString::new(model.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        unsafe {
            let lib = Library::new(library).map_err(show)?;
            macro_rules! sym { ($name:literal, $t:ty) => { *lib.get::<$t>($name).map_err(show)? } }
            let create = sym!(b"MpHandLandmarkerCreate", Create);
            let error_free = sym!(b"MpErrorFree", ErrorFree);
            let mut me = Landmarker {
                handle: ptr::null_mut(), detect: sym!(b"MpHandLandmarkerDetectForVideo", Detect),
                close_result: sym!(b"MpHandLandmarkerCloseResult", CloseResult), close: sym!(b"MpHandLandmarkerClose", Close),
                from_bytes: sym!(b"MpImageCreateFromUint8Data", ImageFromBytes), from_file: sym!(b"MpImageCreateFromFile", ImageFromFile),
                width: sym!(b"MpImageGetWidth", ImageSize), height: sym!(b"MpImageGetHeight", ImageSize),
                image_free: sym!(b"MpImageFree", ImageFree), error_free, last_ms: -1, _lib: lib,
            };
            let mut options: Options = std::mem::zeroed();
            options.base = base_options(&path);
            options.running_mode = 2; // video: uses tracking between frames
            options.num_hands = 2;
            // Keeping hold of a hand is looser than finding one, so a hand crossing your face, skin
            // on skin, isn't dropped; and finding it again there is MediaPipe's usual 0.5.
            (options.min_detection, options.min_presence, options.min_tracking) = (0.5, 0.3, 0.3);
            let mut err = ptr::null_mut();
            let status = create(&options, &mut me.handle, &mut err);
            check(status, err, error_free)?;
            Ok(me)
        }
    }

    fn image<'a>(&self, make: impl FnOnce(*mut Handle, *mut Err) -> c_int) -> Result<Image<'a>, String> {
        let (mut handle, mut err) = (ptr::null_mut(), ptr::null_mut());
        check(make(&mut handle, &mut err), err, self.error_free)?;
        let (w, h) = unsafe { ((self.width)(handle), (self.height)(handle)) };
        Ok(Image { handle, free: self.image_free, aspect: w as f32 / h.max(1) as f32, _pixels: Default::default() })
    }
    pub fn rgb_image<'a>(&self, rgb: &'a [u8], width: usize, height: usize) -> Result<Image<'a>, String> {
        assert_eq!(rgb.len(), width * height * 3);
        self.image(|h, e| unsafe { (self.from_bytes)(1, width as _, height as _, rgb.as_ptr(), rgb.len() as _, h, e) })
    }
    pub fn file_image(&self, path: &Path) -> Result<Image<'static>, String> {
        let p = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        self.image(|h, e| unsafe { (self.from_file)(p.as_ptr(), h, e) })
    }

    /// Landmarks for each hand, as fractions of the image's width and height; depth as a fraction of the width.
    pub fn detect(&mut self, image: &Image, seconds: f64) -> Result<Vec<[Mark; 21]>, String> {
        self.last_ms = (self.last_ms + 1).max((seconds * 1000.0) as i64); // must always increase
        unsafe {
            let mut result: HandResult = std::mem::zeroed();
            let mut err = ptr::null_mut();
            let status = (self.detect)(self.handle, image.handle, ptr::null(), self.last_ms, &mut result, &mut err);
            check(status, err, self.error_free)?;
            let mut hands = vec![];
            for i in 0..result.hands_count as usize {
                let l = &*result.hands.add(i);
                if l.count == 21 { hands.push(std::array::from_fn(|k| { let p = &*l.items.add(k); (p.x, p.y, p.z) })) }
            }
            (self.close_result)(&mut result);
            Ok(hands)
        }
    }
}

impl Drop for Landmarker {
    fn drop(&mut self) {
        if self.handle.is_null() { return }
        let mut err = ptr::null_mut();
        unsafe { let s = (self.close)(self.handle, &mut err); let _ = check(s, err, self.error_free); }
    }
}

pub struct FaceLandmarker {
    handle: Handle, detect: FaceDetect, close_result: FaceCloseResult, close: Close, error_free: ErrorFree, last_ms: i64, _lib: Library,
}

impl FaceLandmarker {
    pub fn new(library: &Path, model: &Path) -> Result<FaceLandmarker, String> {
        let show = |e: libloading::Error| format!("Couldn't load MediaPipe: {e}");
        let path = CString::new(model.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        unsafe {
            let lib = Library::new(library).map_err(show)?;
            macro_rules! sym { ($name:literal, $t:ty) => { *lib.get::<$t>($name).map_err(show)? } }
            let create = sym!(b"MpFaceLandmarkerCreate", FaceCreate);
            let error_free = sym!(b"MpErrorFree", ErrorFree);
            let mut me = FaceLandmarker {
                handle: ptr::null_mut(), detect: sym!(b"MpFaceLandmarkerDetectForVideo", FaceDetect),
                close_result: sym!(b"MpFaceLandmarkerCloseResult", FaceCloseResult), close: sym!(b"MpFaceLandmarkerClose", Close),
                error_free, last_ms: -1, _lib: lib,
            };
            let mut options: FaceOptions = std::mem::zeroed();
            options.base = base_options(&path);
            options.running_mode = 2;
            options.num_faces = 1;
            (options.min_detection, options.min_presence, options.min_tracking) = (0.5, 0.5, 0.5);
            options.expressions = true;
            let mut err = ptr::null_mut();
            let status = create(&options, &mut me.handle, &mut err);
            check(status, err, error_free)?;
            Ok(me)
        }
    }

    pub fn detect(&mut self, image: &Image, seconds: f64) -> Result<Option<Face>, String> {
        self.last_ms = (self.last_ms + 1).max((seconds * 1000.0) as i64);
        unsafe {
            let mut result: FaceResult = std::mem::zeroed();
            let mut err = ptr::null_mut();
            let status = (self.detect)(self.handle, image.handle, ptr::null(), self.last_ms, &mut result, &mut err);
            check(status, err, self.error_free)?;
            let mut face = None;
            if result.faces_count > 0 {
                let l = &*result.faces;
                let points: Vec<Point> = (0..l.count as usize).map(|k| { let p = &*l.items.add(k); (p.x, p.y) }).collect();
                let scores = if result.expressions_count > 0 {
                    let c = &*result.expressions;
                    (0..c.count as usize).map(|k| (*c.items.add(k)).score).collect()
                } else { vec![] };
                face = Face::new(&points, scores, image.aspect);
            }
            (self.close_result)(&mut result);
            Ok(face)
        }
    }
}

impl Drop for FaceLandmarker {
    fn drop(&mut self) {
        if self.handle.is_null() { return }
        let mut err = ptr::null_mut();
        unsafe { let s = (self.close)(self.handle, &mut err); let _ = check(s, err, self.error_free); }
    }
}
