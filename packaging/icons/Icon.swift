// The app's icon: four ribbons woven into a diamond on a black tile, lit from
// below like an ember: dark red at the top, orange at the bottom. The geometry
// is Lattice's (Agent Desk's native/Icon.swift); the colors are this app's.
//
// The phone client's icons are the same mark on a full square: a phone cuts
// them to its own shape (`maskable`, Apple's touch icon), and the mark stays
// within the middle 80 %.
//
// Usage: swift Icon.swift <work folder> <web folder>    (run through generate.sh)
import AppKit

let arguments = CommandLine.arguments
guard arguments.count == 3 else {
    FileHandle.standardError.write("usage: Icon.swift <work folder> <web folder>\n".data(using: .utf8)!)
    exit(2)
}
let work = URL(fileURLWithPath: arguments[1], isDirectory: true)
let web = URL(fileURLWithPath: arguments[2], isDirectory: true)

// The geometry, on a 1024 canvas with the origin at the bottom left. The PNGs
// and the SVG are both drawn from it.
let tile = NSRect(x: 94, y: 94, width: 836, height: 836)
let tileRadius: CGFloat = 188
let tileColors: [UInt32] = [0x2b2a2b, 0x151415, 0x0a0a0b]
let tileAngle: CGFloat = -90
let shadowColor: UInt32 = 0x120302
// One glow over the whole mark, top to bottom, so the ribbons share its light;
// the ribbons that pass under are a shade deeper, which keeps the weave.
let glowTop: CGFloat = 850
let glowBottom: CGFloat = 174
let overColors: [UInt32] = [0xa8241a, 0xee3a1e, 0xff7433, 0xffb47c]
let underColors: [UInt32] = [0x6e1712, 0xb32517, 0xe24a20, 0xff8746]

struct Ribbon {
    let x, y, angle: CGFloat
    /// Whether it passes over the ribbons it crosses in the drawing's base order.
    let over: Bool
    /// A short span drawn again, to carry the weave over the crossing ribbon.
    var overlap = false
}

// Four diagonal ribbons form a central diamond. Alternating short spans
// redraw two intersections.
let ribbons = [
    Ribbon(x: 425, y: 599, angle: 45, over: true),
    Ribbon(x: 599, y: 425, angle: 45, over: true),
    Ribbon(x: 425, y: 425, angle: -45, over: false),
    Ribbon(x: 599, y: 599, angle: -45, over: false),
    Ribbon(x: 512, y: 686, angle: 45, over: true, overlap: true),
    Ribbon(x: 512, y: 338, angle: 45, over: true, overlap: true),
]
let ribbonClip = NSRect(x: -98, y: -82, width: 196, height: 164)
func ribbonRect(_ ribbon: Ribbon) -> NSRect {
    NSRect(x: ribbon.overlap ? -200 : -299, y: -51, width: 598, height: 102)
}

/// The glow's ends in a ribbon's own coordinates.
func glow(_ ribbon: Ribbon) -> (from: NSPoint, to: NSPoint) {
    func local(_ y: CGFloat) -> NSPoint {
        let (dx, dy) = (512 - ribbon.x, y - ribbon.y)
        let angle = -ribbon.angle * .pi / 180
        return NSPoint(x: dx * cos(angle) - dy * sin(angle), y: dx * sin(angle) + dy * cos(angle))
    }
    return (local(glowTop), local(glowBottom))
}

func color(_ rgb: UInt32) -> NSColor {
    NSColor(srgbRed: CGFloat(rgb >> 16) / 255,
            green: CGFloat((rgb >> 8) & 255) / 255,
            blue: CGFloat(rgb & 255) / 255, alpha: 1)
}

/// `fullBleed` paints the tile's gradient over the whole canvas, with no
/// margin, rounded corners, edge or drop shadow.
func draw(fullBleed: Bool) {
    let gradient = NSGradient(colors: tileColors.map(color))!
    if fullBleed {
        gradient.draw(in: NSBezierPath(rect: NSRect(x: 0, y: 0, width: 1024, height: 1024)), angle: tileAngle)
    } else {
        let bg = NSBezierPath(roundedRect: tile, xRadius: tileRadius, yRadius: tileRadius)
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.32)
        shadow.shadowBlurRadius = 28
        shadow.shadowOffset = NSSize(width: 0, height: -12)
        shadow.set()
        color(tileColors[1]).setFill()
        bg.fill()
        NSGraphicsContext.restoreGraphicsState()
        gradient.draw(in: bg, angle: tileAngle)
        NSColor.white.withAlphaComponent(0.14).setStroke()
        bg.lineWidth = 5
        bg.stroke()
    }

    for ribbon in ribbons {
        NSGraphicsContext.saveGraphicsState()
        let cg = NSGraphicsContext.current!.cgContext
        cg.translateBy(x: ribbon.x, y: ribbon.y)
        cg.rotate(by: ribbon.angle * .pi / 180)
        if ribbon.overlap { NSBezierPath(rect: ribbonClip).addClip() }
        let base = NSBezierPath(roundedRect: ribbonRect(ribbon), xRadius: 51, yRadius: 51)
        let shadow = NSShadow()
        shadow.shadowColor = color(shadowColor).withAlphaComponent(0.60)
        shadow.shadowBlurRadius = 18
        shadow.shadowOffset = NSSize(width: 0, height: -9)
        shadow.set()
        // The ribbon and its shadow land as one layer: painted one after the
        // other, the cut's soft edge would leave a hairline across the ribbon.
        cg.beginTransparencyLayer(auxiliaryInfo: nil)
        base.addClip()
        let ends = glow(ribbon)
        NSGradient(colors: (ribbon.over ? overColors : underColors).map(color))!
            .draw(from: ends.from, to: ends.to, options: [.drawsBeforeStartingLocation, .drawsAfterEndingLocation])
        cg.endTransparencyLayer()
        NSGraphicsContext.restoreGraphicsState()
    }
}

func writePNG(_ output: URL, width: Int, fullBleed: Bool = false) throws {
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: width, bitsPerSample: 8,
                                  samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                                  bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    let context = NSGraphicsContext(bitmapImageRep: bitmap)!
    NSGraphicsContext.current = context
    context.cgContext.scaleBy(x: CGFloat(width) / 1024, y: CGFloat(width) / 1024)
    draw(fullBleed: fullBleed)
    NSGraphicsContext.restoreGraphicsState()
    try bitmap.representation(using: .png, properties: [:])!.write(to: output)
}

/// The full square as SVG. `flip` turns the drawing's bottom-left origin into
/// SVG's top-left one; the shadows are applied outside it, so they fall down.
func webSVG() -> String {
    func hex(_ rgb: UInt32) -> String { String(format: "#%06x", rgb) }
    func number(_ value: CGFloat) -> String { String(format: "%g", Double(value)) }
    func gradient(_ id: String, _ line: String, _ colors: [UInt32]) -> String {
        let stops = colors.enumerated().map { index, rgb in
            "      <stop offset=\"\(number(CGFloat(index) / CGFloat(colors.count - 1)))\" stop-color=\"\(hex(rgb))\"/>"
        }
        return "    <linearGradient id=\"\(id)\" \(line) gradientUnits=\"userSpaceOnUse\">\n"
            + stops.joined(separator: "\n") + "\n    </linearGradient>"
    }
    let flip = "matrix(1 0 0 -1 0 1024)"
    // The tile's gradient runs along its angle, long enough to reach the corners.
    let direction = (x: cos(tileAngle * .pi / 180), y: sin(tileAngle * .pi / 180))
    let half = 512 * (abs(direction.x) + abs(direction.y))
    let line = String(format: "x1=\"%.2f\" y1=\"%.2f\" x2=\"%.2f\" y2=\"%.2f\"",
                      Double(512 - direction.x * half), Double(512 + direction.y * half),
                      Double(512 + direction.x * half), Double(512 - direction.y * half))
    var defs = [
        gradient("tile", line, tileColors),
        """
            <filter id="lift" x="0" y="0" width="1024" height="1024" filterUnits="userSpaceOnUse">
              <feDropShadow dx="0" dy="9" stdDeviation="9" flood-color="\(hex(shadowColor))" flood-opacity="0.6"/>
            </filter>
        """,
    ]
    var body: [String] = []
    for (index, ribbon) in ribbons.enumerated() {
        let place = "\(flip) translate(\(number(ribbon.x)) \(number(ribbon.y))) rotate(\(number(ribbon.angle)))"
        let rect = ribbonRect(ribbon)
        let ends = glow(ribbon)
        defs.append(gradient("glow\(index)", String(format: "x1=\"%.2f\" y1=\"%.2f\" x2=\"%.2f\" y2=\"%.2f\"",
                                                    Double(ends.from.x), Double(ends.from.y),
                                                    Double(ends.to.x), Double(ends.to.y)),
                             ribbon.over ? overColors : underColors))
        var shape = """
            <g filter="url(#lift)">
              <rect transform="\(place)" x="\(number(rect.minX))" y="\(number(rect.minY))" width="\(number(rect.width))" height="\(number(rect.height))" rx="51" fill="url(#glow\(index))"/>
            </g>
        """
        if ribbon.overlap {
            defs.append("""
                <clipPath id="over\(index)">
                  <rect transform="\(place)" x="\(number(ribbonClip.minX))" y="\(number(ribbonClip.minY))" width="\(number(ribbonClip.width))" height="\(number(ribbonClip.height))" shape-rendering="crispEdges"/>
                </clipPath>
            """)
            shape = "  <g clip-path=\"url(#over\(index))\">\n\(shape)\n  </g>"
        }
        body.append(shape)
    }
    return """
    <?xml version="1.0" encoding="UTF-8"?>
    <!-- Generated by packaging/icons/Icon.swift. Do not edit by hand. -->
    <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024">
      <defs>
    \(defs.joined(separator: "\n"))
      </defs>
      <rect width="1024" height="1024" fill="url(#tile)"/>
    \(body.joined(separator: "\n"))
    </svg>

    """
}

// The macOS iconset (iconutil packs it), then the plain sizes the other
// platforms take, with the same margin and shadow.
let iconset = work.appendingPathComponent("AppIcon.iconset", isDirectory: true)
try FileManager.default.createDirectory(at: iconset, withIntermediateDirectories: true)
for size in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let suffix = scale == 1 ? "" : "@2x"
        try writePNG(iconset.appendingPathComponent("icon_\(size)x\(size)\(suffix).png"), width: size * scale)
    }
}
for size in [16, 24, 32, 48, 64, 128, 256, 512, 1024] {
    try writePNG(work.appendingPathComponent("\(size).png"), width: size)
}
for size in [192, 512] {
    try writePNG(web.appendingPathComponent("icon-\(size).png"), width: size, fullBleed: true)
}
try webSVG().write(to: web.appendingPathComponent("icon.svg"), atomically: true, encoding: .utf8)
