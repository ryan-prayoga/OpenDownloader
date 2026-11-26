import Combine
import SwiftUI

/// Penyimpan status hover untuk komponen kaca.
///
/// Sengaja bukan `@State`: SDK macOS 27 mendeklarasikan `@State` sebagai makro yang butuh plugin
/// `SwiftUIMacros`, dan plugin itu hanya ada di Xcode, tidak di Command Line Tools. `@StateObject`
/// berjalan di kedua lingkungan.
@MainActor
final class HoverState: ObservableObject {
    @Published var isHovering = false
}
