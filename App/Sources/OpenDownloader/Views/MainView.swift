import GlassUI
import SwiftUI

/// Jendela utama: sidebar, daftar unduhan, dan inspector.
struct MainView: View {
    let store: DownloadStore
    let finish: FinishCoordinator
    @Bindable var ui: UIState
    let updates: UpdateChecker

    private var errorBinding: Binding<Bool> {
        Binding(
            get: { store.lastError != nil && !ui.showAddSheet && ui.pendingDeletion == nil },
            set: { if !$0 { store.lastError = nil } })
    }

    var body: some View {
        NavigationSplitView {
            SidebarView(store: store)
                .navigationSplitViewColumnWidth(min: 190, ideal: 220, max: 280)
        } detail: {
            DownloadListView(store: store, finish: finish, ui: ui, updates: updates)
        }
        .inspector(isPresented: $ui.showInspector) {
            InspectorView(item: store.selectedItem)
                .inspectorColumnWidth(min: 260, ideal: 300, max: 380)
        }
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
