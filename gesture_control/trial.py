"""Guided tests: how often each gesture works, how long it takes, and how often it misfires."""
import csv
import random
import time
from collections import defaultdict
from pathlib import Path

from .poses import FIST, PINCH, THUMB
from .recognizer import DOWN, LEFT, RIGHT, SCROLL, SLEEP, UP, WAKE

LOG = Path(__file__).parent.parent / "logs" / "trials.csv"
FIELDS = ["time", "label", "block", "prompt", "got", "hit", "seconds"]
BLOCKS = {"focus": "A. Current focus", "count": "B. Finger count",
          "swipe": "C. Swipe through sessions", "browser": "Browser gestures"}
BROWSER_PROMPTS = [("Swipe left", LEFT), ("Swipe right", RIGHT), ("Swipe up, then hold still", UP),
                   ("Swipe down, then hold still", DOWN), ("Two fingers: scroll up", "scroll up"),
                   ("Two fingers: scroll down", "scroll down"), ("Point up and hold", "count 1"),
                   ("Thumbs up and hold", THUMB), ("Fist and hold", FIST)]
REST, TIMEOUT = 1.5, 12.0


def append_row(row, path=LOG):
    path.parent.mkdir(exist_ok=True)
    new = not path.exists()
    with open(path, "a", newline="") as f:
        w = csv.DictWriter(f, FIELDS)
        if new:
            w.writeheader()
        w.writerow({"time": time.strftime("%Y-%m-%d %H:%M:%S"), **row})


def build_tries(blocks, n, rng):
    tries = []
    for block in blocks:
        previous = 1
        for i in range(n):
            if block == "browser":
                # Shuffle whole rounds, so every gesture comes up about equally often.
                if i % len(BROWSER_PROMPTS) == 0:
                    round_ = rng.sample(BROWSER_PROMPTS, len(BROWSER_PROMPTS))
                prompt, want = round_[i % len(BROWSER_PROMPTS)]
                tries.append({"block": block, "prompt": prompt, "want": want})
            elif block == "focus":
                tries.append({"block": block, "prompt": "Pinch", "want": PINCH})
            else:
                target = rng.choice([s for s in (1, 2, 3, 4) if s != previous])
                how = "fingers" if block == "count" else "swipes"
                tries.append({"block": block, "prompt": f"Pick {target} with {how}, then pinch",
                              "want": target, "start": previous})
                previous = target
    return tries


class Trial:
    def __init__(self, recognizer, sound, blocks, tries, label, on_done, save=append_row, rng=random):
        self.rec, self.sound, self.label, self.on_done, self.save = recognizer, sound, label, on_done, save
        self.rec.keep_awake = self.rec.awake = True
        self.tries, self.i = build_tries(blocks, tries, rng), -1
        self.hits, self.started, self.rest_until = 0, None, None
        self.selected, self.message, self.done = 1, "Get your hand in view", False

    @property
    def current(self):
        return self.tries[self.i] if 0 <= self.i < len(self.tries) else None

    def tick(self, now):
        if self.done:
            return
        if self.rest_until is None:
            self.rest_until = now + 4
        if self.started is None and now >= self.rest_until:
            self.i += 1
            if self.current is None:
                self.done = True
                self.message = f"Done: {self.hits} of {len(self.tries)}"
                self.on_done()
                return
            self.started = now
            self.selected = self.current.get("start", 1)
            self.rec.scroll_enabled = self.current["block"] == "browser"
            self.message = f"{self.i + 1} of {len(self.tries)}"
            self.sound("select")
        elif self.started is not None and now - self.started > TIMEOUT:
            self._finish("nothing", False, now)

    def on_event(self, event, value, now):
        if self.started is None or event in (WAKE, SLEEP):
            return
        got = event
        if event == "count":
            got = f"count {value}"
        elif event == SCROLL:
            got = "scroll up" if value > 0 else "scroll down"
        block, want = self.current["block"], self.current["want"]
        if block in ("count", "swipe"):
            if block == "count" and event == "count":
                self.selected = value
            elif block == "swipe" and event in (LEFT, RIGHT):
                self.selected = (self.selected - 1 + (1 if event == RIGHT else -1)) % 4 + 1
            elif event == PINCH:
                self._finish(f"session {self.selected}", self.selected == want, now)
            return
        self._finish(got, got == want, now)

    def _finish(self, got, hit, now):
        self.hits += hit
        self.save({"label": self.label, "block": self.current["block"], "prompt": self.current["prompt"],
                   "got": got, "hit": int(hit), "seconds": f"{now - self.started:.2f}"})
        self.sound("sent" if hit else "error")
        self.message = "Got it" if hit else f"Missed: saw {got}"
        self.started, self.rest_until = None, now + REST

    def shutdown(self):
        pass

    def view(self):
        t = self.current
        lines = []
        if t and self.started is not None and t["block"] in ("count", "swipe"):
            lines = [(f"Session {n}", n == self.selected) for n in (1, 2, 3, 4)]
        title = t["prompt"] if t and self.started is not None else ("Finished" if self.done else "Relax")
        return {"state": "awake" if self.started is not None else "asleep", "title": title,
                "lines": lines, "message": self.message}


class IdleTest:
    """Do anything except gesture. Every wake-up is a false trigger."""

    def __init__(self, recognizer, sound, minutes, label, on_done, save=append_row):
        self.rec, self.sound, self.seconds, self.label = recognizer, sound, minutes * 60, label
        self.on_done, self.save = on_done, save
        self.start = None
        self.wakes, self.others, self.left, self.done = 0, [], self.seconds, False

    def tick(self, now):
        self.start = self.start or now
        self.left = max(0, self.seconds - (now - self.start))
        if not self.left and not self.done:
            self.done = True
            self.save({"label": self.label, "block": "idle", "prompt": f"{self.seconds / 60:g} min",
                       "got": f"{self.wakes} wakes, {len(self.others)} actions",
                       "hit": int(self.wakes == 0), "seconds": f"{self.seconds:.0f}"})
            self.on_done()

    def on_event(self, event, value, now):
        if self.done or event == SLEEP:
            return
        if event == WAKE:
            self.wakes += 1
        elif event != SCROLL:
            self.others.append(event)

    def shutdown(self):
        pass

    def view(self):
        return {"state": "awake" if self.rec.awake else "asleep",
                "title": "Finished" if self.done else "Just walk normally", "lines": [],
                "message": f"{self.left:.0f}s left · {self.wakes} false wake-ups"}


def report(path=LOG):
    if not path.exists():
        return "No trials yet. Run: ./gesture trial --label standing"
    groups, idle = defaultdict(list), []
    with open(path) as f:
        for r in csv.DictReader(f):
            idle.append(r) if r["block"] == "idle" else groups[r["block"], r["label"]].append(r)
    out = [f"{'Method':<28}{'Label':<14}{'Hits':>9}{'Rate':>7}{'Median time':>13}"]
    for (block, label), rows in sorted(groups.items()):
        hits = [r for r in rows if r["hit"] == "1"]
        times = sorted(float(r["seconds"]) for r in hits)
        middle = f"{(times[len(times) // 2] + times[(len(times) - 1) // 2]) / 2:.1f}s" if times else "-"
        out.append(f"{BLOCKS.get(block, block):<28}{label:<14}{f'{len(hits)}/{len(rows)}':>9}"
                   f"{len(hits) / len(rows):>7.0%}{middle:>13}")
        misses = defaultdict(int)
        for r in rows:
            if r["hit"] != "1":
                misses[f"{r['prompt']} -> {r['got']}"] += 1
        for m, n in sorted(misses.items(), key=lambda x: -x[1])[:4]:
            out.append(f"    missed {n}x: {m}")
    for r in idle:
        out.append(f"Idle, {r['label']}, {r['prompt']}: {r['got']}")
    return "\n".join(out)
