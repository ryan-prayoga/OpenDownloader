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
                    InspectorView(item: store.selectedItem)
                        .frame(width: Self.inspectorWidth)
                        .frame(maxHeight: .infinity)
                        .glassSurface(in: RoundedRectangle(cornerRadius: GlassMetrics.panelRadius, style: .continuous))
                        .padding([.trailing, .bottom], 10)
                        .transition(.move(edge: .trailing).combined(with: .opacity))
                }
            }
            .motion(value: ui.showInspector)
            .background { Color(nsColor: .windowBackgroundColor).ignoresSafeArea() }
        }
        // Tanpa pita latar: tombolnya kaca sendiri-sendiri dan isi daftar terlihat lewat di bawahnya.
        .toolbarBackground(.hidden, for: .windowToolbar)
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
        .motion(value: ui.isDropTargeted)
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
            .transition(.materialize(scale: 0.98))
    }
}
