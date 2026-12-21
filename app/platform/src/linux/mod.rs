//! Linux: Video4Linux for the camera (through nokhwa), X11 for keys, the mouse and the app in
//! front, .desktop entries for installed apps.
pub mod apps;
pub mod system;
pub(crate) use crate::webcam as capture;

pub const MEDIAPIPE: &str = "libmediapipe.so";
pub const NO_KEYS: &str = "Pressing keys needs an X11 session: Wayland doesn't let one app press keys in another";
