# Gesture Control (Mac app)

The Rust version, with a window for choosing what each gesture does in each app.
Needs macOS 15 or later on Apple silicon. Pictures from the camera are processed on this Mac and never saved.

## Build

    ./bundle.sh        # makes dist/Gesture Control.app

Needs [rustup](https://rustup.rs) and Xcode's command line tools. The first build downloads Rust 1.100.1,
MediaPipe and the hand and face models. Open the app from Finder, then allow Camera and Accessibility when asked.
Don't start it from a Ghostex terminal: Ghostex refuses messages sent as you from inside its own sessions.

## Use

Hold up an open palm to turn gestures on. They stay on until you show an open palm and curl it into a fist.
Turning your head away pauses them.

| Gesture | What it does at first |
|---|---|
| Finger on your chin | Dictates with [Hex](https://hex.kitlangton.com) until you take it away. A fist right there discards it |
| Thumbs up | Sends what you dictated, or presses Return |
| Thumbs down | Undo |
| Both palms | Shows every gesture for the app in front |
| Swipe up or down | Opens Ghostex or Brave |
| Pinch and move | Moves the cursor, then snaps to the nearest button or text box |
| Flick your ring finger while pinching | Click, without letting go. Twice for a double click. The finger can be changed in Tuning |
| Quick pinch | Click. Twice for a double click |
| Both hands pinching | Move together to drag, apart to zoom |

Everything except the cursor and turning on and off can be changed, for all apps or for one app. A shortcut can be
pressed once, repeated, or kept down while you hold the gesture.

**Your gestures** makes new ones by example: one hand, two hands, your face, or a hand near your face, either held
still or as a movement.

**Try it** highlights the matching row without doing anything. **Practice mode** starts on, and holds back sending,
Return, typing and commands. The cursor, clicks and other shortcuts still work, so a click can still press a Send button.

Settings are in `~/Library/Application Support/Gesture Control/config.toml`. Your own gestures are beside it in
`my-gestures.toml`, and test results in `trials.tsv`.

## Code

- `core`: gesture recognition, settings and accuracy tests. No Mac or window code. `cargo test -p gesture-core`
- `mac`: camera, MediaPipe, key presses, the cursor, Hex and Ghostex.
- `ui`: the settings window and floating panel, in GPUI.
