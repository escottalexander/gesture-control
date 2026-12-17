"""Turn a stream of hands into gesture events. No I/O; time is passed in, so it is easy to test."""
from collections import deque

from .poses import COUNTS, FIST, FOUR, NONE, PALM, PINCH, THUMB, TWO, dist

WAKE, SLEEP, SCROLL = "wake", "sleep", "scroll"
LEFT, RIGHT, UP, DOWN = "swipe left", "swipe right", "swipe up", "swipe down"
OPPOSITE = {LEFT: RIGHT, RIGHT: LEFT, UP: DOWN, DOWN: UP}
GRACE = 0.12  # a pose may flicker this long without losing its hold
BLUR_GRACE = 0.25  # fast swipes blur an open hand, so it may be unreadable for longer
OPEN_HAND = (PALM, FOUR)  # the thumb often looks tucked in mid-swipe


class Recognizer:
    def __init__(self, timing, motion):
        self.t, self.m = timing, motion
        self.awake = False
        self.keep_awake = False        # trial mode
        self.recording = False         # only pinch and fist count while recording
        self.scroll_enabled = False    # two fingers scroll in the browser, and count in Ghostex
        self.last_activity = 0.0
        self.recording_since = 0.0
        self._reset_hand()
        self._blocked = {}

    def _reset_hand(self):
        self.pose, self.pose_since, self.pose_seen, self.fired = NONE, 0.0, 0.0, False
        self.trail = deque()
        self.still_since = None
        self.settled = False
        self.pending_vertical = None
        self.scroll_anchor = None
        self.last_hand = None

    def set_recording(self, on, now):
        self.recording, self.recording_since = on, now
        self.last_activity = now

    def update(self, hand, now):
        """Return a list of (event, value) for this frame."""
        events = []
        if hand is None:
            # Lowering your hand out of view must never finish a downward swipe.
            if self.last_hand is not None and now - self.last_hand > 0.15:
                self._reset_hand()
        else:
            self.last_hand = now
            self._track_pose(hand.pose, now)
            events += self._held_pose(hand, now)
            if self.awake and not self.recording:
                events += self._swipe(hand, now)
                events += self._scroll(hand, now)
        if any(e not in (SLEEP,) for e, _ in events):
            self.last_activity = now
        if (self.awake and not self.recording and not self.keep_awake
                and now - self.last_activity > self.t["awake_for"]):
            self.awake = False
            events.append((SLEEP, None))
        return events

    def _track_pose(self, pose, now):
        if pose == self.pose:
            self.pose_seen = now
        elif self.pose == NONE or now - self.pose_seen > (
                BLUR_GRACE if pose == NONE and self.pose in OPEN_HAND else GRACE):
            self.pose, self.pose_since, self.pose_seen, self.fired = pose, now, now, False

    def _held_pose(self, hand, now):
        pose, held = self.pose, now - self.pose_since
        if self.fired or hand.pose != pose:
            return []

        def fire(event, value=None):
            self.fired = True
            return [(event, value)]

        if self.recording:
            if pose == PINCH and held >= self.t["pinch_hold"] \
                    and now - self.recording_since >= self.t["min_recording"]:
                return fire(PINCH)
            if pose == FIST and held >= self.t["fist_hold"]:
                return fire(FIST)
            return []
        if not self.awake:
            # Check stillness every frame: it needs the recent positions, not just this one.
            if pose == PALM and self._is_still(hand, now) and held >= self.t["wake_hold"]:
                self.awake = True
                return fire(WAKE)
            return []
        if pose == PINCH and held >= self.t["pinch_hold"]:
            return fire(PINCH)
        if pose == FIST and held >= self.t["fist_hold"]:
            return fire(FIST)
        if pose == THUMB and held >= self.t["thumb_hold"]:
            return fire(THUMB)
        if pose in COUNTS and not (pose == TWO and self.scroll_enabled) \
                and held >= self.t["count_hold"]:
            return fire("count", COUNTS[pose])
        return []

    def _is_still(self, hand, now):
        self._remember(hand, now)
        xs, ys = [s[1] for s in self.trail], [s[2] for s in self.trail]
        return max(max(xs) - min(xs), max(ys) - min(ys)) < 0.5 * hand.scale

    def _remember(self, hand, now):
        self.trail.append((now, *hand.center))
        while now - self.trail[0][0] > self.t_window:
            self.trail.popleft()

    @property
    def t_window(self):
        return self.m["swipe_window"]

    def _speed(self, hand, now):
        """Palm lengths per second over the last ~100 ms."""
        recent = [s for s in self.trail if now - s[0] <= 0.12]
        if len(recent) < 2 or recent[-1][0] == recent[0][0]:
            return 0.0
        return dist(recent[0][1:], recent[-1][1:]) / hand.scale / (recent[-1][0] - recent[0][0])

    def _swipe(self, hand, now):
        if self.pose not in OPEN_HAND:
            self.trail.clear()
            self.still_since, self.settled, self.pending_vertical = None, False, None
            return []
        self._remember(hand, now)
        slow = self._speed(hand, now) < 1.2
        self.still_since = (self.still_since or now) if slow else None
        rested = self.still_since is not None and now - self.still_since >= 0.12

        # Up/down wait until the hand stops while still in view, because dropping your
        # arm looks exactly like a downward swipe until the hand leaves the frame.
        if self.pending_vertical:
            if rested:
                swipe, self.pending_vertical = self.pending_vertical, None
                if hand.pts[0][1] > 1.0 or hand.center[1] > 0.95:  # sliding out of the bottom
                    self.trail.clear()
                    return []
                return self._emit_swipe(swipe, now)
            return []
        if not self.settled:
            self.settled = rested
            if not rested:
                return []

        _, x0, y0 = self.trail[0]
        x, y = hand.center
        dx, dy = (x - x0) / hand.scale, (y - y0) / hand.scale
        need = self.m["swipe_distance"]
        if abs(dx) >= need and abs(dx) > 1.6 * abs(dy):
            return self._emit_swipe(RIGHT if dx > 0 else LEFT, now)
        if abs(dy) >= need and abs(dy) > 1.6 * abs(dx):
            swipe = DOWN if dy > 0 else UP
            if now >= self._blocked.get(swipe, 0):
                self.pending_vertical = swipe
        return []

    def _emit_swipe(self, swipe, now):
        if now < self._blocked.get(swipe, 0):
            return []
        self.trail.clear()
        self.settled, self.still_since = False, None
        self._blocked[OPPOSITE[swipe]] = now + self.m["swipe_cooldown"]
        return [(swipe, None)]

    def _scroll(self, hand, now):
        """Works like a joystick: raise your hand above where you started to scroll up."""
        if not (self.scroll_enabled and self.pose == TWO):
            self.scroll_anchor = None
            return []
        if now - self.pose_since < self.t["scroll_hold"]:
            return []
        y = hand.center[1]
        if self.scroll_anchor is None:
            self.scroll_anchor = y
        offset = (self.scroll_anchor - y) / hand.scale
        dead = self.m["scroll_deadzone"]
        if abs(offset) <= dead:
            self.last_activity = now
            return []
        return [(SCROLL, (abs(offset) - dead) * (1 if offset > 0 else -1))]
