"""Everything that touches the Mac: Hex, Ghostex, key presses, scrolling, app switching."""
import json
import os
import shutil
import subprocess
import tempfile

import Quartz
from AppKit import NSWorkspace

KEYCODES = {"tab": 48, "return": 36, "escape": 53, "l": 37, "t": 17, "w": 13, "r": 15,
            "[": 33, "]": 30, "left": 123, "right": 124, "down": 125, "up": 126}
FLAGS = {"cmd": Quartz.kCGEventFlagMaskCommand, "shift": Quartz.kCGEventFlagMaskShift,
         "ctrl": Quartz.kCGEventFlagMaskControl, "alt": Quartz.kCGEventFlagMaskAlternate}


class ActionError(Exception):
    pass


def run(args, timeout=15, ok_codes=(0,)):
    try:
        r = subprocess.run(args, capture_output=True, text=True, timeout=timeout)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise ActionError(f"{os.path.basename(str(args[0]))}: {e}") from e
    if r.returncode not in ok_codes:
        detail = (r.stderr or r.stdout).strip().splitlines()
        raise ActionError(detail[0][:160] if detail else f"{args[0]} failed ({r.returncode})")
    return r


def press(combo):
    *mods, key = combo.lower().split("+")
    flags = 0
    for m in mods:
        flags |= FLAGS[m]
    for down in (True, False):
        event = Quartz.CGEventCreateKeyboardEvent(None, KEYCODES[key], down)
        Quartz.CGEventSetFlags(event, flags)
        Quartz.CGEventPost(Quartz.kCGHIDEventTap, event)


def scroll(pixels):
    event = Quartz.CGEventCreateScrollWheelEvent(None, Quartz.kCGScrollEventUnitPixel, 1, int(pixels))
    Quartz.CGEventPost(Quartz.kCGHIDEventTap, event)


def point_at_front_window(bundle_id):
    """Scroll events go to whatever is under the pointer, so put it over the browser if needed."""
    app = NSWorkspace.sharedWorkspace().frontmostApplication()
    if app is None or (app.bundleIdentifier() or "").lower() != bundle_id.lower():
        return
    windows = Quartz.CGWindowListCopyWindowInfo(
        Quartz.kCGWindowListOptionOnScreenOnly | Quartz.kCGWindowListExcludeDesktopElements, 0) or []
    for w in windows:
        b = w["kCGWindowBounds"]
        if w["kCGWindowOwnerPID"] == app.processIdentifier() and w["kCGWindowLayer"] == 0 and b["Height"] > 200:
            p = Quartz.CGEventGetLocation(Quartz.CGEventCreate(None))
            inside = b["X"] < p.x < b["X"] + b["Width"] and b["Y"] < p.y < b["Y"] + b["Height"]
            if not inside:
                Quartz.CGWarpMouseCursorPosition((b["X"] + b["Width"] / 2, b["Y"] + b["Height"] / 2))
            return


def open_app(bundle_id):
    run(["/usr/bin/open", "-b", bundle_id])


class Hex:
    def __init__(self, path):
        self.path = path

    def start(self):
        run([self.path, "dictation", "start"])

    def cancel(self):
        run([self.path, "dictation", "cancel"])

    def stop_and_paste(self):
        run([self.path, "dictation", "stop"])

    def stop_and_return(self):
        r = run([self.path, "dictation", "stop", "--print"], timeout=70, ok_codes=(0, 4))
        return "" if r.returncode == 4 else r.stdout.strip()  # 4 = no speech heard


class Ghostex:
    def __init__(self, pins=()):
        self.cli = shutil.which("ghostex") or os.path.expanduser("~/.local/bin/ghostex")
        self.pins = list(pins)

    def sessions(self):
        data = json.loads(run([self.cli, "sessions", "--json"]).stdout)
        return order_sessions(data.get("sessions", []), self.pins)

    def focus(self, ref):
        run([self.cli, "focus", ref])

    def send(self, ref, text):
        # --as-user: these are your own words. Ghostex refuses it from inside a Ghostex
        # session, which is why the app has to be started from Terminal.
        with tempfile.NamedTemporaryFile("w", suffix=".txt") as f:
            f.write(text)
            f.flush()
            run([self.cli, "agents", "send", ref, "--body-file", f.name, "--as-user"], timeout=30)


def order_sessions(raw, pins):
    agents = {s["globalRef"]: s for s in raw if s.get("agentName") and s.get("globalRef")}
    refs = [r for r in pins if r in agents] + [r for r in agents if r not in pins]
    return [{"ref": r, "title": agents[r].get("title") or r} for r in refs]
