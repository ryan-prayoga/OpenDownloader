import GlassUI
import SwiftUI

/// Label di menu bar: ikon dan, saat ada unduhan aktif, kecepatan total.
struct MenuBarLabel: View {
    let model: AppModel

    var body: some View {
        if let store = model.store, store.activeCount > 0 {
            Label {
                Text(Formatting.speed(store.totalSpeed)).monospacedDigit()
            } icon: {
                Image(systemName: "arrow.down.circle.fill")
            }
        } else {
            Image(systemName: "arrow.down.circle")
        }
    }
}

/// Popover menu bar: kecepatan realtime, zona drop untuk tautan, dan unduhan terbaru.
struct MenuBarPopoverView: View {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        if let store = model.store {
            content(store)
        } else {
            Text("The download engine is unavailable.")
                .padding(16)
        }
    }

    private func content(_ store: DownloadStore) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("OpenDownloader").font(.headline)
                Spacer()
                Text("\(store.activeCount) active")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            }

            SpeedGaugeView(samples: store.globalSpeedHistory, current: store.totalSpeed)

            dropZone(store)

            let recent = Array(store.items.filter { $0.snapshot.state != .completed }.reversed().prefix(4))
            if !recent.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(recent) { item in miniRow(item) }
                }
            }

            Divider()

            HStack {
                Button("Open Window") {
                    NSApplication.shared.activate()
                    openWindow(id: "main")
                }
                Spacer()
                if store.activeCount > 0 {
                    Button("Pause All") { store.pauseAll() }
                } else if store.count(for: .paused) > 0 {
                    Button("Resume All") { store.resumeAll() }
                }
                Button("Quit") { NSApplication.shared.terminate(nil) }
                    .keyboardShortcut("q")
            }
        }
        .padding(16)
        .frame(width: 340)
    }

    private func dropZone(_ store: DownloadStore) -> some View {
        let isTargeted = model.ui.isMenuDropTargeted
        return RoundedRectangle(cornerRadius: 14, style: .continuous)
            .strokeBorder(
                isTargeted ? Color.accentColor : Color.secondary.opacity(0.5),
                style: StrokeStyle(lineWidth: 1.5, dash: [6, 5])
            )
            .background(
                (isTargeted ? Color.accentColor.opacity(0.12) : Color.clear),
                in: RoundedRectangle(cornerRadius: 14, style: .continuous)
            )
            .frame(height: 64)
            .overlay {
                Label("Drop links here", systemImage: "link.badge.plus")
                    .font(.callout)
                    .foregroundStyle(isTargeted ? Color.accentColor : .secondary)
            }
            .animation(GlassMotion.spring, value: isTargeted)
            .dropDestination(for: URL.self) { urls, _ in
                DropHandling.handle(urls: urls, into: store)
            } isTargeted: { model.ui.isMenuDropTargeted = $0 }
            .dropDestination(for: String.self) { texts, _ in
                DropHandling.handle(text: texts.joined(separator: "\n"), into: store)
            }
            .accessibilityLabel("Drop links here to download")
    }

    private func miniRow(_ item: DownloadItem) -> some View {
        let card = item.cardModel
        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(item.title).font(.callout).lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 8)
                Text(card.status == .downloading ? Formatting.speed(card.speedBytesPerSecond) : "")
                    .font(.caption).foregroundStyle(.secondary).monospacedDigit()
            }
            SegmentBarView(segments: card.segments, total: card.totalBytes, fraction: card.fraction, status: card.status)
        }
    }
}
