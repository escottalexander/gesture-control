# Gesture Control

Control Ghostex, Brave and Hex dictation with hand gestures, using MediaPipe and the webcam.
Frames are processed on this Mac and never saved.

This is the Python version. The Mac app with a settings window is in [app](app/README.md).

**Start it from Terminal, not a Ghostex terminal.** Ghostex only accepts messages sent as you from
outside its own sessions. Double-click `Gesture Control.command`, or:

    ./gesture                          # practice mode: shows what it would send
    ./gesture run --live               # thumbs up really sends and presses Return
    ./gesture run --mode swipe         # limit session picking: focus, count, swipe or all
    ./gesture trial --label walking    # guided accuracy test, touches nothing
    ./gesture idle --label walking     # counts false wake-ups for 2 minutes
    ./gesture report                   # compare results

## Set up on another Mac

1. Install [uv](https://docs.astral.sh/uv/): `brew install uv`
2. Run `./gesture trial`. The first run downloads the packages and the hand model.
3. Allow Camera for Terminal, and turn on Terminal under Privacy & Security > Accessibility.
4. In `config.toml`, set the browser's `bundle_id` if it isn't Brave (Chrome is `com.google.Chrome`,
   Safari is `com.apple.Safari`).

Trials need nothing else. Dictation needs [Hex](https://hex.kitlangton.com), and picking sessions
needs Ghostex. Without Ghostex, dictation pastes into the focused text box.

## Gestures

| Gesture | Action |
|---|---|
| Open palm, hold still | Wake (sleeps after 7 s without a gesture) |
| Pinch | Start recording; pinch again to finish |
| Fist | Cancel recording, discard transcript, or go to sleep |
| Thumbs up, hold | Send the transcript, or press Return |
| Palm swipe up / down, then stop | Ghostex / Brave |
| Palm swipe left / right | Previous / next session or tab |
| 1-4 fingers (Ghostex) | Pick that session |
| One finger (Brave) | Address bar |
| Two fingers (Brave) | Scroll: hold above or below where you started |

With a session picked, the transcript goes straight to it after a thumbs up. Otherwise Hex pastes
into the focused text box. Settings, including pinned sessions, are in `config.toml`.

Tests: `uv run pytest`
