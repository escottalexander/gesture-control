//! Everything that touches the operating system: the camera, hand tracking, key presses, the
//! cursor, sounds and other apps. The rest of the app only uses `actions`, `apps` and `camera`.
//!
//! Most of it is shared: MediaPipe (`mediapipe`), the tracking thread (`camera`), and carrying out
//! effects and dictation (`actions`). Each system adds a `sys` module with:
//!
//! - `system`: permissions, key presses (`press`), typing, the cursor, clicks, scrolling, sounds,
//!   the app in front and the running apps, opening apps, links and files, the shell, and where
//!   settings and resources live.
//! - `apps`: the installed apps, and the shortcuts in a running app's menus.
//! - `capture`: the cameras, and a session that sends RGB frames.
//! - `MEDIAPIPE`, the file name of MediaPipe's library, and `NO_KEYS`, what to say when the app
//!   isn't allowed to press keys.
pub mod actions;
pub mod apps;
pub mod camera;
mod mediapipe;
pub mod update;

#[cfg(target_os = "macos")]
#[path = "mac/mod.rs"]
mod sys;
#[cfg(target_os = "windows")]
#[path = "windows/mod.rs"]
mod sys;
#[cfg(target_os = "linux")]
#[path = "linux/mod.rs"]
mod sys;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod webcam;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
compile_error!("Gesture Control runs on macOS, Windows and Linux. See platform/src/lib.rs for what another system needs.");
