// Draws the app icon and writes it as a 1024 px PNG.
//
//   swift scripts/make-icon.swift <output.png>
//
// `scripts/bundle-macos.sh` does not run this; it uses the checked-in
// `resources/AppIcon.icns`. Run `scripts/make-icon.sh` after changing the
// drawing to regenerate that file.

import AppKit

let side: CGFloat = 1024
guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write(Data("usage: make-icon.swift <output.png>\n".utf8))
    exit(2)
}

guard
    let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(side), pixelsHigh: Int(side),
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
    let context = NSGraphicsContext(bitmapImageRep: bitmap)
else {
    fatalError("cannot create the drawing surface")
}
NSGraphicsContext.current = context

// The plate: macOS icons sit in an 824 px rounded square with a soft shadow.
let plate = NSRect(x: 100, y: 100, width: 824, height: 824)
let platePath = NSBezierPath(roundedRect: plate, xRadius: 185, yRadius: 185)

let shadow = NSShadow()
shadow.shadowColor = NSColor.black.withAlphaComponent(0.28)
shadow.shadowOffset = NSSize(width: 0, height: -12)
shadow.shadowBlurRadius = 28
NSGraphicsContext.saveGraphicsState()
shadow.set()
NSColor.white.setFill()
platePath.fill()
NSGraphicsContext.restoreGraphicsState()

NSGradient(colors: [
    NSColor(calibratedRed: 0.13, green: 0.47, blue: 0.93, alpha: 1),
    NSColor(calibratedRed: 0.03, green: 0.31, blue: 0.76, alpha: 1),
])!.draw(in: platePath, angle: -90)

// The Markdown mark: an "M" and a downward arrow, in white.
NSColor.white.setFill()
let stroke: CGFloat = 78
let top: CGFloat = 690
let bottom: CGFloat = 334

let letter = NSBezierPath()
letter.move(to: NSPoint(x: 236, y: bottom))
letter.line(to: NSPoint(x: 236, y: top))
letter.line(to: NSPoint(x: 236 + stroke, y: top))
letter.line(to: NSPoint(x: 400, y: 500))
letter.line(to: NSPoint(x: 564 - stroke, y: top))
letter.line(to: NSPoint(x: 564, y: top))
letter.line(to: NSPoint(x: 564, y: bottom))
letter.line(to: NSPoint(x: 564 - stroke, y: bottom))
letter.line(to: NSPoint(x: 564 - stroke, y: 560))
letter.line(to: NSPoint(x: 400, y: 384))
letter.line(to: NSPoint(x: 236 + stroke, y: 560))
letter.line(to: NSPoint(x: 236 + stroke, y: bottom))
letter.close()
letter.fill()

let arrow = NSBezierPath()
let arrowX: CGFloat = 706
arrow.move(to: NSPoint(x: arrowX - stroke / 2, y: top))
arrow.line(to: NSPoint(x: arrowX + stroke / 2, y: top))
arrow.line(to: NSPoint(x: arrowX + stroke / 2, y: 500))
arrow.line(to: NSPoint(x: arrowX + 112, y: 500))
arrow.line(to: NSPoint(x: arrowX, y: bottom))
arrow.line(to: NSPoint(x: arrowX - 112, y: 500))
arrow.line(to: NSPoint(x: arrowX - stroke / 2, y: 500))
arrow.close()
arrow.fill()

context.flushGraphics()
guard let png = bitmap.representation(using: .png, properties: [:]) else {
    fatalError("cannot encode the PNG")
}
try png.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
