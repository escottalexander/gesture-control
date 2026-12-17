"""Small click-through panel that floats above every app and shows what gesture control sees."""
import objc
from AppKit import (NSBackingStoreBuffered, NSBezierPath, NSColor, NSFont, NSFontAttributeName,
                    NSForegroundColorAttributeName, NSMakeRect, NSPanel, NSScreen, NSStatusWindowLevel,
                    NSView, NSWindowCollectionBehaviorCanJoinAllSpaces,
                    NSWindowCollectionBehaviorFullScreenAuxiliary, NSWindowCollectionBehaviorStationary,
                    NSWindowStyleMaskBorderless, NSWindowStyleMaskNonactivatingPanel,
                    NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSLineBreakByTruncatingTail,
                    NSLineBreakByWordWrapping)
from Foundation import NSString

W, PAD, CAM_W, CAM_H = 460, 14, 120, 90
BONES = [(0, 1), (1, 2), (2, 3), (3, 4), (0, 5), (5, 6), (6, 7), (7, 8), (5, 9), (9, 10), (10, 11),
         (11, 12), (9, 13), (13, 14), (14, 15), (15, 16), (13, 17), (17, 18), (18, 19), (19, 20), (0, 17)]
COLORS = {"asleep": (0.55, 0.55, 0.6), "awake": (0.3, 0.85, 0.5), "recording": (1.0, 0.3, 0.3),
          "busy": (1.0, 0.75, 0.25), "error": (1.0, 0.3, 0.3)}


def color(rgb, a=1.0):
    return NSColor.colorWithSRGBRed_green_blue_alpha_(*rgb, a)


def draw_text(text, x, y, w, h, size, rgb=(1, 1, 1), weight=0.0, wrap=False):
    style = NSMutableParagraphStyle.alloc().init()
    style.setLineBreakMode_(NSLineBreakByWordWrapping if wrap else NSLineBreakByTruncatingTail)
    NSString.stringWithString_(text).drawInRect_withAttributes_(NSMakeRect(x, y, w, h), {
        NSFontAttributeName: NSFont.systemFontOfSize_weight_(size, weight),
        NSForegroundColorAttributeName: color(rgb), NSParagraphStyleAttributeName: style})


def height_for(view):
    return max(CAM_H + 2 * PAD, 2 * PAD + 34 + sum(line_height(t) for t, _ in view["lines"]) + 40)


def line_height(text):
    return 66 if text.startswith("“") else 24


class HudView(NSView):
    def isFlipped(self):
        return True

    @objc.python_method
    def show(self, view, hand, aspect):
        self.view, self.hand, self.aspect = view, hand, aspect
        self.setNeedsDisplay_(True)

    def drawRect_(self, _):
        view = getattr(self, "view", None)
        if view is None:
            return
        b, accent = self.bounds(), COLORS[view["state"]]
        box = NSBezierPath.bezierPathWithRoundedRect_xRadius_yRadius_(b, 16, 16)
        color((0.07, 0.07, 0.09), 0.92).setFill()
        box.fill()
        self.drawHand(accent)
        x, y, w = PAD * 2 + CAM_W, PAD, W - CAM_W - 3 * PAD
        color(accent).setFill()
        NSBezierPath.bezierPathWithOvalInRect_(NSMakeRect(x, y + 7, 11, 11)).fill()
        draw_text(view["title"], x + 18, y, w - 18, 28, 19, weight=0.4)
        y += 34
        for text, selected in view["lines"]:
            h = line_height(text)
            if selected:
                color(accent, 0.25).setFill()
                NSBezierPath.bezierPathWithRoundedRect_xRadius_yRadius_(
                    NSMakeRect(x - 5, y - 1, w + 8, h - 1), 6, 6).fill()
            draw_text(text, x, y, w, h - 2, 15, weight=0.3 if selected else 0.0, wrap=h > 24)
            y += h
        draw_text(view["message"], x, y + 2, w, 38, 13, rgb=(0.78, 0.78, 0.83), wrap=True)

    @objc.python_method
    def drawHand(self, accent):
        """A line drawing of your hand, so you can see whether it is in frame."""
        color((1, 1, 1), 0.07).setFill()
        NSBezierPath.bezierPathWithRoundedRect_xRadius_yRadius_(
            NSMakeRect(PAD, PAD, CAM_W, CAM_H), 8, 8).fill()
        if self.hand is None:
            draw_text("no hand", PAD + 34, PAD + 37, 80, 18, 12, rgb=(0.5, 0.5, 0.55))
            return
        pts = [(PAD + min(max(x / self.aspect, 0), 1) * CAM_W, PAD + min(max(y, 0), 1) * CAM_H)
               for x, y in self.hand.pts]
        path = NSBezierPath.bezierPath()
        path.setLineWidth_(2)
        for a, c in BONES:
            path.moveToPoint_(pts[a])
            path.lineToPoint_(pts[c])
        color(accent).setStroke()
        path.stroke()
        draw_text(self.hand.pose, PAD + 6, PAD + CAM_H - 18, CAM_W, 16, 11, rgb=(0.85, 0.85, 0.9))


class Hud:
    def __init__(self, centered=False):
        self.centered = centered
        self.panel = NSPanel.alloc().initWithContentRect_styleMask_backing_defer_(
            NSMakeRect(0, 0, W, 120), NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel,
            NSBackingStoreBuffered, False)
        self.panel.setLevel_(NSStatusWindowLevel)
        self.panel.setOpaque_(False)
        self.panel.setBackgroundColor_(NSColor.clearColor())
        self.panel.setIgnoresMouseEvents_(True)
        self.panel.setHidesOnDeactivate_(False)
        self.panel.setCollectionBehavior_(NSWindowCollectionBehaviorCanJoinAllSpaces
                                          | NSWindowCollectionBehaviorFullScreenAuxiliary
                                          | NSWindowCollectionBehaviorStationary)
        self.view = HudView.alloc().initWithFrame_(NSMakeRect(0, 0, W, 120))
        self.panel.setContentView_(self.view)

    def show(self, view, hand=None, aspect=4 / 3):
        h = height_for(view)
        area = NSScreen.mainScreen().visibleFrame()
        right = area.origin.x + area.size.width
        x = area.origin.x + (area.size.width - W) / 2 if self.centered else right - W - 16
        y = area.origin.y + area.size.height - h - 16
        self.panel.setFrame_display_(NSMakeRect(x, y, W, h), False)
        self.view.show(view, hand, aspect)
        self.panel.orderFrontRegardless()
