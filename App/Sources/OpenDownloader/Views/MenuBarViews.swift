import AppKit
import GlassUI
import SwiftUI

/// Label di menu bar: ikon dan, saat ada unduhan aktif, kecepatan total.
struct MenuBarLabel: View {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Group {
            if let store = model.store, store.activeCount > 0 {
                Label {
                    Text(Formatting.speed(store.totalSpeed)).monospacedDigit()
                } icon: {
                    Image(nsImage: Self.downloadIcon)
                }
            } else {
                Image(nsImage: Self.downloadIcon)
                    .accessibilityLabel("OpenDownloader")
            }
        }
        .onAppear {
            model.downloadWindows.openWindow = { [openWindow] ref in
                openWindow(id: DownloadWindowPresenter.sceneID, value: ref)
            }
        }
    }

    private static let downloadIcon: NSImage = {
        let image = NSImage(size: NSSize(width: 18, height: 18), flipped: true) { _ in
            // Siluet ikon Dock tanpa bidang latar, agar terbaca sebagai template monokrom.
            let stem = NSBezierPath(roundedRect: NSRect(x: 6.5, y: 1.5, width: 5, height: 8), xRadius: 1, yRadius: 1)
            let arrowhead = NSBezierPath()
            arrowhead.move(to: NSPoint(x: 4.1, y: 7.1))
            arrowhead.line(to: NSPoint(x: 13.9, y: 7.1))
            arrowhead.curve(to: NSPoint(x: 14.4, y: 8.5),
                           controlPoint1: NSPoint(x: 14.7, y: 7.1), controlPoint2: NSPoint(x: 14.9, y: 7.9))
            arrowhead.line(to: NSPoint(x: 9.6, y: 12.7))
            arrowhead.curve(to: NSPoint(x: 8.4, y: 12.7),
                           controlPoint1: NSPoint(x: 9.25, y: 13), controlPoint2: NSPoint(x: 8.75, y: 13))
            arrowhead.line(to: NSPoint(x: 3.6, y: 8.5))
            arrowhead.curve(to: NSPoint(x: 4.1, y: 7.1),
                           controlPoint1: NSPoint(x: 3.1, y: 7.9), controlPoint2: NSPoint(x: 3.3, y: 7.1))
            arrowhead.close()

            let tray = NSBezierPath()
            tray.move(to: NSPoint(x: 2.6, y: 11.5))
            tray.line(to: NSPoint(x: 2.6, y: 13.6))
            tray.curve(to: NSPoint(x: 4.7, y: 15.7),
                       controlPoint1: NSPoint(x: 2.6, y: 14.8), controlPoint2: NSPoint(x: 3.5, y: 15.7))
            tray.line(to: NSPoint(x: 13.3, y: 15.7))
            tray.curve(to: NSPoint(x: 15.4, y: 13.6),
                       controlPoint1: NSPoint(x: 14.5, y: 15.7), controlPoint2: NSPoint(x: 15.4, y: 14.8))
            tray.line(to: NSPoint(x: 15.4, y: 11.5))
            tray.lineWidth = 2
            tray.lineCapStyle = .round

            NSColor.black.set()
            stem.fill()
            arrowhead.fill()
            tray.stroke()
            return true
        }
        image.isTemplate = true
        return image
    }()
}

/// Popover menu bar: zona drop untuk tautan dan unduhan terbaru beserta kecepatannya.
struct MenuBarPopoverView: View {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let store = model.store {
                content(store)
            } else {
                Text("The download engine is unavailable.")
            }

            Divider()

            HStack {
                Button("Open Window") {
                    openWindow(id: "main")
                    NSApplication.shared.activate(ignoringOtherApps: true)
                }
                Spacer()
                if let store = model.store {
                    if store.activeCount > 0 {
                        Button("Pause All") { store.pauseAll() }
                    } else if store.count(for: .paused) > 0 {
                        Button("Resume All") { store.resumeAll() }
                    }
                }
                Button("Quit") { NSApplication.shared.terminate(nil) }
                    .keyboardShortcut("q")
            }
        }
        .padding(16)
        .frame(width: 340)
    }

    @ViewBuilder
    private func content(_ store: DownloadStore) -> some View {
        HStack {
            Text("OpenDownloader").font(.headline)
            Spacer()
            Text("\(store.activeCount) active")
                .font(.caption)
                .foregroundStyle(.secondary)
                .monospacedDigit()
        }

        dropZone(store)

        let recent = Array(store.items.filter { $0.snapshot.state != .completed }.reversed().prefix(4))
        if !recent.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                ForEach(recent) { item in miniRow(item) }
            }
        }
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
            ProgressBarView(fraction: card.fraction, status: card.status)
        }
    }
}
