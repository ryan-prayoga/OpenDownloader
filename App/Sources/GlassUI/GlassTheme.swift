import SwiftUI

/// Ukuran dasar sistem desain: grid 8 pt dengan sub-grid 4 pt, target sentuh minimal 32 pt pada
/// toolbar dan 44 pt pada kontrol lain.
public enum GlassMetrics {
    public static let subGrid: CGFloat = 4
    public static let grid: CGFloat = 8
    public static let cardRadius: CGFloat = 20
    public static let barHeight: CGFloat = 6
    public static let toolbarTarget: CGFloat = 32
    public static let minimumTarget: CGFloat = 44
}

public enum GlassMotion {
    /// Pegas standar untuk perubahan status, progress, dan hover.
    public static let spring: Animation = .spring(response: 0.35, dampingFraction: 0.82)
}

/// Latar kaca. macOS 26+ memakai Liquid Glass sungguhan (`glassEffect`); versi lebih lama
/// memakai `ultraThinMaterial` dengan garis tepi tipis dan bayangan ambient.
struct GlassSurface<S: InsettableShape>: ViewModifier {
    let shape: S
    let tint: Color?
    let interactive: Bool
    @Environment(\.colorScheme) private var colorScheme

    func body(content: Content) -> some View {
        if #available(macOS 26.0, *) {
            content.glassEffect(Glass.regular.tint(tint).interactive(interactive), in: shape)
        } else {
            content
                .background(.ultraThinMaterial, in: shape)
                .overlay(
                    shape.strokeBorder(
                        colorScheme == .dark ? Color.white.opacity(0.18) : Color.black.opacity(0.08),
                        lineWidth: 0.5)
                )
                .shadow(color: .black.opacity(0.12), radius: 12, y: 4)
        }
    }
}

extension View {
    /// Memberi latar kaca dengan bentuk `shape`. `tint` mewarnai kaca, `interactive` menyalakan
    /// respons sentuh/hover bawaan Liquid Glass (macOS 26+).
    public func glassSurface<S: InsettableShape>(in shape: S, tint: Color? = nil, interactive: Bool = false) -> some View {
        modifier(GlassSurface(shape: shape, tint: tint, interactive: interactive))
    }
}

/// Mengelompokkan elemen kaca yang berdekatan supaya saling menyatu (`GlassEffectContainer`).
public struct GlassGroup<Content: View>: View {
    private let spacing: CGFloat?
    private let content: Content

    public init(spacing: CGFloat? = nil, @ViewBuilder content: () -> Content) {
        self.spacing = spacing
        self.content = content()
    }

    public var body: some View {
        if #available(macOS 26.0, *) {
            GlassEffectContainer(spacing: spacing) { content }
        } else {
            content
        }
    }
}
