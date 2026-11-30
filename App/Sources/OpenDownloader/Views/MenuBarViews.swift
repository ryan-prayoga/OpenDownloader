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

/// Popover menu bar: unduhan yang belum selesai dan aksi utama. Tautan bisa diseret ke mana saja di dalamnya.
struct MenuBarPopoverView: View {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow
    @Environment(\.openSettings) private var openSettings

    /// Satu ukuran untuk tepi popover dan jarak antarbagian.
    private static let inset = GlassMetrics.grid * 2

    var body: some View {
        VStack(alignment: .leading, spacing: Self.inset) {
            header

            if let store = model.store {
                downloads(store)
            } else {
                Text("The download engine is unavailable.")
            }

            footer
        }
        .padding(Self.inset)
        .frame(width: 340)
        .contentShape(Rectangle())
        .overlay { if model.ui.isMenuDropTargeted { dropHighlight } }
        .animation(GlassMotion.spring, value: model.ui.isMenuDropTargeted)
        .dropDestination(for: URL.self) { urls, _ in
            guard let store = model.store else { return false }
            return DropHandling.handle(urls: urls, into: store)
        } isTargeted: { model.ui.isMenuDropTargeted = $0 }
        .dropDestination(for: String.self) { texts, _ in
            guard let store = model.store else { return false }
            return DropHandling.handle(text: texts.joined(separator: "\n"), into: store)
        }
    }

    private var header: some View {
        HStack {
            Text("OpenDownloader").font(.headline)
            Spacer()
            HStack(spacing: 0) { headerButtons }
                // Tombol ikon punya ruang kosong 12 pt di sekeliling ikonnya. Digeser supaya ikon
                // paling kanan, bukan bingkai tombolnya, yang sejajar dengan tepi konten.
                .padding(.trailing, -12)
        }
        // Tombol 32 pt tidak boleh meninggikan baris judul, supaya jarak atasnya sama dengan sisi lain.
        .frame(height: Self.inset)
    }

    @ViewBuilder
    private var headerButtons: some View {
        if let store = model.store {
            if store.activeCount > 0 {
                GlassToolbarButton("Pause All", systemImage: "pause.fill", showsTitle: false) { store.pauseAll() }
            } else if store.count(for: .paused) > 0 {
                GlassToolbarButton("Resume All", systemImage: "play.fill", showsTitle: false) { store.resumeAll() }
            }
        }
        Button("Settings", systemImage: "gearshape") {
            openSettings()
            NSApplication.shared.activate(ignoringOtherApps: true)
        }
        .labelStyle(.iconOnly)
        .buttonStyle(GlassToolbarButtonStyle())
        .help("Settings")
        GlassToolbarButton("Quit", systemImage: "power", showsTitle: false) { NSApplication.shared.terminate(nil) }
            .keyboardShortcut("q")
    }

    @ViewBuilder
    private func downloads(_ store: DownloadStore) -> some View {
        let recent = Array(store.items.filter { $0.snapshot.state != .completed }.reversed().prefix(4))
        if recent.isEmpty {
            Text("No active downloads")
                .font(.callout)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity)
        } else {
            VStack(alignment: .leading, spacing: 12) {
                ForEach(recent) { item in miniRow(item) }
            }
        }
    }

    private var footer: some View {
        // Spacer membuat kapsul selebar konten, sejajar dengan judul dan ikon di atasnya.
        GlassToolbar {
            Spacer(minLength: 0)
            GlassToolbarButton("Add URL", systemImage: "plus") {
                model.ui.showAddSheet = true
                openMainWindow()
            }
            .disabled(model.store == nil)
            Spacer(minLength: 0)
            GlassToolbarDivider()
            Spacer(minLength: 0)
            GlassToolbarButton("Open Window", systemImage: "macwindow") { openMainWindow() }
            Spacer(minLength: 0)
        }
    }

    /// Penanda yang hanya muncul selagi tautan diseret ke atas popover.
    private var dropHighlight: some View {
        RoundedRectangle(cornerRadius: 14, style: .continuous)
            .strokeBorder(Color.accentColor, lineWidth: 2)
            .background(Color.accentColor.opacity(0.12), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .padding(6)
            .allowsHitTesting(false)
            .transition(.opacity)
    }

    private func openMainWindow() {
        openWindow(id: "main")
        NSApplication.shared.activate(ignoringOtherApps: true)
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
