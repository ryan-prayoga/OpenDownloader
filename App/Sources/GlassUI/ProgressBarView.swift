import AppKit
import SwiftUI

/// Bar progres yang mengalir. Tanpa ukuran total, bergerak tak tentu selama mengunduh.
public struct ProgressBarView: View {
    private let fraction: Double?
    private let status: DownloadStatus

    public init(fraction: Double?, status: DownloadStatus) {
        self.fraction = fraction
        self.status = status
    }

    public var body: some View {
        Group {
            if fraction == nil && status == .downloading {
                // Ukurannya dikunci: di jendela dengan kontrol besar, bar bawaan jadi jauh lebih tebal.
                ProgressView().progressViewStyle(.linear).controlSize(.small)
            } else {
                let value = status == .completed ? 1 : min(max(fraction ?? 0, 0), 1)
                // `ProgressView` tetap dipakai supaya VoiceOver mengenalinya sebagai indikator progres.
                ProgressView(value: value).progressViewStyle(FluidProgressStyle(tint: status.tint))
            }
        }
        .tint(status.tint)
        .accessibilityLabel("Progress")
    }
}

/// Bar bawaan meloncat setiap angka baru; yang ini bergeser terus di antara pembaruan.
private struct FluidProgressStyle: ProgressViewStyle {
    let tint: Color

    func makeBody(configuration: Configuration) -> some View {
        Capsule()
            .fill(.primary.opacity(0.1))
            .overlay { ProgressFill(fraction: configuration.fractionCompleted ?? 0, tint: tint) }
            .frame(height: GlassMetrics.barHeight)
    }
}

/// Isi bar, digerakkan Core Animation. Animasi SwiftUI menghitung ulang tampilan di aplikasi pada
/// setiap frame; bar bergerak selama unduhan berjalan, jadi biayanya terus-menerus.
private struct ProgressFill: NSViewRepresentable {
    let fraction: Double
    let tint: Color
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeNSView(context: Context) -> ProgressFillView { ProgressFillView() }

    func updateNSView(_ view: ProgressFillView, context: Context) {
        view.tint = NSColor(tint)
        view.setFraction(fraction, animated: !reduceMotion)
    }
}

private final class ProgressFillView: NSView {
    private let fill = CALayer()
    private var fraction = 0.0

    var tint: NSColor = .controlAccentColor {
        didSet { if tint != oldValue { needsDisplay = true } }
    }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.masksToBounds = true
        layer?.addSublayer(fill)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override var wantsUpdateLayer: Bool { true }

    /// Dipanggil juga saat mode terang/gelap berganti, jadi warna dinamis ikut menyesuaikan.
    override func updateLayer() {
        withoutImplicitAnimation { fill.backgroundColor = tint.cgColor }
    }

    override func layout() {
        super.layout()
        withoutImplicitAnimation {
            layer?.cornerRadius = bounds.height / 2
            fill.cornerRadius = bounds.height / 2
            fill.bounds = bounds
            fill.position = position(for: fraction)
        }
    }

    func setFraction(_ value: Double, animated: Bool) {
        guard value != fraction else { return }
        fraction = value
        let old = fill.position
        let new = position(for: value)
        withoutImplicitAnimation { fill.position = new }
        guard animated, window != nil, bounds.width > 0 else { return }

        // Aditif: tiap pembaruan menumpuk di atas gerakan yang belum selesai, jadi lajunya menyambung.
        let slide = CASpringAnimation(perceptualDuration: 0.7, bounce: 0)
        slide.keyPath = "position.x"
        slide.isAdditive = true
        slide.fromValue = old.x - new.x
        slide.toValue = 0
        slide.duration = slide.settlingDuration
        fill.add(slide, forKey: nil)
    }

    /// Bar selebar penuh yang digeser ke kiri; tidak pernah tampak lebih sempit dari tingginya,
    /// supaya ujungnya tetap bulat.
    private func position(for fraction: Double) -> CGPoint {
        let filled = fraction > 0 ? max(bounds.height, bounds.width * fraction) : 0
        return CGPoint(x: filled - bounds.width / 2, y: bounds.midY)
    }

    private func withoutImplicitAnimation(_ body: () -> Void) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        body()
        CATransaction.commit()
    }
}
