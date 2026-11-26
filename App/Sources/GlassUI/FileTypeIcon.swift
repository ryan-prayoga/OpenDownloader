import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Ikon sistem untuk jenis berkas, ditentukan dari ekstensi nama berkas.
public struct FileTypeIcon: View {
    private let fileName: String
    private let size: CGFloat

    public init(fileName: String, size: CGFloat = 40) {
        self.fileName = fileName
        self.size = size
    }

    public var body: some View {
        let type = UTType(filenameExtension: (fileName as NSString).pathExtension) ?? .data
        Image(nsImage: NSWorkspace.shared.icon(for: type))
            .resizable()
            .interpolation(.high)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}
