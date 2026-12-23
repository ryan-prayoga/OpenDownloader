import SwiftUI

/// Aksi yang bisa dipicu dari kartu. Closure default kosong supaya kartu bisa dipakai di preview.
public struct DownloadCardActions {
    public var pause: () -> Void
    public var resume: () -> Void
    public var cancel: () -> Void
    public var reveal: () -> Void
    public var open: () -> Void
    /// Hapus unduhan selesai (aplikasi meminta konfirmasi dulu).
    public var remove: () -> Void

    public init(
        pause: @escaping () -> Void = {}, resume: @escaping () -> Void = {},
        cancel: @escaping () -> Void = {}, reveal: @escaping () -> Void = {},
        open: @escaping () -> Void = {}, remove: @escaping () -> Void = {}
    ) {
        self.pause = pause
        self.resume = resume
        self.cancel = cancel
        self.reveal = reveal
        self.open = open
        self.remove = remove
    }
}

/// Satu unduhan di daftar: ikon, nama, bar progres, keterangan, dan aksi.
///
/// Sengaja tanpa kaca. Kaca milik kontrol yang melayang di atas daftar; isinya rata supaya terbaca
/// dan supaya kaca di atasnya punya sesuatu untuk dibiaskan.
public struct DownloadCardView: View {
    private let model: DownloadCardModel
    private let actions: DownloadCardActions
    private let isSelected: Bool
    private let isSelecting: Bool

    @StateObject private var hover = HoverState()

    /// `isSelecting`: tanda centang di kiri menggantikan tombol aksi, jadi klik di mana pun hanya menandai.
    public init(
        model: DownloadCardModel, actions: DownloadCardActions = .init(), isSelected: Bool = false,
        isSelecting: Bool = false
    ) {
        self.model = model
        self.actions = actions
        self.isSelected = isSelected
        self.isSelecting = isSelecting
    }

    public var body: some View {
        HStack(spacing: 12) {
            if isSelecting {
                Image(systemName: isSelected ? "checkmark.circle.fill" : "circle")
                    .font(.title2)
                    .foregroundStyle(isSelected ? Color.accentColor : Color.secondary)
                    .contentTransition(.symbolEffect(.replace))
                    .accessibilityHidden(true)
                    .transition(.materialize(scale: 0.6))
            }

            FileTypeIcon(fileName: model.title, size: 40)

            VStack(alignment: .leading, spacing: 5) {
                header
                if !isCompleted {
                    progress.transition(.materialize(scale: 0.98))
                }
                Text(isCompleted ? Formatting.bytes(model.downloadedBytes) : model.detail())
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            if !isSelecting { actionButtons.transition(.materialize(scale: 0.8, anchor: .trailing)) }
        }
        .listRow(isSelected: isSelected, isHovering: hover.isHovering, separatorInset: isSelecting ? 97 : 64)
        .onHover { hover.isHovering = $0 }
        .motion(value: model.status)
        .motion(value: isSelecting)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityLabel(model.title)
        .accessibilityValue(model.detail())
    }

    private var isCompleted: Bool { model.status == .completed }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: GlassMetrics.grid) {
            Text(model.title)
                .font(.body.weight(.medium))
                .lineLimit(isCompleted ? 2 : 1)
                .truncationMode(.middle)
            Spacer(minLength: GlassMetrics.grid)
            if model.status == .downloading, model.activity == nil {
                Text(Formatting.speed(model.speedBytesPerSecond))
                    .font(.callout)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .fixedSize()
                    .transition(.opacity)
            } else if !isCompleted {
                StatusBadge(model.status).fixedSize().transition(.opacity)
            }
        }
    }

    private var progress: some View {
        HStack(spacing: 12) {
            ProgressBarView(fraction: model.fraction, status: model.status)
            if let fraction = model.fraction {
                let percent = Formatting.percent(fraction: fraction)
                Text(percent)
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .contentTransition(.numericText(value: fraction))
                    .motion(value: percent)
                    .frame(minWidth: 36, alignment: .trailing)
            }
        }
    }

    /// Tombol pertama tetap satu tombol yang sama di semua status, jadi ikonnya berubah bentuk
    /// (jeda menjadi lanjut, lalu buka) alih-alih diganti.
    @ViewBuilder
    private var actionButtons: some View {
        if model.status != .cancelled {
            HStack(spacing: 2) {
                iconButton(primary.title, primary.symbol, primary.action)
                if isCompleted {
                    iconButton("Show in Finder", "magnifyingglass", actions.reveal)
                        .transition(.materialize(scale: 0.6))
                }
                iconButton(
                    model.status == .downloading || model.status == .paused ? "Cancel Download" : "Remove from List",
                    "xmark", isCompleted ? actions.remove : actions.cancel)
            }
        }
    }

    private var primary: (title: LocalizedStringKey, symbol: String, action: () -> Void) {
        switch model.status {
        case .downloading: ("Pause", "pause.fill", actions.pause)
        case .paused: ("Resume", "play.fill", actions.resume)
        case .failed: ("Retry", "arrow.clockwise", actions.resume)
        case .completed, .cancelled: ("Open", "arrow.up.forward.app", actions.open)
        }
    }

    private func iconButton(_ title: LocalizedStringKey, _ symbol: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).contentTransition(.symbolEffect(.replace))
        }
        .buttonStyle(GlassIconButtonStyle())
        .help(Text(title))
        .accessibilityLabel(Text(title))
    }
}

/// Baris yang datanya sama tidak digambar ulang saat unduhan lain bergerak. Aksinya sengaja tidak
/// dibandingkan: isinya hanya bergantung pada unduhan yang sama.
extension DownloadCardView: @MainActor Equatable {
    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.model == rhs.model && lhs.isSelected == rhs.isSelected && lhs.isSelecting == rhs.isSelecting
    }
}

/// Bentuk baris daftar: sorotan saat hover atau dipilih, dan garis tipis di antara baris.
private struct ListRowModifier: ViewModifier {
    let isSelected: Bool
    let isHovering: Bool
    let separatorInset: CGFloat

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: GlassMetrics.rowRadius, style: .continuous)
        content
            .padding(.horizontal, 12)
            .padding(.vertical, 11)
            .background {
                shape.fill(isSelected ? Color.accentColor.opacity(0.2) : Color.primary.opacity(isHovering ? 0.05 : 0))
            }
            .overlay(alignment: .bottom) {
                Divider()
                    .padding(.leading, separatorInset)
                    .padding(.trailing, 12)
                    .opacity(isSelected || isHovering ? 0 : 0.6)
            }
            .contentShape(shape)
            .motion(GlassMotion.touch, value: isHovering)
            .motion(GlassMotion.touch, value: isSelected)
    }
}

extension View {
    /// `separatorInset`: awal garis pemisah, sejajar dengan teks baris.
    public func listRow(
        isSelected: Bool = false, isHovering: Bool = false, separatorInset: CGFloat = 64
    ) -> some View {
        modifier(ListRowModifier(isSelected: isSelected, isHovering: isHovering, separatorInset: separatorInset))
    }
}
