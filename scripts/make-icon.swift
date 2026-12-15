// Draws the app icon.
//
//   swift scripts/make-icon.swift <output.png>            macOS, 1024 px
//   swift scripts/make-icon.swift --windows <output.ico>  Windows, every size
//
// Neither `scripts/bundle-macos.sh` nor the Windows build runs this; they
// use the checked-in `resources/AppIcon.icns` and `resources/AppIcon.ico`.
// Run `scripts/make-icon.sh` after changing the drawing to regenerate both.
//
// The icon is "疾光 · 光标" (2026-12-15), chosen by the user from six
// drafts: a white text caret on a deep indigo plate, three rainbow streaks
// trailing to its left, and a small star at its upper right. The same
// drawing as an SVG is on the design canvas the drafts were shown on; the
// numbers here are its numbers, with y turned upside down (AppKit counts
// from the bottom).

import AppKit

/// Where the plate sits. macOS gives every icon the same frame: an 824 px
/// rounded square in the 1024 canvas, with room around it for a shadow.
/// Windows puts no frame around icons and an icon fills its square, so
/// there the plate grows to 928 px and has no shadow.
enum Layout {
    case macOS
    case windows
}

/// The sizes Windows asks an icon file for, between 100 % and 200 %
/// scaling: the title bar and small icons (16, 20), the taskbar (24, 32,
/// 40), Explorer (48, 64), and large icons, scaled down from 256 for the
/// sizes in between.
let windowsSizes = [16, 20, 24, 32, 40, 48, 64, 256]

/// A color written as it is on the web, `0xRRGGBB`.
func color(_ hex: UInt32, alpha: CGFloat = 1) -> NSColor {
    NSColor(
        srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
        green: CGFloat((hex >> 8) & 0xFF) / 255,
        blue: CGFloat(hex & 0xFF) / 255,
        alpha: alpha)
}

/// A rectangle whose ends are half circles, from its lower left corner: the
/// ends of its long sides, standing or lying.
func pill(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat) -> NSBezierPath {
    let radius = min(width, height) / 2
    return NSBezierPath(
        roundedRect: NSRect(x: x, y: y, width: width, height: height),
        xRadius: radius, yRadius: radius)
}

/// Draws the icon on the 1024 grid into the current graphics context.
func drawIcon(_ layout: Layout) {
    let plate = NSBezierPath(
        roundedRect: NSRect(x: 100, y: 100, width: 824, height: 824), xRadius: 185, yRadius: 185)
    if layout == .macOS {
        // A shadow's offset and blur are in pixels, not on the grid: right
        // for the 1024 px picture this layout is drawn at.
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.25)
        shadow.shadowOffset = NSSize(width: 0, height: -14)
        shadow.shadowBlurRadius = 32
        NSGraphicsContext.saveGraphicsState()
        shadow.set()
        color(0x17163D).setFill()
        plate.fill()
        NSGraphicsContext.restoreGraphicsState()
    }

    // Deep indigo, lighter at the top.
    NSGradient(colors: [color(0x3B3A8F), color(0x17163D)])!.draw(in: plate, angle: -90)

    // Three streaks trailing the caret, each fading in from the left: pink,
    // amber and green, the colors of the live view's editing block.
    for (x, y, width, hue) in [
        (CGFloat(250), CGFloat(588), CGFloat(300), UInt32(0xF472B6)),
        (190, 490, 360, 0xFBBF24),
        (290, 392, 260, 0x34D399),
    ] {
        NSGradient(colors: [color(hue, alpha: 0), color(hue)])!
            .draw(in: pill(x, y, width, 44), angle: 0)
    }

    // The caret: a stem and its two serifs, in white.
    NSColor.white.setFill()
    pill(596, 300, 64, 424).fill()
    pill(532, 688, 192, 52).fill()
    pill(532, 284, 192, 52).fill()

    // A four-pointed star at the upper right.
    let star = NSBezierPath()
    star.move(to: NSPoint(x: 800, y: 814))
    star.curve(to: NSPoint(x: 862, y: 752), controlPoint1: NSPoint(x: 807, y: 773), controlPoint2: NSPoint(x: 821, y: 759))
    star.curve(to: NSPoint(x: 800, y: 690), controlPoint1: NSPoint(x: 821, y: 745), controlPoint2: NSPoint(x: 807, y: 731))
    star.curve(to: NSPoint(x: 738, y: 752), controlPoint1: NSPoint(x: 793, y: 731), controlPoint2: NSPoint(x: 779, y: 745))
    star.curve(to: NSPoint(x: 800, y: 814), controlPoint1: NSPoint(x: 779, y: 759), controlPoint2: NSPoint(x: 793, y: 773))
    star.close()
    color(0xFDE68A).setFill()
    star.fill()
}

/// The icon as a square picture `side` pixels wide, in sRGB, drawn from
/// its shapes at that size rather than scaled down from a larger one.
func render(_ layout: Layout, side: Int) -> CGContext {
    guard
        let space = CGColorSpace(name: CGColorSpace.sRGB),
        let context = CGContext(
            data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
            space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else {
        fatalError("cannot create the drawing surface")
    }
    let scale = CGFloat(side) / 1024
    context.scaleBy(x: scale, y: scale)
    if layout == .windows {
        // The plate from 824 px to 928, about the middle.
        let grow: CGFloat = 928 / 824
        context.translateBy(x: 512, y: 512)
        context.scaleBy(x: grow, y: grow)
        context.translateBy(x: -512, y: -512)
    }
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    drawIcon(layout)
    NSGraphicsContext.current = nil
    return context
}

func png(_ context: CGContext) -> Data {
    guard
        let image = context.makeImage(),
        let data = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
    else {
        fatalError("cannot encode the PNG")
    }
    return data
}

/// Numbers the way Windows' files store them, least significant byte first.
func littleEndian<T: FixedWidthInteger>(_ values: T...) -> Data {
    var data = Data()
    for value in values {
        withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) }
    }
    return data
}

/// Undoes the context's premultiplied alpha: a bitmap in an icon file has
/// its colors as they are.
func straight(_ value: UInt8, alpha: UInt8) -> UInt8 {
    alpha == 0 ? 0 : UInt8(min(255, (Int(value) * 255 + Int(alpha) / 2) / Int(alpha)))
}

/// One picture as a Windows bitmap: a header, the colors (blue, green, red,
/// alpha) from the bottom row up, then the one-bit mask of what is
/// transparent, for whatever still reads that instead of the alpha.
func bitmap(_ context: CGContext) -> Data {
    let side = context.width
    guard let pixels = context.data?.assumingMemoryBound(to: UInt8.self) else {
        fatalError("the drawing has no pixels")
    }
    let maskRow = (side + 31) / 32 * 4
    var colors = Data(capacity: side * side * 4)
    var mask = Data(count: maskRow * side)
    for row in 0..<side {
        // The context's first row is the top one.
        let line = pixels + (side - 1 - row) * context.bytesPerRow
        for column in 0..<side {
            let red = line[column * 4], green = line[column * 4 + 1]
            let blue = line[column * 4 + 2], alpha = line[column * 4 + 3]
            colors.append(contentsOf: [
                straight(blue, alpha: alpha), straight(green, alpha: alpha),
                straight(red, alpha: alpha), alpha,
            ])
            if alpha == 0 {
                mask[row * maskRow + column / 8] |= 0x80 >> UInt8(column % 8)
            }
        }
    }
    // The height counts the colors and the mask, one above the other.
    var header = littleEndian(UInt32(40), UInt32(side), UInt32(side * 2))
    header.append(littleEndian(UInt16(1), UInt16(32)))
    header.append(littleEndian(UInt32(0), UInt32(colors.count + mask.count), 0, 0, 0, 0))
    return header + colors + mask
}

/// Windows' icon file: a directory, then the pictures. The 256 px one is a
/// PNG and the smaller ones are bitmaps, as Windows' own tools write them.
func icon(sizes: [Int]) -> Data {
    var directory = littleEndian(UInt16(0), UInt16(1), UInt16(sizes.count))
    var pictures = Data()
    var offset = 6 + 16 * sizes.count
    for side in sizes {
        let context = render(.windows, side: side)
        let picture = side == 256 ? png(context) : bitmap(context)
        // Width and height in a byte each, where 0 stands for 256; no
        // palette; one plane of 32 bits a pixel.
        let edge = UInt8(side == 256 ? 0 : side)
        directory.append(contentsOf: [edge, edge, 0, 0])
        directory.append(littleEndian(UInt16(1), UInt16(32)))
        directory.append(littleEndian(UInt32(picture.count), UInt32(offset)))
        offset += picture.count
        pictures.append(picture)
    }
    return directory + pictures
}

let arguments = Array(CommandLine.arguments.dropFirst())
switch arguments.count {
case 1:
    try png(render(.macOS, side: 1024)).write(to: URL(fileURLWithPath: arguments[0]))
case 2 where arguments[0] == "--windows":
    try icon(sizes: windowsSizes).write(to: URL(fileURLWithPath: arguments[1]))
default:
    FileHandle.standardError.write(
        Data("usage: make-icon.swift <output.png> | --windows <output.ico>\n".utf8))
    exit(2)
}
