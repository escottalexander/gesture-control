// Draws the app icon: a raised hand as the tracked points the app sees, with a swipe arc.
// swift make-icon.swift out.png
import AppKit

let size: CGFloat = 1024
let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "icon.png"
let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size), pixelsHigh: Int(size), bitsPerSample: 8,
                           samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
let ctx = NSGraphicsContext.current!.cgContext
func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> NSColor {
    NSColor(srgbRed: CGFloat((hex >> 16) & 255) / 255, green: CGFloat((hex >> 8) & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: a)
}

// The tile: Apple's icon grid, 824 points with a continuous-looking corner.
let tile = NSRect(x: 100, y: 100, width: 824, height: 824)
let shape = NSBezierPath(roundedRect: tile, xRadius: 186, yRadius: 186)
NSGraphicsContext.saveGraphicsState()
let shadow = NSShadow(); shadow.shadowColor = rgb(0x000000, 0.35); shadow.shadowBlurRadius = 24; shadow.shadowOffset = NSSize(width: 0, height: -10)
shadow.set()
rgb(0x15201F).setFill(); shape.fill()
NSGraphicsContext.restoreGraphicsState()
NSGraphicsContext.saveGraphicsState()
shape.addClip()
NSGradient(starting: rgb(0x1E2E2C), ending: rgb(0x0F1716))!.draw(in: tile, angle: -90)
NSGraphicsContext.restoreGraphicsState()

// Hand landmarks in a unit box (y down), MediaPipe order: wrist, thumb, index, middle, ring, little.
let unit: [(CGFloat, CGFloat)] = [
    (0.50, 0.90),
    (0.37, 0.82), (0.27, 0.71), (0.20, 0.61), (0.15, 0.52),
    (0.38, 0.55), (0.36, 0.41), (0.35, 0.32), (0.345, 0.24),
    (0.50, 0.52), (0.50, 0.37), (0.50, 0.27), (0.50, 0.18),
    (0.615, 0.55), (0.635, 0.41), (0.645, 0.32), (0.65, 0.245),
    (0.71, 0.61), (0.75, 0.50), (0.77, 0.43), (0.785, 0.365),
]
let box = NSRect(x: 222, y: 168, width: 580, height: 660)
let pts = unit.map { NSPoint(x: box.minX + $0.0 * box.width, y: box.maxY - $0.1 * box.height) }
let bones = [(0,1),(1,2),(2,3),(3,4),(0,5),(5,6),(6,7),(7,8),(5,9),(9,10),(10,11),(11,12),(9,13),(13,14),(14,15),(15,16),(13,17),(0,17),(17,18),(18,19),(19,20)]

// The swipe: a soft arc across the fingertips.
let arc = NSBezierPath()
arc.move(to: NSPoint(x: 250, y: 752)); arc.curve(to: NSPoint(x: 790, y: 752), controlPoint1: NSPoint(x: 390, y: 868), controlPoint2: NSPoint(x: 650, y: 868))
arc.lineWidth = 22; arc.lineCapStyle = .round
rgb(0x5FD3B8, 0.28).setStroke(); arc.stroke()
let head = NSBezierPath()
head.move(to: NSPoint(x: 748, y: 800)); head.line(to: NSPoint(x: 792, y: 750)); head.line(to: NSPoint(x: 728, y: 738))
head.lineWidth = 22; head.lineCapStyle = .round; head.lineJoinStyle = .round
head.stroke()

let line = NSBezierPath()
for (a, b) in bones { line.move(to: pts[a]); line.line(to: pts[b]) }
line.lineWidth = 26; line.lineCapStyle = .round; line.lineJoinStyle = .round
rgb(0xE9F3F0).setStroke(); line.stroke()
for (i, p) in pts.enumerated() {
    let tip = [4, 8, 12, 16, 20].contains(i)
    let r: CGFloat = tip ? 30 : 21
    (tip ? rgb(0x5FD3B8) : rgb(0xE9F3F0)).setFill()
    NSBezierPath(ovalIn: NSRect(x: p.x - r, y: p.y - r, width: 2 * r, height: 2 * r)).fill()
    if !tip { rgb(0x15201F).setFill(); NSBezierPath(ovalIn: NSRect(x: p.x - 9, y: p.y - 9, width: 18, height: 18)).fill() }
}
NSGraphicsContext.current = nil
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
