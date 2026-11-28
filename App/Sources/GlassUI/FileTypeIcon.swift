import SwiftUI

/// Ikon berkas berwarna rata: simbol menurut jenisnya dan teks formatnya.
///
/// Digambar sendiri karena ikon sistem untuk format seperti MKV hanya berupa dokumen kosong.
public struct FileTypeIcon: View {
    private let fileName: String
    private let size: CGFloat

    public init(fileName: String, size: CGFloat = 40) {
        self.fileName = fileName
        self.size = size
    }

    public var body: some View {
        let kind = FileKind.classify(fileName: fileName)
        let label = FileKind.formatLabel(fileName: fileName)

        VStack(spacing: size * 0.04) {
            Image(systemName: kind.symbolName)
                .font(.system(size: size * (label == nil ? 0.46 : 0.36), weight: .semibold))
            if let label {
                Text(label)
                    .font(.system(size: size * 0.24, weight: .bold, design: .rounded))
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
            }
        }
        .foregroundStyle(.white)
        .padding(.horizontal, 2)
        .frame(width: size, height: size)
        .background(kind.color, in: RoundedRectangle(cornerRadius: size * 0.24, style: .continuous))
        .accessibilityHidden(true)
    }
}

extension FileKind {
    fileprivate var color: Color {
        switch self {
        case .video: .purple
        case .audio: .pink
        case .compressed: .orange
        case .programs: .blue
        case .documents: .teal
        case .other: .gray
        }
    }
}
