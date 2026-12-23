import GlassUI
import SwiftUI

/// Daftar unduhan. Tombol dan pencarian ada di toolbar jendela; bilah sementara (pilihan, hitung
/// mundur, versi baru) melayang di bawah sebagai kaca, dan isi daftar lewat di bawah keduanya.
struct DownloadListView: View {
    @Bindable var store: DownloadStore
    let finish: FinishCoordinator
    @Bindable var ui: UIState
    let updates: UpdateChecker

    @FocusState private var listFocused: Bool

    var body: some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .floatingBar { floatingBars }
            .fadingUnderToolbar()
            .background { Color(nsColor: .windowBackgroundColor).ignoresSafeArea() }
            .navigationTitle(title)
            .navigationSubtitle(subtitle)
            .searchable(text: $store.searchText, isPresented: $ui.isSearching, placement: .toolbar, prompt: "Search")
            .toolbar { toolbarContent }
    }

    // MARK: Isi

    @ViewBuilder
    private var content: some View {
        if store.items.isEmpty && store.scheduled.isEmpty {
            emptyState.transition(.materialize)
        } else {
            ScrollViewReader { proxy in
                ScrollView {
                    // Berganti filter mengganti seluruh isi dengan pudar singkat. Menggeser tiap baris ke
                    // tempat barunya hanya ramai, karena isinya memang daftar yang lain.
                    LazyVStack(alignment: .leading, spacing: 0) { rows }
                        .motion(value: store.visibleScheduled.map(\.id))
                        .motion(value: store.displayedItems.map(\.id))
                        .id(store.selection)
                        .transition(.asymmetric(insertion: .opacity, removal: .identity))
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                }
                // `.edit`: fokus didapat dengan klik, tanpa perlu Full Keyboard Access.
                .focusable(true, interactions: .edit)
                .focused($listFocused)
                .focusEffectDisabled()
                .motion(GlassMotion.touch, value: store.selection)
                .onChange(of: store.selection) { proxy.scrollTo(store.selection, anchor: .top) }
                .onKeyPress(keys: [.upArrow, .downArrow]) { press in
                    let step = press.key == .upArrow ? -1 : 1
                    guard let id = store.moveSelection(by: step, extending: press.modifiers.contains(.shift)) else {
                        return .ignored
                    }
                    withAnimation(GlassMotion.touch) { proxy.scrollTo(id) }
                    return .handled
                }
                .onKeyPress(.return) {
                    guard !store.isSelecting, let item = store.selectedItem else { return .ignored }
                    ui.showDownloadWindow(item.id)
                    return .handled
                }
                .onKeyPress(.escape) {
                    guard !store.selectedIDs.isEmpty else { return .ignored }
                    store.endSelecting()
                    return .handled
                }
                // Tombol ⌫ mengirim U+007F; `.delete` bawaan SwiftUI (U+0008) tidak cocok dengannya.
                .onKeyPress(keys: [KeyEquivalent("\u{7f}"), .delete, .deleteForward]) { _ in
                    guard store.selectedVisibleCount > 0 else { return .ignored }
                    askToDeleteSelection()
                    return .handled
                }
            }
        }
    }

    @ViewBuilder
    private var rows: some View {
        ForEach(store.visibleScheduled) { item in
            ScheduledRow(item: item, store: store) {
                ui.pendingDeletion = store.deletionRequest(downloads: [], scheduled: [item.id])
            }
            .transition(.materialize)
        }
        ForEach(store.displayedItems) { item in
            DownloadCardView(
                model: item.cardModel, actions: actions(for: item),
                isSelected: store.selectedIDs.contains(item.id), isSelecting: store.isSelecting
            )
            .equatable()
            .onTapGesture { clicked(item.id) }
            .overlay(alignment: .leading) {
                // Tepat di atas ikon berkas.
                if item.snapshot.state == .completed && !store.isSelecting {
                    FileDragHandle(
                        file: item.destination, onClick: { clicked(item.id) },
                        onMoved: { store.fileMoved(item.id, to: $0) }
                    )
                    .frame(width: 52)
                    .accessibilityHidden(true)
                }
            }
            .contextMenu { contextMenu(for: item) }
            .transition(.materialize)
        }
        if store.visibleItems.isEmpty && store.visibleScheduled.isEmpty {
            nothingHere.frame(maxWidth: .infinity).padding(.top, 80).transition(.materialize)
        }
    }

    private var bannerUpdate: AvailableUpdate? {
        updates.bannerDismissed ? nil : updates.availableUpdate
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

    /// Ada unduhan, tetapi tidak ada yang cocok dengan pilihan sidebar atau pencarian.
    @ViewBuilder
    private var nothingHere: some View {
        if store.isSearching {
            ContentUnavailableView {
                Label("No results", systemImage: "magnifyingglass")
            } description: {
                Text("Nothing here matches “\(store.searchText)”.")
            } actions: {
                Button("Clear Search") { store.searchText = "" }.glassButtons()
            }
        } else {
            switch store.selection {
            case .all: EmptyView()
            case .downloading: ContentUnavailableView("Nothing downloading", systemImage: "arrow.down.circle")
            case .paused: ContentUnavailableView("No paused downloads", systemImage: "pause.circle")
            case .completed: ContentUnavailableView("No completed downloads", systemImage: "checkmark.circle")
            case .failed: ContentUnavailableView("No failed downloads", systemImage: "exclamationmark.triangle")
            case .category(let category):
                ContentUnavailableView("No downloads in \(category.title)", systemImage: category.symbolName)
            }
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
        let scheduled = store.visibleScheduled.count
        var parts = ["\(shown) \(shown == 1 ? "download" : "downloads")"]
        let active = store.visibleItems.count { $0.snapshot.state == .downloading }
        if active > 0 { parts.append("\(active) active") }
        if scheduled > 0 { parts.append("\(scheduled) scheduled") }
        return parts.joined(separator: " • ")
    }

    // MARK: Toolbar

    /// Toolbar asli jendela: di macOS 26+ sistem sendiri yang membuat kelompok kaca dan efek tepinya.
    @ToolbarContentBuilder
    private var toolbarContent: some ToolbarContent {
        ToolbarItem(placement: .primaryAction) {
            Button("Add Download", systemImage: "plus") { ui.showAddSheet = true }.help("Add Download (⌘N)")
        }
        ToolbarGap()
        ToolbarItemGroup(placement: .primaryAction) {
            Button("Pause All", systemImage: "pause.fill") { store.pauseAll() }
                .help("Pause All")
                .disabled(store.activeCount == 0)
            Button("Resume All", systemImage: "play.fill") { store.resumeAll() }
                .help("Resume All")
                .disabled(store.count(for: .paused) == 0)
        }
        ToolbarGap()
        ToolbarItemGroup(placement: .primaryAction) {
            sortMenu
            Button("Select", systemImage: "checklist") {
                store.startSelecting()
                listFocused = true
            }
            .help("Select")
            .disabled(store.visibleItems.isEmpty || store.showsSelectionBar)
            Button("Remove All", systemImage: "trash") { ui.pendingDeletion = store.deletionRequestForVisible() }
                .help("Remove All")
                .disabled(store.visibleItems.isEmpty && store.visibleScheduled.isEmpty)
        }
        ToolbarGap()
        ToolbarItem(placement: .primaryAction) {
            Button("Inspector", systemImage: "sidebar.trailing") { ui.showInspector.toggle() }
                .help(ui.showInspector ? "Hide Inspector" : "Show Inspector")
        }
    }

    private var sortMenu: some View {
        Menu("Sort", systemImage: "arrow.up.arrow.down") {
            Picker("Sort By", selection: $store.sortOrder) {
                ForEach(DownloadSortOrder.allCases) { Text($0.title).tag($0) }
            }
            .pickerStyle(.inline)
        }
        .menuIndicator(.hidden)
        .help("Sort: \(store.sortOrder.title)")
    }

    // MARK: Bilah melayang

    /// Satu wadah kaca, jadi bilah yang muncul berdekatan menyatu dan berpisah seperti cairan.
    private var floatingBars: some View {
        GlassGroup(spacing: GlassMetrics.grid * 2) {
            VStack(spacing: GlassMetrics.grid) {
                if let update = bannerUpdate {
                    UpdateBanner(updates: updates, update: update).transition(.materialize(scale: 0.9, anchor: .bottom))
                }
                if let pending = finish.pending {
                    FinishBanner(pending: pending, finish: finish).transition(.materialize(scale: 0.9, anchor: .bottom))
                }
                if store.showsSelectionBar {
                    selectionToolbar.transition(.materialize(scale: 0.9, anchor: .bottom))
                }
            }
            .padding(.horizontal, 20)
            .padding(.bottom, hasFloatingBar ? 16 : 0)
            .frame(maxWidth: .infinity)
        }
        .motion(value: [bannerUpdate != nil, finish.pending != nil, store.showsSelectionBar])
    }

    private var hasFloatingBar: Bool {
        bannerUpdate != nil || finish.pending != nil || store.showsSelectionBar
    }

    /// Muncul selama beberapa unduhan ditandai. Pintasan tombolnya hanya berlaku selagi tampil,
    /// dan mengalah saat kolom pencarian sedang diketik.
    private var selectionToolbar: some View {
        GlassToolbar {
            Text("\(store.selectedVisibleCount) selected")
                .font(.callout.weight(.semibold))
                .monospacedDigit()
                .contentTransition(.numericText(value: Double(store.selectedVisibleCount)))
                .motion(value: store.selectedVisibleCount)
                .fixedSize()
                .padding(.horizontal, 12)
            GlassToolbarDivider()
            if store.allVisibleSelected {
                GlassToolbarButton("Deselect All", systemImage: "circle") { store.deselectAll() }
                    .keyboardShortcut(ui.isSearching ? nil : KeyboardShortcut("a", modifiers: [.command, .shift]))
            } else {
                GlassToolbarButton("Select All", systemImage: "checklist") { store.selectAllVisible() }
                    .disabled(store.visibleItems.isEmpty)
                    .keyboardShortcut(ui.isSearching ? nil : KeyboardShortcut("a"))
            }
            GlassToolbarButton("Remove", systemImage: "trash") { askToDeleteSelection() }
                .disabled(store.selectedVisibleCount == 0)
            GlassToolbarDivider()
            GlassToolbarButton("Done", systemImage: "xmark") { store.endSelecting() }
                .keyboardShortcut(ui.isSearching ? nil : .cancelAction)
        }
    }

    /// Satu gesture saja: dengan `onTapGesture(count: 2)` terpisah, SwiftUI menahan klik tunggal
    /// ratusan milidetik untuk menunggu klik kedua. Klik ganda dibaca dari event-nya.
    private func clicked(_ id: UInt64) {
        listFocused = true // supaya panah, Return, dan ⌫ langsung berlaku untuk kartu ini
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
            Button("Remove \(store.selectedVisibleCount) Selected…", role: .destructive) { askToDeleteSelection() }
            Divider()
        }
        Button("Show Download Window") { ui.showDownloadWindow(item.id) }
        Button("Show in Finder") { FileActions.reveal(item.destination) }
        if let link = item.sourceURL {
            Button("Copy Link") { FileActions.copyLink(link) }
        }
        Divider()
        Button("Remove…", role: .destructive) { askToDelete(item) }
        if store.count(for: .completed) > 0 {
            Button("Remove All Completed…") { askToDeleteCompleted() }
        }
        Button("Remove All…", role: .destructive) { ui.pendingDeletion = store.deletionRequestForVisible() }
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
        GlassToolbar(tint: .orange.opacity(0.35)) {
            Image(systemName: "timer").font(.title3).padding(.leading, 8)
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                Text("\(pending.action.phrase) in \(finish.secondsRemaining) s")
                    .monospacedDigit()
                    .contentTransition(.numericText(countsDown: true))
                    .motion(value: finish.secondsRemaining)
            }
            .padding(.horizontal, 6)
            .fixedSize()
            GlassToolbarDivider()
            Button("Cancel") { finish.cancel() }
            Button("Now") { finish.performNow() }
        }
        .buttonStyle(GlassToolbarButtonStyle())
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
            FileTypeIcon(fileName: item.fileName, size: 40)
            VStack(alignment: .leading, spacing: 5) {
                Text(item.fileName)
                    .font(.body.weight(.medium))
                    .lineLimit(1)
                    .truncationMode(.middle)
                Label("Starts \(item.startAt.formatted(date: .abbreviated, time: .shortened))", systemImage: "clock")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer()
            Button("Start Now") { store.startScheduledNow(item.id) }
                .buttonStyle(GlassToolbarButtonStyle())
                .fixedSize()
            Button("Remove", systemImage: "xmark", action: askToDelete)
                .labelStyle(.iconOnly)
                .buttonStyle(GlassIconButtonStyle())
                .help("Remove from List")
        }
        .listRow()
    }
}

/// Jarak antarkelompok tombol toolbar. Di macOS 26+ inilah yang memisahkan kapsul kacanya.
private struct ToolbarGap: ToolbarContent {
    var body: some ToolbarContent {
        if #available(macOS 26.0, *) {
            ToolbarSpacer(.fixed, placement: .primaryAction)
        }
    }
}

extension View {
    /// Isi memudar di bawah toolbar, bukan terpotong garis. Efek tepi milik sistem ikut hilang bersama
    /// latar toolbar yang disembunyikan, jadi gradasinya digambar sendiri.
    fileprivate func fadingUnderToolbar() -> some View {
        let background = Color(nsColor: .windowBackgroundColor)
        return safeAreaInset(edge: .top, spacing: 0) {
            Color.clear
                .frame(height: 8)
                .background {
                    LinearGradient(
                        stops: [
                            .init(color: background, location: 0), .init(color: background.opacity(0.85), location: 0.7),
                            .init(color: background.opacity(0), location: 1),
                        ], startPoint: .top, endPoint: .bottom
                    )
                    .ignoresSafeArea(edges: .top)
                }
                .allowsHitTesting(false)
        }
    }

    /// Bilah di tepi bawah yang melayang di atas isi gulir. Di macOS 26+ isi di bawahnya melebur halus.
    @ViewBuilder
    fileprivate func floatingBar<Bar: View>(@ViewBuilder _ bar: () -> Bar) -> some View {
        if #available(macOS 26.0, *) {
            safeAreaBar(edge: .bottom, spacing: 0, content: bar)
        } else {
            safeAreaInset(edge: .bottom, spacing: 0, content: bar)
        }
    }
}
