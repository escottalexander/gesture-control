"""Decides what each gesture does. Talks to the Mac only through `mac`, so it can be tested."""
from .poses import FIST, PINCH, THUMB
from .recognizer import DOWN, LEFT, RIGHT, SCROLL, SLEEP, UP, WAKE

GHOSTEX, BROWSER, OTHER = "ghostex", "browser", "other"
NAMES = {GHOSTEX: "Ghostex", BROWSER: "Browser", OTHER: "Other app"}


class Controller:
    """mode: focus (A), count (B), swipe (C) or all. live=False only shows what would be sent."""

    def __init__(self, config, recognizer, mac, background, mode="all", live=False):
        self.cfg, self.rec, self.mac, self.background = config, recognizer, mac, background
        self.mode, self.live = mode, live
        self.app = OTHER
        self.sessions, self.selected = [], None
        self.recording = self.transcribing = False
        self.target = None      # session the current recording is for, or None to paste
        self.pending = None     # {"ref","title","text"} or {"pasted": bundle id}
        self.message = "Hold up an open palm to start"
        self.last_scroll = None

    # ---- events ----
    def on_event(self, event, value, now):
        if event != SCROLL:
            self.last_scroll = None
        if event == WAKE:
            self._wake()
        elif event == SLEEP:
            self.message = "Hold up an open palm to start"
        elif event == PINCH:
            self._stop_recording(now) if self.recording else self._start_recording(now)
        elif event == FIST:
            self._cancel(now)
        elif event == THUMB:
            self._confirm()
        elif event == "count":
            self._count(value)
        elif event in (UP, DOWN):
            self._switch_app(GHOSTEX if event == UP else BROWSER)
        elif event in (LEFT, RIGHT):
            self._step(1 if event == RIGHT else -1)
        elif event == SCROLL:
            self._scroll(value, now)

    def _wake(self):
        self.mac.sound("wake")
        self.message = "Ready"
        front = self.mac.front_app()
        self._set_app(next((a for a in (GHOSTEX, BROWSER)
                            if self.cfg["apps"][a]["bundle_id"].lower() == front.lower()), OTHER))
        self.background(self.mac.ghostex.sessions, self._got_sessions)

    def _got_sessions(self, sessions, error):
        if error:
            self.message = f"Couldn't list sessions: {error}"
            return
        current = self.sessions[self.selected]["ref"] if self.selected is not None else None
        self.sessions = sessions
        self.selected = next((i for i, s in enumerate(sessions) if s["ref"] == current), None)

    def _set_app(self, app):
        self.app = app
        self.rec.scroll_enabled = app == BROWSER

    # ---- recording ----
    def _start_recording(self, now):
        if self.transcribing:
            self.message = "Still transcribing the last one"
            return
        self.target = None
        if self.app == GHOSTEX and self.mode != "focus" and self.selected is not None:
            self.target = self.sessions[self.selected]
        self.recording, self.pending = True, None
        self.rec.set_recording(True, now)
        where = self.target["title"] if self.target else "the focused text box"
        self.message = f"For {where}. Pinch to finish, fist to cancel"

        def started(_, error):
            if error:
                self.recording = False
                self.rec.set_recording(False, now)
                self._fail(f"Hex didn't start: {error}")
        self.background(self.mac.hex.start, started)

    def _stop_recording(self, now):
        self.recording, self.transcribing = False, True
        self.rec.set_recording(False, now)
        self.message = "Transcribing..."
        target = self.target
        if target:
            self.background(self.mac.hex.stop_and_return, lambda t, e: self._transcribed(target, t, e))
        else:
            front = self.mac.front_app()
            self.background(self.mac.hex.stop_and_paste, lambda _, e: self._pasted(front, e))

    def _transcribed(self, target, text, error):
        self.transcribing = False
        if error:
            self._fail(f"Hex: {error}")
        elif not text:
            self._fail("No speech heard")
        else:
            self.pending = {"ref": target["ref"], "title": target["title"], "text": text}
            self.message = "Thumbs up to send, fist to discard"
            self.mac.sound("ready")

    def _pasted(self, front, error):
        self.transcribing = False
        if error:
            self._fail(f"Hex: {error}")
        else:
            self.pending = {"pasted": front}
            self.message = "Hex is pasting. Thumbs up presses Return"

    def _cancel(self, now):
        if self.recording:
            self.recording = False
            self.rec.set_recording(False, now)
            self.background(self.mac.hex.cancel, lambda _, e: e and self._fail(f"Hex: {e}"))
            self.message = "Recording cancelled"
        elif self.pending:
            self.message = "Discarded" if "text" in self.pending else "Cancelled (pasted text stays)"
            self.pending = None
        else:
            self.rec.awake = False
            self.message = "Hold up an open palm to start"
        self.mac.sound("cancel")

    # ---- sending ----
    def _confirm(self):
        p = self.pending
        if self.transcribing:
            self.message = "Still transcribing"
        elif p and "text" in p:
            if not self.live:
                self.message = f"Practice mode: would send to {p['title']}"
                self.mac.sound("ready")
                return
            self.pending = None
            self.message = f"Sending to {p['title']}..."

            def sent(_, error):
                if error:
                    self.pending = self.pending or p   # keep the words so you can retry
                    self._fail(f"Not sent: {error}")
                else:
                    self.message = f"Sent to {p['title']}"
                    self.mac.sound("sent")
            self.background(lambda: self.mac.ghostex.send(p["ref"], p["text"]), sent)
        elif p or self.app == BROWSER:
            bundle = p["pasted"] if p else self.cfg["apps"][BROWSER]["bundle_id"]
            if not self.live:
                self.message = "Practice mode: would press Return"
                self.mac.sound("ready")
            elif self._press(bundle, "return"):
                self.pending = None
                self.message = "Pressed Return"
                self.mac.sound("sent")
        else:
            self.message = "Nothing to send"

    # ---- moving around ----
    def _press(self, bundle, combo):
        if self.mac.front_app().lower() != bundle.lower():
            self._fail("A different app is in front, so no key was pressed")
            return False
        if not self.mac.can_press_keys():
            self._fail("Needs Accessibility permission to press keys")
            return False
        self.mac.press(combo)
        return True

    def _count(self, n):
        if self.app == BROWSER:
            if n == 1 and self._press(self.cfg["apps"][BROWSER]["bundle_id"],
                                      self.cfg["apps"][BROWSER]["address_bar"]):
                self.message = "Address bar. Pinch to dictate"
        elif self.app == GHOSTEX and self.mode in ("count", "all"):
            if n <= len(self.sessions):
                self._select(n - 1)
            else:
                self.message = f"There is no session {n}"

    def _step(self, direction):
        if self.app == BROWSER:
            b = self.cfg["apps"][BROWSER]
            if self._press(b["bundle_id"], b["next_tab" if direction > 0 else "previous_tab"]):
                self.message = "Next tab" if direction > 0 else "Previous tab"
        elif self.app == GHOSTEX and self.mode in ("swipe", "all") and self.sessions:
            if self.selected is None:
                self._select(0 if direction > 0 else len(self.sessions) - 1)
            else:
                self._select((self.selected + direction) % len(self.sessions))

    def _select(self, i):
        self.selected = i
        s = self.sessions[i]
        self.message = "Pinch to dictate"
        self.mac.sound("select")
        self.background(lambda: self.mac.ghostex.focus(s["ref"]),
                        lambda _, e: e and self._fail(f"Couldn't show {s['title']}: {e}"))

    def _switch_app(self, app):
        self._set_app(app)
        self.message = f"Switched to {NAMES[app]}"
        self.mac.sound("select")
        self.background(lambda: self.mac.open_app(self.cfg["apps"][app]["bundle_id"]),
                        lambda _, e: e and self._fail(str(e)))

    def _scroll(self, value, now):
        bundle = self.cfg["apps"][BROWSER]["bundle_id"]
        if self.last_scroll is None:
            if self.mac.front_app().lower() != bundle.lower():
                return
            if not self.mac.can_press_keys():
                self._fail("Needs Accessibility permission to scroll")
                return
            self.mac.point_at_front_window(bundle)
            self.last_scroll = now
            return
        dt, self.last_scroll = min(now - self.last_scroll, 0.1), now
        self.mac.scroll(value * self.cfg["motion"]["scroll_speed"] * dt)
        self.message = "Scrolling"

    def _fail(self, text):
        self.message = text
        self.mac.sound("error")

    def shutdown(self):
        if self.recording:
            self.mac.hex.cancel()

    # ---- display ----
    def view(self):
        if self.recording:
            state = "recording"
        elif self.transcribing:
            state = "busy"
        else:
            state = "awake" if self.rec.awake else "asleep"
        title = {"recording": "Recording", "busy": "Transcribing", "awake": NAMES[self.app],
                 "asleep": "Asleep"}[state]
        lines = []
        if self.app == GHOSTEX and state != "asleep" and self.mode != "focus":
            first = 0 if self.selected is None or self.selected < 4 else self.selected - 3
            for i, s in list(enumerate(self.sessions))[first:first + 4]:
                lines.append((f"{i + 1}  {s['title']}", i == self.selected))
        if self.pending and "text" in self.pending:
            lines.append((f"“{self.pending['text']}”", False))
        return {"state": state, "title": title + ("" if self.live else "  · practice"),
                "lines": lines, "message": self.message}
