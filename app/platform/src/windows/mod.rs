//! Windows: Media Foundation for the camera (through nokhwa), SendInput for keys and the mouse,
//! the Start menu for installed apps.
pub mod apps;
pub mod system;
pub(crate) use crate::webcam as capture;

pub const MEDIAPIPE: &str = "libmediapipe.dll";
pub const NO_KEYS: &str = "Windows didn't let Gesture Control press keys";

/// A string as Windows wants it: UTF-16 ending in a zero.
pub(crate) fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
