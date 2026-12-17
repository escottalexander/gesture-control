"""Turn 21 MediaPipe hand landmarks into a named pose. Pure functions, no I/O."""
from dataclasses import dataclass
from math import hypot

NONE, PALM, FIST, THUMB, PINCH = "none", "palm", "fist", "thumb", "pinch"
ONE, TWO, THREE, FOUR = "one", "two", "three", "four"
COUNTS = {ONE: 1, TWO: 2, THREE: 3, FOUR: 4}

WRIST, THUMB_IP, THUMB_TIP, INDEX_MCP, INDEX_TIP, MIDDLE_MCP, PINKY_MCP = 0, 3, 4, 5, 8, 9, 17
FINGERS = [(5, 6, 8), (9, 10, 12), (13, 14, 16), (17, 18, 20)]  # mcp, pip, tip


@dataclass
class Hand:
    """Landmarks in aspect-corrected image units, mirrored so +x is the user's right. +y is down."""
    pts: list
    scale: float
    pose: str

    @property
    def center(self):
        # Palm base points: they barely move when fingers bend, unlike the fingertips.
        ids = (WRIST, INDEX_MCP, MIDDLE_MCP, PINKY_MCP)
        return (sum(self.pts[i][0] for i in ids) / 4, sum(self.pts[i][1] for i in ids) / 4)


def dist(a, b):
    return hypot(a[0] - b[0], a[1] - b[1])


def palm_scale(p):
    # The larger of palm length and (stretched) palm width, so tilting the hand matters less.
    return max(dist(p[WRIST], p[MIDDLE_MCP]), 1.3 * dist(p[INDEX_MCP], p[PINKY_MCP]), 1e-6)


def make_hand(landmarks, aspect, was_pinching=False):
    """landmarks: 21 (x, y) pairs normalized 0..1 from an unmirrored camera image."""
    pts = [((1 - x) * aspect, y) for x, y in landmarks]
    scale = palm_scale(pts)
    return Hand(pts, scale, classify(pts, scale, was_pinching))


def classify(p, scale, was_pinching=False):
    wrist = p[WRIST]
    extended = [dist(p[tip], wrist) > 1.12 * dist(p[pip], wrist) for _, pip, tip in FINGERS]
    curled = [dist(p[tip], wrist) < 1.0 * dist(p[pip], wrist) for _, pip, tip in FINGERS]

    # In a fist the thumb also sits near the index tip, but that tip is tucked in by the palm.
    gap = dist(p[THUMB_TIP], p[INDEX_TIP]) / scale
    index_reach = dist(p[INDEX_TIP], wrist) / scale
    if gap < (0.42 if was_pinching else 0.27) and index_reach > 1.1:
        return PINCH

    if all(curled):
        above_knuckles = (min(p[i][1] for i in (5, 9, 13, 17)) - p[THUMB_TIP][1]) / scale
        straight = p[THUMB_TIP][1] < p[THUMB_IP][1]
        return THUMB if above_knuckles > 0.35 and straight else FIST

    upright = p[MIDDLE_MCP][1] < wrist[1]
    if not upright:
        return NONE
    if all(extended):
        thumb_out = dist(p[THUMB_TIP], p[INDEX_MCP]) / scale > 0.55
        return PALM if thumb_out else FOUR
    for pattern, name in (([1, 0, 0, 0], ONE), ([1, 1, 0, 0], TWO), ([1, 1, 1, 0], THREE)):
        if all(extended[i] if want else not extended[i] for i, want in enumerate(pattern)):
            return name
    return NONE
