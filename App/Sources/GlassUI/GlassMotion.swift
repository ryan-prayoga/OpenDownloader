import SwiftUI

/// Semua gerakan di aplikasi memakai pegas dari sini. Pegas bisa disela kapan saja: nilai baru
/// melanjutkan dari posisi dan kecepatan yang sedang tampil, tidak meloncat atau mulai dari awal.
public enum GlassMotion {
    /// Perubahan tata letak dan status. Tanpa pantulan, karena tidak berasal dari lemparan pengguna.
    public static let spring: Animation = .smooth(duration: 0.38)
    /// Umpan balik langsung di bawah pointer: hover dan tekan.
    public static let touch: Animation = .smooth(duration: 0.18)
    /// Pengganti semua pegas saat Reduce Motion menyala.
    static let reduced: Animation = .easeOut(duration: 0.15)
}

private struct MotionModifier<Value: Equatable>: ViewModifier {
    let animation: Animation
    let value: Value
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content.animation(reduceMotion ? GlassMotion.reduced : animation, value: value)
    }
}

/// Elemen muncul seperti kaca yang mengembun: memudar, membesar tipis, dan menajam bersamaan.
/// Dengan Reduce Motion hanya memudar.
public struct MaterializeTransition: Transition {
    let scale: CGFloat
    let anchor: UnitPoint

    public func body(content: Content, phase: TransitionPhase) -> some View {
        content.modifier(Appearance(isVisible: phase.isIdentity, scale: scale, anchor: anchor))
    }

    private struct Appearance: ViewModifier {
        let isVisible: Bool
        let scale: CGFloat
        let anchor: UnitPoint
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        func body(content: Content) -> some View {
            let moves = !isVisible && !reduceMotion
            content
                .scaleEffect(moves ? scale : 1, anchor: anchor)
                .blur(radius: moves ? 6 : 0)
                .opacity(isVisible ? 1 : 0)
        }
    }
}

extension Transition where Self == MaterializeTransition {
    public static var materialize: MaterializeTransition { materialize() }

    public static func materialize(scale: CGFloat = 0.96, anchor: UnitPoint = .center) -> MaterializeTransition {
        MaterializeTransition(scale: scale, anchor: anchor)
    }
}

extension View {
    /// `animation(_:value:)` yang menghormati Reduce Motion.
    public func motion<Value: Equatable>(_ animation: Animation = GlassMotion.spring, value: Value) -> some View {
        modifier(MotionModifier(animation: animation, value: value))
    }
}
