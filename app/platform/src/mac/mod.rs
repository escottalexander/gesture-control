//! macOS: AVFoundation for the camera, Core Graphics events for input, Accessibility for menus.
pub mod apps;
pub mod capture;
pub mod system;

pub const MEDIAPIPE: &str = "libmediapipe.dylib";
pub const NO_KEYS: &str = "Needs Accessibility access. Click Allow in the Gesture Control window";
