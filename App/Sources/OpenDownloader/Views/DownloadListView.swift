import GlassUI
import SwiftUI

/// Daftar kartu unduhan dengan toolbar kapsul kaca yang melayang di atasnya.
struct DownloadListView: View {
    let store: DownloadStore
    let finish: FinishCoordinator
    @Bindable var ui: UIState
    let updates: UpdateChecker

    var body: some View {
        ZStack(alignment: .top) {
            Color(nsColor: .windowBackgroundColor).ignoresSafeArea()
            content.frame(maxWidth: .infinity, maxHeight: .infinity)
            Group {
                if store.showsSelectionBar { selectionToolbar } else { toolbar }
            }
            .padding(.top, 10)
        }
    }

    // MARK: Isi

    @ViewBuilder
    private var content: some View {
        if store.visibleItems.isEmpty && store.scheduled.isEmpty && finish.pending == nil && bannerUpdate == nil {
            emptyState
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12) {
                    header
                    if let update = bannerUpdate { UpdateBanner(updates: updates, update: update) }
                    if let pending = finish.pending { FinishBanner(pending: pending, finish: finish) }
                    ForEach(store.scheduled) { item in
                        ScheduledRow(item: item, store: store) {
                            ui.pendingDeletion = store.deletionRequest(downloads: [], scheduled: [item.id])
                        }
                    }
                    ForEach(store.displayedItems) { item in
                        DownloadCardView(
                            model: item.cardModel, actions: actions(for: item),
                            isSelected: store.selectedIDs.contains(item.id), isSelecting: store.isSelecting
                        )
                        .onTapGesture { clicked(item.id) }
                        .contextMenu { contextMenu(for: item) }
                        .transition(.asymmetric(insertion: .scale(scale: 0.96).combined(with: .opacity), removal: .opacity))
                    }
                }
                .padding(.horizontal, 20)
                .padding(.top, 64)
                .padding(.bottom, 24)
                .animation(GlassMotion.spring, value: store.visibleItems.map(\.id))
            }
        }
    }

    private var bannerUpdate: AvailableUpdate? {
        updates.bannerDismissed ? nil : updates.availableUpdate
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.largeTitle.bold())
            Text(subtitle).font(.callout).foregroundStyle(.secondary).monospacedDigit()
        }
        .padding(.bottom, 8)
    }

    private var emptyState: some View {
        ContentUnavailableView {
            Label("No downloads", systemImage: "arrow.down.circle")
        } description: {
            Text("Drop a link here, or press ⌘N to add one.")
        } actions: {
            Button("Add Download…") { ui.showAddSheet = true }
                .controlSize(.large)
                .glassButtons(prominent: true)
        }
    }

    private var title: LocalizedStringKey {
        switch store.selection {
        case .all: "All Downloads"
        case .downloading: "Downloading"
        case .paused: "Paused"
        case .completed: "Completed"
        case .failed: "Failed"
        case .category(let category): LocalizedStringKey(category.title)
        }
    }

    private var subtitle: String {
        let shown = store.visibleItems.count
        let noun = shown == 1 ? "download" : "downloads"
        guard store.activeCount > 0 else { return "\(shown) \(noun)" }
        return "\(shown) \(noun) • \(store.activeCount) active"
    }

    // MARK: Toolbar

    private var toolbar: some View {
        GlassToolbar {
            GlassToolbarButton("Add URL", systemImage: "plus") { ui.showAddSheet = true }
            GlassToolbarDivider()
            GlassToolbarButton("Pause All", systemImage: "pause.fill") { store.pauseAll() }
                .disabled(store.activeCount == 0)
            GlassToolbarButton("Resume All", systemImage: "play.fill") { store.resumeAll() }
                .disabled(store.count(for: .paused) == 0)
            GlassToolbarButton("Select", systemImage: "checklist", showsTitle: false) { store.startSelecting() }
                .disabled(store.visibleItems.isEmpty)
            GlassToolbarButton("Delete All", systemImage: "trash", showsTitle: false) {
                ui.pendingDeletion = store.deletionRequestForVisible()
            }
            .disabled(store.visibleItems.isEmpty && (store.selection != .all || store.scheduled.isEmpty))
            GlassToolbarDivider()
            GlassToolbarButton("Inspector", systemImage: "sidebar.trailing", showsTitle: false) {
                ui.showInspector.toggle()
            }
            SettingsLink {
                Label("Settings", systemImage: "gearshape").labelStyle(.iconOnly)
            }
            .buttonStyle(GlassToolbarButtonStyle())
            .help("Settings")
        }
    }

    /// Pengganti toolbar selama beberapa unduhan ditandai. Pintasan tombolnya hanya berlaku selagi tampil.
    private var selectionToolbar: some View {
        GlassToolbar {
            Text("\(store.selectedVisibleCount) selected")
                .font(.callout.weight(.semibold))
                .monospacedDigit()
                .padding(.horizontal, 12)
            GlassToolbarDivider()
            if store.allVisibleSelected {
                GlassToolbarButton("Deselect All", systemImage: "circle") { store.deselectAll() }
                    .keyboardShortcut("a", modifiers: [.command, .shift])
            } else {
                GlassToolbarButton("Select All", systemImage: "checklist") { store.selectAllVisible() }
                    .disabled(store.visibleItems.isEmpty)
                    .keyboardShortcut("a")
            }
            GlassToolbarButton("Delete", systemImage: "trash") { askToDeleteSelection() }
                .disabled(store.selectedVisibleCount == 0)
                // Tombol ⌫ mengirim U+007F; `.delete` bawaan SwiftUI (U+0008) tidak cocok dengannya.
                .keyboardShortcut(KeyEquivalent("\u{7f}"), modifiers: [])
            GlassToolbarDivider()
            GlassToolbarButton("Done", systemImage: "xmark") { store.endSelecting() }
                .keyboardShortcut(.cancelAction)
        }
    }

    /// Satu gesture saja: dengan `onTapGesture(count: 2)` terpisah, SwiftUI menahan klik tunggal
    /// ratusan milidetik untuk menunggu klik kedua. Klik ganda dibaca dari event-nya.
    private func clicked(_ id: UInt64) {
        if !store.isSelecting && NSApp.currentEvent?.clickCount == 2 {
            ui.showDownloadWindow(id)
        } else {
            store.select(id, Self.clickKind())
        }
    }

    /// Modifier saat kartu diklik: ⌘ menambah atau melepas satu, ⇧ memilih rentang.
    private static func clickKind() -> DownloadStore.SelectionClick {
        let flags = NSEvent.modifierFlags
        if flags.contains(.shift) { return .range }
        return flags.contains(.command) ? .toggle : .replace
    }

    private func askToDeleteSelection() {
        ui.pendingDeletion = store.deletionRequestForSelection()
    }

    private func actions(for item: DownloadItem) -> DownloadCardActions {
        DownloadCardActions(
            pause: { store.pause(item.id) },
            resume: { store.resume(item.id) },
            cancel: { askToDelete(item) },
            reveal: { FileActions.reveal(item.destination) },
            open: { FileActions.open(item.destination) },
            remove: { askToDelete(item) })
    }

    /// Menu klik kanan pada kartu. Semua pilihan hapus lewat konfirmasi.
    @ViewBuilder
    private func contextMenu(for item: DownloadItem) -> some View {
        // Klik kanan pada salah satu dari beberapa yang ditandai berlaku untuk semuanya.
        if store.selectedIDs.contains(item.id) && store.selectedVisibleCount > 1 {
            Button("Delete \(store.selectedVisibleCount) Selected…", role: .destructive) { askToDeleteSelection() }
            Divider()
        }
        Button("Show Download Window") { ui.showDownloadWindow(item.id) }
        Button("Show in Finder") { FileActions.reveal(item.destination) }
        Divider()
        Button("Delete…", role: .destructive) { askToDelete(item) }
        if store.count(for: .completed) > 0 {
            Button("Delete All Completed…") { askToDeleteCompleted() }
        }
        Button("Delete All…", role: .destructive) { ui.pendingDeletion = store.deletionRequestForVisible() }
    }

    private func askToDelete(_ item: DownloadItem) {
        ui.pendingDeletion = store.deletionRequest(downloads: [item.id])
    }

    private func askToDeleteCompleted() {
        ui.pendingDeletion = store.deletionRequest(
            downloads: store.items.filter { $0.snapshot.state == .completed }.map(\.id))
    }
}


/// Hitung mundur sebelum Mac ditidurkan/dimatikan atau aplikasi ditutup.
private struct FinishBanner: View {
    let pending: FinishCoordinator.Pending
    let finish: FinishCoordinator

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "timer").font(.title3)
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                Text("\(pending.action.phrase) in \(finish.secondsRemaining) s")
                    .monospacedDigit()
            }
            Spacer()
            Button("Cancel") { finish.cancel() }
            Button("Now") { finish.performNow() }
        }
        .glassButtons()
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .glassSurface(in: Capsule(), tint: .orange)
        .accessibilityElement(children: .contain)
    }
}

/// Unduhan yang menunggu waktu mulainya.
private struct ScheduledRow: View {
    let item: ScheduledDownload
    let store: DownloadStore
    let askToDelete: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "clock").font(.title3).foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(DestinationPlanner.fileName(from: URL(string: item.url) ?? URL(fileURLWithPath: "/download")))
                    .font(.headline)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text("Starts \(item.startAt.formatted(date: .abbreviated, time: .shortened))")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Button("Start Now") { store.startScheduledNow(item.id) }
            Button("Delete", systemImage: "xmark", action: askToDelete)
                .labelStyle(.iconOnly)
        }
        .glassButtons()
        .padding(16)
        .glassSurface(in: RoundedRectangle(cornerRadius: GlassMetrics.cardRadius, style: .continuous))
    }
}
