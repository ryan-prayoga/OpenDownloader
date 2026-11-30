import GlassUI
import SwiftUI

/// Jendela utama: sidebar, daftar unduhan, dan inspector.
struct MainView: View {
    let store: DownloadStore
    let finish: FinishCoordinator
    @Bindable var ui: UIState
    let updates: UpdateChecker

    private static let inspectorWidth: CGFloat = 300

    private var errorBinding: Binding<Bool> {
        Binding(
            get: { store.lastError != nil && !ui.showAddSheet && ui.pendingDeletion == nil },
            set: { if !$0 { store.lastError = nil } })
    }

    var body: some View {
        // Sidebar kiri permanen: membukanya lagi membuat semua kolom bergeser keluar jendela
        // lalu meloncat kembali.
        NavigationSplitView(columnVisibility: .constant(.all)) {
            SidebarView(store: store)
                .navigationSplitViewColumnWidth(
                    min: SidebarWidth.minimum, ideal: SidebarWidth.ideal, max: SidebarWidth.maximum)
                .toolbar(removing: .sidebarToggle)
        } detail: {
            // Panel kanan biasa, bukan `.inspector`: yang bawaan juga membuat semuanya bergeser
            // saat dibuka.
            HStack(spacing: 0) {
                DownloadListView(store: store, finish: finish, ui: ui, updates: updates)
                    .frame(minWidth: 0, maxWidth: .infinity)
                if ui.showInspector {
                    HStack(spacing: 0) {
                        Divider().ignoresSafeArea()
                        InspectorView(item: store.selectedItem)
                            .frame(width: Self.inspectorWidth)
                            .frame(maxHeight: .infinity)
                    }
                    .background(Color(nsColor: .windowBackgroundColor).ignoresSafeArea())
                    .transition(.move(edge: .trailing))
                }
            }
            .animation(GlassMotion.spring, value: ui.showInspector)
        }
        // Judul disembunyikan dan tombol ada di toolbar kapsul, jadi latar titlebar hanya jadi pita kosong.
        .toolbarBackground(.hidden, for: .windowToolbar)
        .hidingWindowTitle()
        .sheet(isPresented: $ui.showAddSheet) {
            AddDownloadSheet(store: store, ui: ui)
        }
        .sheet(item: $ui.pendingDeletion) { request in
            DeleteConfirmationView(
                request: request,
                cancel: { ui.pendingDeletion = nil },
                confirm: { trashFiles in
                    ui.pendingDeletion = nil
                    store.delete(request, trashFiles: trashFiles)
                })
        }
        .alert("Something went wrong", isPresented: errorBinding) {
            Button("OK") { store.lastError = nil }
        } message: {
            Text(store.lastError ?? "")
        }
        .dropDestination(for: URL.self) { urls, _ in
            DropHandling.handle(urls: urls, into: store)
        } isTargeted: { ui.isDropTargeted = $0 }
        .dropDestination(for: String.self) { texts, _ in
            DropHandling.handle(text: texts.joined(separator: "\n"), into: store)
        }
        .overlay { if ui.isDropTargeted { DropOverlay() } }
        .animation(GlassMotion.spring, value: ui.isDropTargeted)
    }
}

extension View {
    /// Judul di toolbar. `titleVisibility` saja tidak cukup; di macOS 14 hanya itu yang tersedia.
    @ViewBuilder
    fileprivate func hidingWindowTitle() -> some View {
        if #available(macOS 15.0, *) {
            toolbar(removing: .title)
        } else {
            self
        }
    }
}

/// Penanda saat tautan diseret ke atas jendela.
private struct DropOverlay: View {
    var body: some View {
        RoundedRectangle(cornerRadius: 28, style: .continuous)
            .strokeBorder(Color.accentColor, style: StrokeStyle(lineWidth: 3, dash: [10, 8]))
            .background(Color.accentColor.opacity(0.08), in: RoundedRectangle(cornerRadius: 28, style: .continuous))
            .overlay {
                Label("Drop links to download", systemImage: "arrow.down.circle.fill")
                    .font(.title2.weight(.semibold))
                    .padding(.horizontal, 24)
                    .padding(.vertical, 14)
                    .glassSurface(in: Capsule())
            }
            .padding(12)
            .allowsHitTesting(false)
            .transition(.opacity)
    }
}
