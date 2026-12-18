# Gesture Control (Mac app)

The Rust version, with a window for choosing what each gesture does in each app.
Needs macOS 15 or later on Apple silicon. Pictures from the camera are processed on this Mac and never saved.

## Build

    ./bundle.sh        # makes dist/Gesture Control.app

Needs [rustup](https://rustup.rs) and Xcode's command line tools. The first build downloads Rust 1.100.1,
MediaPipe and the hand and face models. Open the app from Finder, then allow Camera and Accessibility when asked.

## Use

**Tutorial** (under Setup) walks through each basic gesture: it shows how, waits until it sees you do it, and lets you change what each one does as you go.

Raise your hand, fingers up with the thumb out or alongside, to turn gestures on. They stay on until you raise your hand and curl it into a fist.
Turning your head away pauses them.

| Gesture | What it does at first |
|---|---|
| Finger on your chin | Dictates until you take it away, and pastes into the text box you're in. A fist right there discards it. Uses [Hex](https://hex.kitlangton.com) by default; **Settings → Dictation** can instead press any dictation app's shortcut (held or tapped) or run your own commands |
| Thumbs up | Presses Return, to send what was pasted |
| Thumbs down | Undo |
| Both palms | Shows every gesture for the app in front |
| Swipe left or right, fingers up | Per app: tabs in Brave, sessions in Ghostex |
| Swipe up or down with your hand level, palm to the floor | Opens Ghostex or Brave |
| Pinch and move | Moves the cursor (another shape can be chosen under Controls) |
| Turn your head left or right while pinching | Moves the cursor that way, to reach another screen. Off at first: turn on **Follow my head** in Controls; how far is under Tuning |
| Touch your pinky to the pinch while pinching | Click, without letting go. Twice for a double click. Can be changed to flicking a finger under Controls |
| Touch your middle finger to the pinch while pinching | Right click |
| Both hands pinching | Move together to drag, apart to zoom |
| Point your index finger at the screen, angled a little to the side, then tilt it up or down | Scrolls that way, faster the farther you tilt; pointing straight at the screen holds still. Controls has other ways to scroll: drag two fingers, hold a finger like a joystick, or fingertips together |
| Fist in one hand, swipe with the other | Left or right: previous or next desktop. Up: Mission Control. Down: this app's windows |

Everything except the cursor and turning on and off can be changed, for all apps or for one app. The **Mac** menu has ready-made Mac actions: desktops, Mission Control,
Spotlight, switching apps, full screen, screenshots, locking the screen and more.

Click a gesture's name for its own settings: switch it off, change how long to hold it or how far to swipe, or
record your own way of doing it.

**Controls** chooses what turns gestures on and off and what shape moves the cursor, and sets up a **modifier hand**:
hold a fist (or another shape) with one hand, and the other hand's gestures switch to a second set. **Combos** are
two gestures in a row, set per app.

The floating panel in the corner can be hidden in **Settings**; it still appears while you show every gesture.

**Steady while walking** senses the rhythm of your steps and then follows your hand relative to your head, side to side and up and down. Standing still, moving your head moves nothing.

**Add new gesture** (on the All apps page) makes new ones by example: one hand, two hands, your face, or a hand near your face, either held
still or as a movement. Do it three times after a 3-2-1 countdown, replay each try and redo the odd one out, try it
live against a match meter, pick what it does, and keep it.

With **Coach me** on (Settings), the panel says when a gesture nearly matched ("Almost Swipe right: sweep a little farther"). It's off at first.

**Try it** highlights the matching row without doing anything. **Tuning > Record samples** saves 30 seconds of
tracked points (never video) for a gesture that keeps getting missed.

Settings are in `~/Library/Application Support/Gesture Control/config.toml`. Your own gestures are beside it in
`my-gestures.toml`.

## Code

- `core`: gesture recognition and settings. No Mac or window code. `cargo test -p gesture-core`
- `mac`: camera, MediaPipe, key presses, the cursor, dictation and Ghostex.
- `ui`: the settings window and floating panel, in GPUI.
