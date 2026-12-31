# Gesture Control

Hand and face gestures for any app: choose what each gesture does, everywhere or per app, from shortcuts, typing,
opening apps and links, commands, clicks and dictation. Pictures from the camera are processed on your computer and never saved or sent anywhere.

Runs on macOS 15 or later on Apple silicon, Windows 10 or 11 (x64), and Linux (x64 or arm64, in an X11 session).
Intel Macs aren't supported: MediaPipe no longer ships its library for them.

## Install

On a Mac:

    brew trust --tap escottalexander/tap
    brew install --cask escottalexander/tap/gesture-control

Newer Homebrew only loads taps you have trusted, hence the first line.

Windows and Linux builds are attached to each [release](https://github.com/escottalexander/gesture-control/releases):
unzip or untar it and run `gesture-control`. MediaPipe and the models sit next to it.

### Updates

About once a day, and shortly after it opens, the app looks at this repository's list of releases on GitHub. When there's a newer
version with a file for your system, a line at the top of the window says so, with what's new. **Update** downloads it, checks
it, swaps it in and opens the app again; nothing is installed without that click. Your settings and recordings aren't touched, and
gestures keep working until it closes. If you're dictating, dragging or recording a gesture, it waits.

The check is an ordinary web request, so GitHub sees your internet address, as with any page you open. Nothing about you, your
settings or your gestures is sent. Turn it off under **Settings → Updates**, where **Check for updates** asks right away.

What an update has to pass before it replaces anything:

- It comes over HTTPS from this repository's releases, is newer than what you have, and matches the size and SHA-256 checksum GitHub lists.
- On a Mac, it's signed with the same developer's Apple certificate as the app you have, and unchanged since.
- It's the version it says it is, and starts on your computer.

The Windows and Linux files aren't signed. The checksum catches a damaged or swapped download, but it comes from GitHub too, so it
wouldn't catch somebody who got into the repository and published a release there. The Mac app isn't notarized by Apple so far.

A copy in a folder you can't change, or one you built yourself, says so and links to the download page instead. `brew upgrade` keeps working
alongside: Homebrew looks at the version the app really has, and leaves it alone if that's the same or newer.

## Build

The code is in `app/`. Each build downloads Rust 1.100.1, MediaPipe and the hand and face models the first time.

| System | Command | Makes | Needs |
|---|---|---|---|
| macOS | `app/bundle.sh` | `dist/Gesture Control.app` | [rustup](https://rustup.rs), Xcode's command line tools |
| Windows | `app/package.sh` (in Git Bash) | `dist/Gesture-Control-<version>-windows-x64.zip` | rustup, Visual Studio Build Tools, Python |
| Linux | `app/package.sh` | `dist/Gesture-Control-<version>-linux-<arch>.tar.gz` | rustup, clang, and the libraries listed in `.github/workflows/build.yml` |

For trying out updates, `GESTURE_CONTROL_UPDATES=<port>` takes releases from a web server on this computer instead of GitHub.

On a Mac, a Developer ID certificate turns on the hardened runtime, and `NOTARY_PROFILE=<profile> ./bundle.sh` also
notarizes the app so it opens on other Macs without a warning (see the comment in `bundle.sh`). Every push to `main` builds
all three in GitHub Actions; a `v*` tag attaches the Windows and Linux builds to that release.

The first time it opens, the app explains what it needs before asking: the camera on every system, and on a Mac,
Accessibility access to press keys and move the cursor. On Linux, Wayland doesn't let one app press keys in another, so
choose an X11 (Xorg) session; on Windows, nothing needs allowing.

## Use

**Tutorial** (under Setup) walks through each basic gesture: it shows how, then lets you try it on a practice screen that only your hands can move, and lets you change what each one does as you go.

**Fit gestures to me** (under Tuning, and at the end of the tutorial) fits the limits to your hand, speed and style. You do each swipe three
times and the other basic gestures twice, plus a few movements that shouldn't count, such as scratching your face or resting your chin on your hand. **Only rest your chin** and **Only turn your hand** (how far is comfortable, for moving the cursor) add just that one to what you recorded before. If one goes wrong it says why
and asks again. You see what would change and can try it before keeping it; it's never kept if it does worse on your own recording than the
standard limits. Only the resulting numbers are stored, in the app's settings on your computer: no pictures and no recorded movements. Reset puts
the standard limits back.

Raise your hand straight up, palm flat to the camera, and hold it still for a full second to turn gestures on. They stay on until you raise your hand and curl it into a fist.
Turning your head away pauses them.

| Gesture | What it does at first |
|---|---|
| Finger on your chin | Dictates until you take it away, and pastes into the text box you're in. A fist right there discards it. Optional: set up any dictation app in **Settings → Dictation**, by its shortcut (held or tapped, press it to record it) or its command line. The app offers this once on the All apps page |
| Thumbs up | Presses Return, to send what was pasted |
| Thumbs down | Undo |
| Fist with the thumb pointing left, like the arrow on the delete key | Backspace. Held, it keeps deleting, like the key |
| Rock on: index and little finger up | Select all |
| Both palms | Shows every gesture for the app in front |
| Swipe left or right, fingers up | Next or previous desktop (workspace on Linux) |
| Swipe up or down with your hand level, palm to the floor | Mission Control and this app's windows on a Mac, Task view and the desktop on Windows, the overview and all apps on Linux (GNOME's shortcuts) |
| Pinch and move | Moves the cursor (another shape can be chosen under Controls) |
| Turn your hand to the right or left while pinching, as if around a pole standing up through it | The cursor goes that way by as much as you turn, added to moving your hand: a comfortable turn is about as wide as a screen, a slow, small one is for placing it. Hold still at any angle and it stays, turn back and it comes back. To go on further, let go, turn back and pinch again, like lifting a mouse. Tilting your hand like a dial does nothing. Works best with your palm roughly towards the camera: turned nearly edge-on, the pinch is hidden. **Turn to move further** in Controls switches it off; how far is **Turning distance** under Tuning |
| Touch your pinky to the pinch while pinching | Click, without letting go. Twice for a double click. Can be changed to flicking a finger under Controls |
| Touch your middle finger to the pinch while pinching | Right click |
| Both hands pinching | Move together to drag, apart to zoom |
| Point your index finger at the screen, angled a little to the side, then tilt it up or down | Scrolls that way, faster the farther you tilt; pointing straight at the screen holds still |
| Fist in one hand, swipe with the other | The same desktop moves, so swipes can do something else per app while these stay a fist away |

Everything except the cursor and turning on and off can be changed, for all apps or for one app.

**Add an app** (in the sidebar) picks any open or installed app. A new app can start from a set for its kind (web browser, slides,
documents, chat), and while the app is open every action menu lists its own menu commands with their shortcuts, so you can pick
"File › New Tab ⌘T" instead of remembering it (on a Mac only so far). **Keyboard shortcut...** records a shortcut as you press it.

Shortcuts are written like `cmd+shift+t`. On Windows and Linux `cmd` means Ctrl, so one setup works everywhere, and `super`
is the Windows or Super key. The menu named after your system has its ready-made actions (desktops, Mission Control or Task view,
search, switching apps, screenshots and more); **Editing text** has backspace, delete word, select all, undo, redo, copy, cut
and paste. On Windows, the dictation offer can use Windows' own voice typing (Win+H).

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

A swipe has to be quick, with the hand held the right way and out in front of you. Scratching your face, brushing your hair, adjusting your
glasses or resting your chin on your hand are left alone. A hand resting on your face or chin, whichever fingers
are out, doesn't scroll, click or count either; only one finger right on your chin dictates. If you talk with your hands a lot, some of that can still pass for a swipe: try **Fit gestures to me**.

## Agents

Claude and other agents can do everything the settings window does through an MCP server built into the app: see and change
what every gesture does, change any setting, record new gestures (the person does them in front of the camera), trim or redo
tries, test and keep them, fit the limits to the person, watch what gets recognized, and save and analyze samples. Add it to Claude Code with the command
shown in **Settings → Agents**. (Installing an update is the exception: that takes a person's click.) It's made for setting up apps: `find_app` gives an app's id (a bundle id on a Mac, the
program's name on Windows, the window class on Linux), `list_app_shortcuts` reads
every command in its menus, `suggest_setup` proposes gestures from them, `apply_starter` puts a ready-made set on it, and
`try_action` presses a shortcut in the app once to check it. The `set_up_app` prompt walks an agent through all of it.

    claude mcp add --scope user gesture-control -- "/Applications/Gesture Control.app/Contents/MacOS/gesture-control" --mcp

Any other agent runs the same program with `--mcp` as a stdio MCP server. It opens the app if it isn't running. The switch in
**Settings → Agents** turns access off.

Settings are in `config.toml`, in `~/Library/Application Support/Gesture Control` on a Mac, `%APPDATA%\Gesture Control`
on Windows, and `~/.config/gesture-control` on Linux. Your own gestures are beside it in `my-gestures.toml`. Opening the app
again while it runs shows its window.

## Code

- `core`: gesture recognition, settings and each system's shortcuts. No system or window code. `cargo test -p gesture-core`
- `platform`: everything that touches the operating system. MediaPipe, the tracking thread and dictation are shared;
  `mac/`, `windows/` and `linux/` each give key presses, the cursor, sounds, the app in front, installed apps and the
  camera. `platform/src/lib.rs` lists what another system needs.
- `ui`: the settings window and floating panel, in GPUI, and the MCP server for agents (`ui/src/mcp.rs`).
