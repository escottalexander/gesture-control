"""Hand-drawn landmarks for tests: an upright hand with any set of fingers up."""
from gesture_control.poses import make_hand

ASPECT = 4 / 3


def hand(fingers="", x=0.5, y=0.6, size=0.2, pinch=False, thumb_up=False, was_pinching=False):
    """fingers: letters from t,i,m,r,p that are extended. x,y: palm position as the user sees it."""
    pts = {0: (0, 0.5)}
    for n, (letter, dx) in enumerate(zip("imrp", (-0.3, -0.1, 0.1, 0.3))):
        base = 5 + 4 * n
        ys = (-0.5, -0.9, -1.15, -1.4) if letter in fingers else (-0.5, -0.75, -0.4, -0.2)
        for k, dy in enumerate(ys):
            pts[base + k] = (dx, dy)
    thumb = ((-0.3, 0.3), (-0.5, 0.1), (-0.75, -0.1), (-1.0, -0.3)) if "t" in fingers else \
            ((-0.3, 0.3), (-0.4, 0.1), (-0.3, -0.1), (-0.1, -0.2))
    if thumb_up:
        thumb = ((-0.3, 0.1), (-0.4, -0.4), (-0.4, -0.9), (-0.4, -1.3))
    for k, p in enumerate(thumb):
        pts[1 + k] = p
    if pinch:
        pts[6], pts[7], pts[8] = (-0.45, -0.85), (-0.6, -0.9), (-0.65, -0.75)
        pts[3], pts[4] = (-0.6, -0.4), (-0.65, -0.68)
    marks = [(1 - (x + pts[i][0] * size / ASPECT), y + pts[i][1] * size) for i in range(21)]
    return make_hand(marks, ASPECT, was_pinching)


PALM = "timrp"
