// Membuat AppIcon.icns dari App/Resources/AppIcon.png.
//
// Pakai: swift scripts/make-icon.swift <folder_keluaran>
// Menulis <folder_keluaran>/AppIcon.iconset/*.png lalu memanggil `iconutil` untuk AppIcon.icns.
import Foundation
import ImageIO
import UniformTypeIdentifiers

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write(Data("pakai: make-icon.swift <folder_keluaran>\n".utf8))
    exit(2)
}
let outputDirectory = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let sourceURL = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .appendingPathComponent("../App/Resources/AppIcon.png")
    .standardizedFileURL
guard let source = CGImageSourceCreateWithURL(sourceURL as CFURL, nil) else {
    FileHandle.standardError.write(Data("PNG ikon tidak dapat dibuka: \(sourceURL.path)\n".utf8))
    exit(1)
}

let iconset = outputDirectory.appendingPathComponent("AppIcon.iconset", isDirectory: true)
try? FileManager.default.removeItem(at: iconset)
try FileManager.default.createDirectory(at: iconset, withIntermediateDirectories: true)

// (nama berkas, piksel) sesuai konvensi iconset.
let variants: [(String, Int)] = [
    ("icon_16x16", 16), ("icon_16x16@2x", 32), ("icon_32x32", 32), ("icon_32x32@2x", 64),
    ("icon_128x128", 128), ("icon_128x128@2x", 256), ("icon_256x256", 256), ("icon_256x256@2x", 512),
    ("icon_512x512", 512), ("icon_512x512@2x", 1024),
]
for (name, pixels) in variants {
    let options: [CFString: Any] = [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceThumbnailMaxPixelSize: pixels,
    ]
    let variantURL = iconset.appendingPathComponent("\(name).png")
    guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary),
          image.width == pixels, image.height == pixels,
          let destination = CGImageDestinationCreateWithURL(variantURL as CFURL, UTType.png.identifier as CFString, 1, nil)
    else {
        FileHandle.standardError.write(Data("Varian ikon \(name) tidak dapat dibuat.\n".utf8))
        exit(1)
    }
    CGImageDestinationAddImage(destination, image, nil)
    guard CGImageDestinationFinalize(destination) else {
        FileHandle.standardError.write(Data("Varian ikon \(name) tidak dapat disimpan.\n".utf8))
        exit(1)
    }
}

let process = Process()
process.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
process.arguments = ["-c", "icns", iconset.path, "-o", outputDirectory.appendingPathComponent("AppIcon.icns").path]
try process.run()
process.waitUntilExit()
exit(process.terminationStatus)
