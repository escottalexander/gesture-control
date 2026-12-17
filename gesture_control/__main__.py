import argparse
import signal
import sys
import time
import tomllib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).parent.parent


def parse_args():
    p = argparse.ArgumentParser(prog="gesture", description="Control your Mac with hand gestures.")
    p.add_argument("--video", help="use a video file instead of the camera")
    sub = p.add_subparsers(dest="command")
    r = sub.add_parser("run", help="control the Mac (practice mode unless --live)")
    r.add_argument("--live", action="store_true", help="thumbs up really sends and presses Return")
    r.add_argument("--mode", choices=["all", "focus", "count", "swipe"], default="all")
    t = sub.add_parser("trial", help="guided accuracy test; touches nothing on the Mac")
    t.add_argument("--label", default="standing", help="e.g. standing or walking")
    t.add_argument("--tries", type=int, default=10)
    t.add_argument("--blocks", nargs="+", choices=["focus", "count", "swipe", "browser"],
                   default=["focus", "count", "swipe", "browser"])
    i = sub.add_parser("idle", help="count false wake-ups while you don't gesture")
    i.add_argument("--label", default="walking")
    i.add_argument("--minutes", type=float, default=2)
    sub.add_parser("report", help="compare the results so far")
    argv = sys.argv[1:]
    if not any(c in argv for c in ("run", "trial", "idle", "report", "-h", "--help")):
        argv = argv + ["run"]
    return p.parse_args(argv)


class Mac:
    SOUNDS = {"wake": "Tink", "select": "Pop", "ready": "Glass", "sent": "Hero",
              "cancel": "Bottle", "error": "Basso"}

    def __init__(self, config):
        from . import actions
        self.hex = actions.Hex(config["hex"]["path"])
        self.ghostex = actions.Ghostex(config["ghostex"]["pins"])
        self.open_app, self.press, self.scroll = actions.open_app, actions.press, actions.scroll
        self.point_at_front_window = actions.point_at_front_window

    def front_app(self):
        from AppKit import NSWorkspace
        app = NSWorkspace.sharedWorkspace().frontmostApplication()
        return (app.bundleIdentifier() or "") if app else ""

    def can_press_keys(self):
        from ApplicationServices import AXIsProcessTrusted
        return bool(AXIsProcessTrusted())

    def sound(self, name):
        from AppKit import NSSound
        s = NSSound.soundNamed_(self.SOUNDS[name])
        if s:
            s.stop()
            s.play()


def main():
    args = parse_args()
    from .trial import IdleTest, Trial, report
    if args.command == "report":
        print(report())
        return
    with open(ROOT / "config.toml", "rb") as f:
        config = tomllib.load(f)

    import AVFoundation
    from AppKit import (NSApplication, NSApplicationActivationPolicyAccessory, NSEvent,
                        NSEventTypeApplicationDefined)
    from ApplicationServices import AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt
    from Foundation import NSActivityIdleDisplaySleepDisabled, NSActivityUserInitiated, NSProcessInfo
    from PyObjCTools import AppHelper

    from .hud import Hud
    from .recognizer import Recognizer
    from .tracker import Tracker

    app = NSApplication.sharedApplication()
    app.setActivationPolicy_(NSApplicationActivationPolicyAccessory)
    # Walking without touching the keyboard would otherwise let the screen sleep.
    activity = NSProcessInfo.processInfo().beginActivityWithOptions_reason_(
        NSActivityUserInitiated | NSActivityIdleDisplaySleepDisabled, "Watching for gestures")

    def quit_app():
        # Not AppHelper.stopEventLoop: that ends the process before the clean-up below.
        app.stop_(None)
        app.postEvent_atStart_(
            NSEvent.otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2_(
                NSEventTypeApplicationDefined, (0, 0), 0, 0, 0, None, 0, 0, 0), True)

    quitting = []
    for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):  # HUP: Terminal window closed
        signal.signal(sig, lambda *_: quitting.append(1))

    def watch_for_quit():  # Python only notices signals while it is running code
        quit_app() if quitting else AppHelper.callLater(0.2, watch_for_quit)

    recognizer, mac = Recognizer(config["timing"], config["motion"]), Mac(config)
    pool = ThreadPoolExecutor(max_workers=1)  # one at a time, so Hex start always precedes stop

    def background(work, done):
        def job():
            try:
                result, error = work(), None
            except Exception as e:
                result, error = None, e
            AppHelper.callAfter(done, result, error)
        pool.submit(job)

    if args.command == "run":
        from .controller import Controller
        brain = Controller(config, recognizer, mac, background, args.mode, args.live)
        if not AXIsProcessTrustedWithOptions({kAXTrustedCheckOptionPrompt: True}):
            print("Tabs, scrolling and Return need Accessibility permission: System Settings > "
                  "Privacy & Security > Accessibility > turn on Terminal, then restart this.")
    else:
        def finished():
            print(report())
            AppHelper.callLater(4, quit_app)
        if args.command == "trial":
            brain = Trial(recognizer, mac.sound, args.blocks, args.tries, args.label, finished)
        else:
            brain = IdleTest(recognizer, mac.sound, args.minutes, args.label, finished)

    hud = Hud(centered=args.command != "run")
    problem = []

    def on_hand(hand, aspect, now):
        for event, value in recognizer.update(hand, now):
            if event != "scroll":
                print(f"{time.strftime('%H:%M:%S')}  {event}{'' if value is None else f' {value}'}", flush=True)
            brain.on_event(event, value, now)
        if hasattr(brain, "tick"):
            brain.tick(now)
        if not problem:
            hud.show(brain.view(), hand, aspect)

    def on_error(text):
        problem.append(text)
        print(text, file=sys.stderr)
        hud.show({"state": "error", "title": "Stopped", "lines": [], "message": text})
        AppHelper.callLater(4, quit_app)

    tracker = Tracker(config["camera"], lambda *a: AppHelper.callAfter(on_hand, *a),
                      lambda e: AppHelper.callAfter(on_error, e), video=args.video)

    def camera_answer(granted):
        if granted:
            tracker.start()
        else:
            on_error("No camera access. Turn it on for Terminal in System Settings > "
                     "Privacy & Security > Camera, then restart this.")

    if args.video:
        tracker.start()
    else:
        AVFoundation.AVCaptureDevice.requestAccessForMediaType_completionHandler_(
            AVFoundation.AVMediaTypeVideo, lambda ok: AppHelper.callAfter(camera_answer, ok))
    print("Gesture control is running. Press Ctrl-C here to quit.", flush=True)
    try:
        watch_for_quit()
        app.run()
    finally:
        tracker.stop()
        pool.shutdown(wait=False, cancel_futures=True)
        try:
            brain.shutdown()
        except Exception as e:
            print(f"Couldn't cancel the Hex recording: {e}", file=sys.stderr)
        if tracker.is_alive():
            tracker.join(2)
        NSProcessInfo.processInfo().endActivity_(activity)


if __name__ == "__main__":
    main()
