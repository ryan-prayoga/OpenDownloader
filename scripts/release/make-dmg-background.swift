// Gambar latar jendela DMG (600x400 pt, @2x): panah dari ikon app ke Applications.
// Pakai: swift scripts/release/make-dmg-background.swift <berkas.png>
import AppKit

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write(Data("pakai: make-dmg-background.swift <berkas.png>\n".utf8))
    exit(2)
}
let size = NSSize(width: 600, height: 400)
let scale = 2
let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: Int(size.width) * scale, pixelsHigh: Int(size.height) * scale,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
rep.size = size
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)

NSGradient(colors: [NSColor(calibratedWhite: 0.97, alpha: 1), NSColor(calibratedRed: 0.88, green: 0.93, blue: 1, alpha: 1)])!
    .draw(in: NSRect(origin: .zero, size: size), angle: -90)

let arrow = NSBezierPath()
arrow.lineWidth = 6
arrow.lineCapStyle = .round
arrow.lineJoinStyle = .round
arrow.move(to: NSPoint(x: 240, y: 200)); arrow.line(to: NSPoint(x: 360, y: 200))
arrow.move(to: NSPoint(x: 335, y: 225)); arrow.line(to: NSPoint(x: 362, y: 200)); arrow.line(to: NSPoint(x: 335, y: 175))
NSColor(calibratedRed: 0.04, green: 0.52, blue: 1, alpha: 0.85).setStroke()
arrow.stroke()

let text = "Drag OpenDownloader to Applications" as NSString
let attributes: [NSAttributedString.Key: Any] = [
    .font: NSFont.systemFont(ofSize: 15, weight: .medium),
    .foregroundColor: NSColor(calibratedWhite: 0.25, alpha: 1),
]
let textSize = text.size(withAttributes: attributes)
text.draw(at: NSPoint(x: (size.width - textSize.width) / 2, y: 70), withAttributes: attributes)

NSGraphicsContext.restoreGraphicsState()
try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
