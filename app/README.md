# Gesture Control (Mac app)

The Rust version, with a window for choosing what each gesture does in each app.
Needs macOS 15 or later on Apple silicon. Pictures from the camera are processed on this Mac and never saved.

## Build

    ./bundle.sh        # makes dist/Gesture Control.app

Needs [rustup](https://rustup.rs) and Xcode's command line tools. The first build downloads Rust 1.100.1,
MediaPipe and the hand model. Open the app from Finder, then allow Camera and Accessibility when asked.
Don't start it from a Ghostex terminal: Ghostex refuses messages sent as you from inside its own sessions.

## Use

These gestures are the same in every app: hold an open palm to wake, pinch to start and stop recording
with [Hex](https://hex.kitlangton.com), make a fist to cancel.

Swipes, one to four fingers and thumbs up are yours to set, for all apps or for one app. **Try it**
highlights the matching row without doing anything. **Practice mode** starts on, and holds back
sending, Return, typing and commands until you turn it off.

Settings are in `~/Library/Application Support/Gesture Control/config.toml`, and test results are beside
it in `trials.tsv`.

## Code

- `core`: gesture recognition, settings and accuracy tests. No Mac or window code. `cargo test -p gesture-core`
- `mac`: camera, MediaPipe, key presses, Hex and Ghostex.
- `ui`: the settings window and floating panel, in GPUI.
