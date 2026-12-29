// Draws Dhvani's icon in the kalamkari style of design/ (black pen lines, natural dyes,
// never blue) and packs it into an .icns file. Leaf, petal and bud shapes are the ones in
// design/kalam.py. Nothing is downloaded.
//
// usage: swift assets/mac/make-icon.swift [output.icns]   (default: assets/mac/Dhvani.icns)
//        ICON_PREVIEW=<folder> also keeps the PNG files there.

import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let space = CGColorSpace(name: CGColorSpace.sRGB)!
func dye(_ hex: UInt32) -> CGColor {
    CGColor(colorSpace: space, components: [
        CGFloat((hex >> 16) & 0xff) / 255, CGFloat((hex >> 8) & 0xff) / 255, CGFloat(hex & 0xff) / 255, 1,
    ])!
}
let ink = dye(0x231713), madder = dye(0x9b2a1f), yellow = dye(0xe2a32b)
let green = dye(0x66703a), cotton = dye(0xf1dfba), paper = dye(0xfcf5e4)

func shape(_ c: CGContext, _ path: CGPath, fill: CGColor?, stroke: CGFloat) {
    if let fill {
        c.addPath(path)
        c.setFillColor(fill)
        c.fillPath()
    }
    if stroke > 0 {
        c.addPath(path)
        c.setStrokeColor(ink)
        c.setLineWidth(stroke)
        c.strokePath()
    }
}

func leaf(_ c: CGContext, at: CGPoint, degrees: CGFloat, length: CGFloat, fill: CGColor, flip: CGFloat, stroke: CGFloat, veins: Bool) {
    c.saveGState()
    c.translateBy(x: at.x, y: at.y)
    c.rotate(by: degrees * .pi / 180)
    func q(_ u: CGFloat, _ v: CGFloat) -> CGPoint { CGPoint(x: u * length, y: v * length * flip) }
    let w: CGFloat = 0.34
    let outline = CGMutablePath()
    outline.move(to: .zero)
    outline.addCurve(to: q(1, -0.1), control1: q(0.18, -w), control2: q(0.62, -w * 1.15))
    outline.addCurve(to: .zero, control1: q(0.82, w * 0.35), control2: q(0.4, w * 0.95))
    outline.closeSubpath()
    shape(c, outline, fill: fill, stroke: stroke)
    if veins {
        let ribs = CGMutablePath()
        ribs.move(to: .zero)
        ribs.addQuadCurve(to: q(0.86, -0.09), control: q(0.5, -0.02))
        for u in [0.26, 0.42, 0.58] as [CGFloat] {
            ribs.move(to: q(u, -0.03))
            ribs.addLine(to: q(u + 0.12, -w * 0.55))
            ribs.move(to: q(u, -0.02))
            ribs.addLine(to: q(u + 0.13, w * 0.36))
        }
        shape(c, ribs, fill: nil, stroke: stroke * 0.62)
    }
    c.restoreGState()
}

func petals(_ c: CGContext, count: Int, r: CGFloat, r0: CGFloat, w: CGFloat, fill: CGColor, stroke: CGFloat) {
    for i in 0..<count {
        c.saveGState()
        c.rotate(by: CGFloat(i) * 2 * .pi / CGFloat(count))
        let p = CGMutablePath()
        p.move(to: CGPoint(x: r0, y: 0))
        p.addCurve(to: CGPoint(x: r, y: 0), control1: CGPoint(x: r0 + (r - r0) * 0.3, y: -w), control2: CGPoint(x: r * 0.92, y: -w))
        p.addCurve(to: CGPoint(x: r0, y: 0), control1: CGPoint(x: r * 0.92, y: w), control2: CGPoint(x: r0 + (r - r0) * 0.3, y: w))
        shape(c, p, fill: fill, stroke: stroke)
        c.restoreGState()
    }
}

func circle(_ c: CGContext, at: CGPoint, r: CGFloat, fill: CGColor, stroke: CGFloat) {
    shape(c, CGPath(ellipseIn: CGRect(x: at.x - r, y: at.y - r, width: 2 * r, height: 2 * r), transform: nil), fill: fill, stroke: stroke)
}

/// Everything is drawn on a 1024-point grid with the origin at the top left.
func draw(size: Int) -> CGImage {
    let c = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    c.translateBy(x: 0, y: CGFloat(size))
    c.scaleBy(x: CGFloat(size) / 1024, y: -CGFloat(size) / 1024)
    c.setLineJoin(.round)
    c.setLineCap(.round)

    // Small sizes keep only the shapes that survive: thicker lines, no veins or dots.
    let small = size <= 48
    let pen: CGFloat = small ? 30 : 15

    let tile = CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824), cornerWidth: 186, cornerHeight: 186, transform: nil)
    shape(c, tile, fill: madder, stroke: pen)
    if !small {
        let frame = CGPath(roundedRect: CGRect(x: 146, y: 146, width: 732, height: 732), cornerWidth: 146, cornerHeight: 146, transform: nil)
        c.addPath(frame)
        c.setStrokeColor(yellow)
        c.setLineWidth(12)
        c.strokePath()
    }

    // The creeper: a stem that rises from below to the flower.
    let stem = CGMutablePath()
    stem.move(to: CGPoint(x: 512, y: 860))
    stem.addCurve(to: CGPoint(x: 512, y: 470), control1: CGPoint(x: 410, y: 730), control2: CGPoint(x: 618, y: 620))
    c.addPath(stem)
    c.setStrokeColor(ink)
    c.setLineWidth(small ? 90 : 52)
    c.strokePath()
    c.addPath(stem)
    c.setStrokeColor(cotton)
    c.setLineWidth(small ? 40 : 26)
    c.strokePath()

    leaf(c, at: CGPoint(x: 492, y: 746), degrees: 206, length: 290, fill: green, flip: -1, stroke: pen, veins: !small)
    leaf(c, at: CGPoint(x: 540, y: 660), degrees: -28, length: 300, fill: yellow, flip: 1, stroke: pen, veins: !small)

    c.saveGState()
    c.translateBy(x: 512, y: 408)
    c.rotate(by: -.pi / 2)
    let r: CGFloat = 232
    petals(c, count: 10, r: r, r0: r * 0.3, w: r * 0.3, fill: paper, stroke: pen)
    petals(c, count: 8, r: r * 0.62, r0: r * 0.18, w: r * 0.22, fill: yellow, stroke: pen)
    circle(c, at: .zero, r: r * 0.27, fill: madder, stroke: pen)
    if !small {
        for k in 0..<6 {
            let a = CGFloat(k) * .pi / 3
            circle(c, at: CGPoint(x: r * 0.16 * cos(a), y: r * 0.16 * sin(a)), r: r * 0.038, fill: paper, stroke: 0)
        }
    }
    c.restoreGState()
    return c.makeImage()!
}

let output = URL(fileURLWithPath: CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "assets/mac/Dhvani.icns")
let keep = ProcessInfo.processInfo.environment["ICON_PREVIEW"]
let folder = keep.map { URL(fileURLWithPath: $0).appendingPathComponent("Dhvani.iconset") }
    ?? URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("dhvani-\(getpid()).iconset")
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)

// No 1024-point picture: the app has no Dock icon, and it would add 130 kB to the bundle.
for base in [16, 32, 128, 256, 512] {
    for scale in [1, 2] where base * scale <= 512 {
        let name = scale == 1 ? "icon_\(base)x\(base).png" : "icon_\(base)x\(base)@2x.png"
        let url = folder.appendingPathComponent(name)
        let sink = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)!
        CGImageDestinationAddImage(sink, draw(size: base * scale), nil)
        guard CGImageDestinationFinalize(sink) else { fatalError("could not write \(name)") }
    }
}

let tool = Process()
tool.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
tool.arguments = ["--convert", "icns", "--output", output.path, folder.path]
try tool.run()
tool.waitUntilExit()
if keep == nil { try? FileManager.default.removeItem(at: folder) }
guard tool.terminationStatus == 0 else { fatalError("iconutil failed") }
print("wrote \(output.lastPathComponent)")
