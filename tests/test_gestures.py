import random
import tomllib
from pathlib import Path

import pytest

from gesture_control.controller import BROWSER, GHOSTEX, Controller
from gesture_control.recognizer import Recognizer
from gesture_control.trial import IdleTest, Trial
from synthetic import PALM, hand

CONFIG = tomllib.loads((Path(__file__).parent.parent / "config.toml").read_text())
FPS = 30


class Player:
    """Feeds hands to a recognizer at 30 fps and collects the events."""

    def __init__(self, awake=False, brain=None):
        self.r = Recognizer(CONFIG["timing"], CONFIG["motion"])
        self.r.awake, self.now, self.brain, self.r.last_activity = awake, 100.0, brain, 100.0

    def step(self, h):
        self.now += 1 / FPS
        events = self.r.update(h, self.now)
        for e, v in events:
            if self.brain:
                self.brain.on_event(e, v, self.now)
        return events

    def hold(self, seconds, h):
        return [e for _ in range(round(seconds * FPS)) for e in self.step(h)]

    def move(self, seconds, start, end, fingers=PALM):
        out, n = [], round(seconds * FPS)
        for k in range(1, n + 1):
            x, y = (a + (b - a) * k / n for a, b in zip(start, end))
            out += self.step(hand(fingers, x, y))
        return out


def names(events):
    return [e if v is None or e == "scroll" else f"{e} {v}" for e, v in events]


@pytest.mark.parametrize("kw,pose", [
    (dict(fingers=PALM), "palm"), (dict(fingers="imrp"), "four"), (dict(fingers="imr"), "three"),
    (dict(fingers="im"), "two"), (dict(fingers="i"), "one"), (dict(), "fist"),
    (dict(thumb_up=True), "thumb"), (dict(fingers="mrp", pinch=True), "pinch")])
@pytest.mark.parametrize("size", [0.1, 0.2, 0.3])
def test_poses_at_any_distance(kw, pose, size):
    assert hand(size=size, **kw).pose == pose


def test_only_a_held_still_palm_wakes():
    p = Player()
    assert p.hold(0.3, hand(PALM)) == [] and p.hold(1, None) == []
    for kw in (dict(), dict(fingers="i"), dict(thumb_up=True), dict(fingers="mrp", pinch=True)):
        assert p.hold(1, hand(**kw)) == [] and p.hold(0.5, None) == []
    assert p.move(1.5, (0.1, 0.6), (0.9, 0.6)) == []
    p.hold(0.5, None)
    assert names(p.hold(0.8, hand(PALM))) == ["wake"]


def test_goes_back_to_sleep():
    p = Player(awake=True)
    assert names(p.hold(8, None)) == ["sleep"]


@pytest.mark.parametrize("end,want", [((0.25, 0.5), "swipe left"), ((0.75, 0.5), "swipe right"),
                                      ((0.5, 0.2), "swipe up"), ((0.5, 0.8), "swipe down")])
def test_swipe_fires_once_and_ignores_the_return(end, want):
    p = Player(awake=True)
    got = p.hold(0.3, hand(PALM, 0.5, 0.5)) + p.move(0.25, (0.5, 0.5), end)
    got += p.hold(0.25, hand(PALM, *end)) + p.move(0.3, end, (0.5, 0.5)) + p.hold(0.3, hand(PALM, 0.5, 0.5))
    assert names(got) == [want]


def test_lowering_the_hand_is_not_a_swipe():
    p = Player(awake=True)
    got = p.hold(0.3, hand(PALM, 0.5, 0.5)) + p.move(0.25, (0.5, 0.5), (0.5, 1.0)) + p.hold(1, None)
    assert got == []


def test_walking_bounce_does_not_swipe():
    from math import sin
    p, got = Player(awake=True), []
    for k in range(150):
        t = k / FPS
        got += p.step(hand(PALM, 0.5 + 0.03 * sin(6 * t), 0.5 + 0.04 * sin(12 * t)))
    assert got == []


def test_pinch_fires_once_until_released():
    p = Player(awake=True)
    pinch = hand("mrp", pinch=True)
    assert names(p.hold(1, pinch)) == ["pinch"]
    p.hold(0.4, hand(PALM))
    assert names(p.hold(0.4, pinch)) == ["pinch"]


def test_scroll_is_a_joystick_with_a_dead_zone():
    p = Player(awake=True)
    p.r.scroll_enabled = True
    assert p.hold(0.6, hand("im", y=0.6)) == []
    up = p.hold(0.5, hand("im", y=0.45))
    down = p.hold(0.5, hand("im", y=0.75))
    assert up and all(e == "scroll" and v > 0 for e, v in up)
    assert down and all(v < 0 for _, v in down)


class FakeMac:
    def __init__(self):
        self.log, self.front, self.hex, self.ghostex = [], "com.madda.ghostex.host", self, self
        self.keys_ok, self.heard = True, "hello there"

    def front_app(self): return self.front
    def can_press_keys(self): return self.keys_ok
    def sound(self, name): pass
    def sessions(self): return [{"ref": f"r{i}", "title": f"S{i}"} for i in range(1, 6)]
    def stop_and_return(self):
        self.log.append("stop+return")
        return self.heard
    def open_app(self, bundle):
        self.log.append(f"open {bundle}")
        self.front = bundle

    def __getattr__(self, name):
        return lambda *a: self.log.append(" ".join([name, *map(str, a)]))


def make(mode="all", live=False):
    p, mac = Player(), FakeMac()
    c = Controller(CONFIG, p.r, mac, lambda work, done: done(work(), None), mode, live)
    p.brain = c
    p.hold(0.8, hand(PALM))
    return p, mac, c


def dictate(p):
    pinch = hand("mrp", pinch=True)
    p.hold(0.4, pinch), p.hold(1, hand(PALM)), p.hold(0.4, pinch), p.hold(0.4, hand(PALM))


@pytest.mark.parametrize("live", [False, True])
def test_pick_dictate_send(live):
    p, mac, c = make(live=live)
    p.hold(0.7, hand("imr"))
    dictate(p)
    assert mac.log == ["focus r3", "start", "stop+return"] and c.pending["text"] == "hello there"
    p.hold(1, hand(thumb_up=True))
    assert ("send r3 hello there" in mac.log) == live


def test_fist_discards_so_nothing_can_be_sent():
    p, mac, c = make(live=True)
    p.hold(0.7, hand("i"))
    dictate(p)
    p.hold(0.6, hand()), p.hold(0.3, hand(PALM)), p.hold(1, hand(thumb_up=True))
    assert not any(x.startswith(("send", "press")) for x in mac.log)


def test_failed_send_keeps_the_words():
    p, mac, c = make(live=True)
    c.pending = {"ref": "r1", "title": "S1", "text": "keep me"}
    c.background = lambda work, done: done(None, RuntimeError("refused"))
    c._confirm()
    assert c.pending["text"] == "keep me" and "refused" in c.message


def test_focus_mode_pastes_and_return_checks_the_app():
    p, mac, c = make(mode="focus", live=True)
    p.hold(0.7, hand("imr"))
    dictate(p)
    assert mac.log == ["start", "stop_and_paste"]
    mac.front = "com.apple.mail"
    c._confirm()
    assert "press return" not in mac.log
    mac.front = "com.madda.ghostex.host"
    c._confirm()
    assert mac.log[-1] == "press return"


def test_recording_ignores_everything_but_pinch_and_fist():
    p, mac, c = make()
    p.hold(0.4, hand("mrp", pinch=True))
    assert c.recording
    p.hold(0.7, hand("imr")), p.hold(1, hand(thumb_up=True)), p.hold(0.3, hand(PALM, 0.5))
    p.move(0.25, (0.5, 0.6), (0.8, 0.6)), p.hold(20, None)
    assert c.recording and mac.log == ["start"]
    p.hold(0.6, hand())
    assert not c.recording and mac.log[-1] == "cancel"


def test_browser_tabs_scroll_and_address_bar():
    p, mac, c = make()
    p.hold(0.3, hand(PALM, 0.5, 0.5)), p.move(0.25, (0.5, 0.5), (0.5, 0.8)), p.hold(0.4, hand(PALM, 0.5, 0.8))
    assert c.app == BROWSER and mac.log == ["open com.brave.browser"]
    p.hold(1.2, hand(PALM, 0.5, 0.6)), p.move(0.25, (0.5, 0.6), (0.8, 0.6)), p.hold(0.3, hand(PALM, 0.8, 0.6))
    assert mac.log[-1] == "press ctrl+tab"
    p.hold(0.7, hand("i"))
    assert mac.log[-1] == "press cmd+l"
    p.hold(0.5, hand("im", y=0.6)), p.hold(0.4, hand("im", y=0.8))
    assert mac.log[-1].startswith("scroll -")


def test_trial_scores_hits_misses_and_timeouts():
    rows, done = [], []
    r = Recognizer(CONFIG["timing"], CONFIG["motion"])
    t = Trial(r, lambda s: None, ["count", "swipe", "browser"], 9, "x", lambda: done.append(1),
              rows.append, random.Random(1))
    now = 0.0
    while not done:
        now += 0.1
        t.tick(now)
        if t.started is None or t.done:
            continue
        want, block = t.current["want"], t.current["block"]
        if block == "count":
            t.on_event("count", want, now), t.on_event("pinch", None, now)
        elif block == "swipe":
            while t.selected != want:
                t.on_event("swipe right", None, now)
            t.on_event("pinch", None, now)
        elif want != "fist":
            e = {"count 1": ("count", 1), "scroll up": ("scroll", 1), "scroll down": ("scroll", -1)}
            t.on_event(*e.get(want, (want, None)), now)
    assert len(rows) == 27 and sum(r["hit"] for r in rows) == 26
    assert [r["got"] for r in rows if not r["hit"]] == ["nothing"]


def test_idle_test_counts_wakes():
    rows = []
    t = IdleTest(Recognizer(CONFIG["timing"], CONFIG["motion"]), None, 0.1, "x", lambda: None, rows.append)
    t.tick(1), t.on_event("wake", None, 2), t.tick(10)
    assert rows[0]["got"] == "1 wakes, 0 actions"
