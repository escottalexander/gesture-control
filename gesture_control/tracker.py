"""Camera (or video file) -> MediaPipe -> Hand objects, on a background thread."""
import os
import threading
import time
from pathlib import Path

# We ask for camera permission ourselves; OpenCV can only do it from the main thread.
os.environ.setdefault("OPENCV_AVFOUNDATION_SKIP_AUTH", "1")
import cv2
import mediapipe as mp
from mediapipe.tasks import python as mp_tasks
from mediapipe.tasks.python import vision

from .poses import PINCH, dist, make_hand

MODEL = Path(__file__).parent.parent / "models" / "hand_landmarker.task"


def make_landmarker(mode=vision.RunningMode.VIDEO):
    return vision.HandLandmarker.create_from_options(vision.HandLandmarkerOptions(
        base_options=mp_tasks.BaseOptions(model_asset_path=str(MODEL)),
        running_mode=mode, num_hands=2,
        min_hand_detection_confidence=0.6, min_hand_presence_confidence=0.6,
        min_tracking_confidence=0.6))


def to_image(frame_bgr):
    return mp.Image(image_format=mp.ImageFormat.SRGB, data=cv2.cvtColor(frame_bgr, cv2.COLOR_BGR2RGB))


def choose_hand(result, aspect, previous):
    """Follow the hand we were already following; otherwise take the biggest (nearest) one."""
    pinching = previous is not None and previous.pose == PINCH
    hands = [make_hand([(p.x, p.y) for p in lm], aspect, pinching) for lm in result.hand_landmarks]
    if not hands:
        return None
    if previous is not None:
        nearest = min(hands, key=lambda h: dist(h.center, previous.center))
        if dist(nearest.center, previous.center) < 1.5 * previous.scale:
            return nearest
    return max(hands, key=lambda h: h.scale)


class Tracker(threading.Thread):
    def __init__(self, camera, on_hand, on_error, video=None):
        super().__init__(daemon=True)
        self.camera, self.on_hand, self.on_error, self.video = camera, on_hand, on_error, video
        self.stopping = threading.Event()
        self.fps = 0.0

    def run(self):
        try:
            self._loop()
        except Exception as e:
            if not self.stopping.is_set():
                self.on_error(f"Tracking stopped: {e}")

    def _loop(self):
        if self.video:
            cap = cv2.VideoCapture(str(self.video))
        else:
            cap = cv2.VideoCapture(self.camera["index"], cv2.CAP_AVFOUNDATION)
            cap.set(cv2.CAP_PROP_FRAME_WIDTH, self.camera["width"])
            cap.set(cv2.CAP_PROP_FRAME_HEIGHT, self.camera["height"])
        if not cap.isOpened():
            raise RuntimeError("couldn't open the camera")
        start, last_ms, misses, previous = time.monotonic(), -1, 0, None
        try:
            with make_landmarker() as landmarker:
                while not self.stopping.is_set():
                    ok, frame = cap.read()
                    if not ok:
                        misses += 1
                        if self.video or misses > 50:
                            raise RuntimeError("no more frames from the camera")
                        time.sleep(0.05)
                        continue
                    misses = 0
                    if self.video:
                        time.sleep(1 / 30)  # play files at roughly camera speed
                    now = time.monotonic()
                    ms = max(last_ms + 1, int((now - start) * 1000))
                    if last_ms >= 0:
                        self.fps = 0.9 * self.fps + 0.1 * 1000 / (ms - last_ms)
                    last_ms = ms
                    result = landmarker.detect_for_video(to_image(frame), ms)
                    aspect = frame.shape[1] / frame.shape[0]
                    hand = choose_hand(result, aspect, previous)
                    previous = hand
                    self.on_hand(hand, aspect, now)
        finally:
            cap.release()

    def stop(self):
        self.stopping.set()
