import SwiftUI

/// Gaya bersama untuk dialog, sheet, dan jendela kecil, supaya tombol, kotak, dan jaraknya sama.
extension GlassMetrics {
    /// Tepi dalam dialog.
    public static let dialogInset: CGFloat = 24
    /// Jarak antarbagian di dalam dialog.
    public static let dialogSpacing: CGFloat = 16
    /// Sudut kolom teks dan kotak kelompok.
    public static let fieldRadius: CGFloat = 12
}

private struct GlassButtonModifier: ViewModifier {
    let prominent: Bool

    func body(content: Content) -> some View {
        if #available(macOS 26.0, *) {
            if prominent {
                content.buttonStyle(.glassProminent).buttonBorderShape(.capsule)
            } else {
                content.buttonStyle(.glass).buttonBorderShape(.capsule)
            }
        } else if prominent {
            content.buttonStyle(.borderedProminent).buttonBorderShape(.capsule)
        } else {
            content.buttonStyle(.bordered).buttonBorderShape(.capsule)
        }
    }
}

extension View {
    /// Tombol kapsul kaca. Dipasang pada wadah, berlaku untuk semua tombol di dalamnya;
    /// tombol utama memanggilnya lagi dengan `prominent: true`.
    public func glassButtons(prominent: Bool = false) -> some View {
        modifier(GlassButtonModifier(prominent: prominent))
    }

    /// Kotak bersudut untuk kolom teks atau sekelompok pilihan.
    public func glassBox() -> some View {
        let shape = RoundedRectangle(cornerRadius: GlassMetrics.fieldRadius, style: .continuous)
        return padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.primary.opacity(0.05), in: shape)
            .overlay(shape.strokeBorder(.primary.opacity(0.1), lineWidth: 1).allowsHitTesting(false))
    }
}
