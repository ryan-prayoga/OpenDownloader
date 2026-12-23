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
    @Environment(\.dismiss) private var dismiss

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
        .motion(value: model.ui.isMenuDropTargeted)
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

    /// Unduhan yang belum selesai, lalu beberapa yang baru selesai supaya bisa langsung dibuka.
    @ViewBuilder
    private func downloads(_ store: DownloadStore) -> some View {
        let newestFirst = store.items.reversed()
        let unfinished = newestFirst.filter { $0.snapshot.state != .completed }
        let active = Array(unfinished.prefix(Self.maxActive))
        let finished = Array(
            newestFirst.filter { $0.snapshot.state == .completed && !store.menuHidden.contains($0.id) }
                .prefix(Self.maxFinished))
        VStack(alignment: .leading, spacing: 12) {
            if active.isEmpty {
                Text("No active downloads")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity)
            } else {
                ForEach(active) { item in
                    MenuDownloadRow(item: item, actions: actions(for: item, in: store)).transition(.materialize)
                }
                if unfinished.count > active.count {
                    moreButton("\(unfinished.count - active.count) more…")
                }
            }
            if let next = store.scheduled.map(\.startAt).min() {
                moreButton(
                    "\(store.scheduled.count) scheduled • next \(next.formatted(date: .abbreviated, time: .shortened))",
                    systemImage: "clock")
            }
            if !finished.isEmpty {
                Divider()
                HStack {
                    Text("Recently Completed")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Clear All") { store.hideCompletedFromMenu() }
                        .buttonStyle(.plain)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .help("Clear this list. Downloads stay in the main window.")
                }
                ForEach(finished) { item in
                    MenuDownloadRow(item: item, actions: actions(for: item, in: store)).transition(.materialize)
                }
            }
        }
        .motion(value: active.map(\.id) + finished.map(\.id))
    }

    /// Baris yang membuka jendela utama untuk melihat sisanya.
    private func moreButton(_ title: String, systemImage: String = "ellipsis.circle") -> some View {
        Button {
            model.store?.selection = .all
            dismiss()
            openMainWindow()
        } label: {
            Label(title, systemImage: systemImage).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .font(.caption.weight(.semibold))
        .foregroundStyle(.secondary)
        .monospacedDigit()
        .help("Open the main window")
    }

    private static let maxActive = 4
    private static let maxFinished = 3

    private func actions(for item: DownloadItem, in store: DownloadStore) -> MenuDownloadRow.Actions {
        MenuDownloadRow.Actions(
            pause: { store.pause(item.id) },
            resume: { store.resume(item.id) },
            showWindow: {
                dismiss()
                model.ui.showDownloadWindow(item.id)
            },
            open: {
                dismiss()
                FileActions.open(item.destination)
            },
            reveal: {
                dismiss()
                FileActions.reveal(item.destination)
            },
            remove: { store.hideFromMenu(item.id) })
    }

    private var footer: some View {
        // Dua tombol kaca berbagi lebar sama, selebar konten di atasnya.
        GlassGroup(spacing: GlassMetrics.grid) {
            HStack(spacing: GlassMetrics.grid) {
                Button {
                    model.ui.showAddSheet = true
                    openMainWindow()
                } label: {
                    Label("Add URL", systemImage: "plus").frame(maxWidth: .infinity)
                }
                .disabled(model.store == nil)
                Button { openMainWindow() } label: {
                    Label("Open Window", systemImage: "macwindow").frame(maxWidth: .infinity)
                }
            }
            .glassButtons()
            .controlSize(.large)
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
}

/// Satu baris unduhan di popover: nama, progres, dan aksi yang tidak butuh jendela utama.
private struct MenuDownloadRow: View {
    struct Actions {
        var pause: () -> Void
        var resume: () -> Void
        var showWindow: () -> Void
        var open: () -> Void
        var reveal: () -> Void
        var remove: () -> Void
    }

    let item: DownloadItem
    let actions: Actions

    private static let buttonSize: CGFloat = 26

    var body: some View {
        let card = item.cardModel
        HStack(spacing: 10) {
            FileTypeIcon(fileName: item.title, size: 28)
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline) {
                    Text(item.title).font(.callout).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 8)
                    if card.status == .downloading, card.activity == nil {
                        Text(Formatting.speed(card.speedBytesPerSecond))
                            .font(.caption).foregroundStyle(.secondary).monospacedDigit()
                    }
                }
                if card.status != .completed {
                    ProgressBarView(fraction: card.fraction, status: card.status)
                }
                Text(card.detail())
                    .font(.caption).foregroundStyle(.secondary).monospacedDigit()
                    .lineLimit(1).truncationMode(.tail)
            }
            HStack(spacing: 2) { buttons(card.status) }
        }
        .motion(value: card.status)
        .contentShape(Rectangle())
        .contextMenu { menu(card.status) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(item.title)
        .accessibilityValue(card.detail())
    }

    @ViewBuilder
    private func buttons(_ status: DownloadStatus) -> some View {
        switch status {
        case .downloading:
            iconButton("Pause", "pause.fill", actions.pause)
            iconButton("Show Download Window", "macwindow", actions.showWindow)
        case .paused:
            iconButton("Resume", "play.fill", actions.resume)
            iconButton("Show Download Window", "macwindow", actions.showWindow)
        case .failed:
            iconButton("Retry", "arrow.clockwise", actions.resume)
            iconButton("Show Download Window", "macwindow", actions.showWindow)
        case .completed:
            iconButton("Open", "arrow.up.forward.app", actions.open)
            iconButton("Show in Finder", "magnifyingglass", actions.reveal)
            iconButton("Remove from List", "xmark", actions.remove)
        case .cancelled:
            EmptyView()
        }
    }

    @ViewBuilder
    private func menu(_ status: DownloadStatus) -> some View {
        if status == .completed {
            Button("Open", action: actions.open)
        }
        Button("Show in Finder", action: actions.reveal)
        Button("Show Download Window", action: actions.showWindow)
        if status == .completed {
            Divider()
            Button("Remove from List", action: actions.remove)
        }
    }

    private func iconButton(_ title: LocalizedStringKey, _ symbol: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: symbol) }
            .buttonStyle(GlassIconButtonStyle(size: Self.buttonSize))
            .help(Text(title))
            .accessibilityLabel(Text(title))
    }
}
