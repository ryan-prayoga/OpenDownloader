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

/// Kartu kaca untuk satu unduhan: ikon, nama, bar progres, kecepatan, keterangan, dan aksi.
public struct DownloadCardView: View {
    private let model: DownloadCardModel
    private let actions: DownloadCardActions
    private let isSelected: Bool
    private let isSelecting: Bool

    @StateObject private var hover = HoverState()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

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
        HStack(spacing: isCompleted ? 12 : 16) {
            if isSelecting {
                Image(systemName: isSelected ? "checkmark.circle.fill" : "circle")
                    .font(.title2)
                    .foregroundStyle(isSelected ? Color.accentColor : Color.secondary)
                    .accessibilityHidden(true)
            }

            FileTypeIcon(fileName: model.title, size: isCompleted ? 32 : 40)

            if isCompleted {
                completedSummary
                if !isSelecting { actionButtons }
            } else {
                VStack(alignment: .leading, spacing: GlassMetrics.grid) {
                    header
                    progress
                    Text(model.detail())
                        .font(.caption)
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                }

                if !isSelecting { actionButtons }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, isCompleted ? 10 : 16)
        .glassSurface(in: shape, interactive: false)
        .overlay {
            if isSelected {
                shape.fill(Color.accentColor.opacity(0.12)).allowsHitTesting(false)
                shape.strokeBorder(Color.accentColor.opacity(0.7), lineWidth: 1.5)
            }
        }
        .scaleEffect(hover.isHovering && !reduceMotion ? 1.008 : 1)
        .shadow(color: .black.opacity(hover.isHovering ? 0.14 : 0), radius: 14, y: 6)
        .animation(GlassMotion.spring, value: hover.isHovering)
        .onHover { hover.isHovering = $0 }
        .contentShape(shape)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityLabel(model.title)
        .accessibilityValue(model.detail())
    }

    private var shape: RoundedRectangle {
        RoundedRectangle(cornerRadius: GlassMetrics.cardRadius, style: .continuous)
    }

    private var isCompleted: Bool { model.status == .completed }

    /// Unduhan selesai cukup nama dan ukuran; progres dan status tidak menambah informasi.
    private var completedSummary: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(model.title)
                .font(.headline)
                .lineLimit(2)
                .truncationMode(.middle)
            Text(Formatting.bytes(model.downloadedBytes))
                .font(.caption)
                .monospacedDigit()
                .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: GlassMetrics.grid) {
            Text(model.title)
                .font(.headline)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: GlassMetrics.grid)
            if model.status == .downloading {
                Text(Formatting.speed(model.speedBytesPerSecond))
                    .font(.callout)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            } else {
                StatusBadge(model.status)
            }
        }
    }

    private var progress: some View {
        HStack(spacing: 12) {
            ProgressBarView(fraction: model.fraction, status: model.status)
            if let fraction = model.fraction {
                Text(Formatting.percent(fraction: fraction))
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .frame(minWidth: 36, alignment: .trailing)
            }
        }
    }

    @ViewBuilder
    private var actionButtons: some View {
        HStack(spacing: GlassMetrics.subGrid) {
            switch model.status {
            case .downloading:
                iconButton("Pause", "pause.fill", actions.pause)
                iconButton("Delete", "xmark", actions.cancel)
            case .paused:
                iconButton("Resume", "play.fill", actions.resume)
                iconButton("Delete", "xmark", actions.cancel)
            case .failed:
                iconButton("Retry", "arrow.clockwise", actions.resume)
                iconButton("Delete", "xmark", actions.cancel)
            case .completed:
                iconButton("Open", "arrow.up.forward.app", actions.open)
                iconButton("Show in Finder", "magnifyingglass", actions.reveal)
                iconButton("Delete", "xmark", actions.remove)
            case .cancelled:
                EmptyView()
            }
        }
    }

    private func iconButton(_ title: LocalizedStringKey, _ symbol: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
        }
        .buttonStyle(GlassIconButtonStyle())
        .help(Text(title))
        .accessibilityLabel(Text(title))
    }
}
