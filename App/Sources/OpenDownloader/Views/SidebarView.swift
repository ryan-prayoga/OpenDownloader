import GlassUI
import SwiftUI

struct SidebarView: View {
    let store: DownloadStore

    private var selection: Binding<SidebarSelection?> {
        Binding(
            get: { store.selection },
            set: { if let value = $0 { store.selection = value } })
    }

    var body: some View {
        List(selection: selection) {
            Section("Library") {
                row(.all, "All Downloads", "tray.full")
                row(.downloading, "Downloading", "arrow.down.circle")
                row(.completed, "Completed", "checkmark.circle")
                row(.paused, "Paused", "pause.circle")
                row(.failed, "Failed", "exclamationmark.triangle")
            }
            Section("Categories") {
                ForEach(DownloadCategory.allCases) { category in
                    row(.category(category), LocalizedStringKey(category.title), category.symbolName)
                }
            }
        }
        .listStyle(.sidebar)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            // Pengukur hanya tampil saat ada unduhan berjalan; saat idle isinya cuma "—" dan garis datar.
            if store.activeCount > 0 {
                SpeedGaugeView(samples: store.globalSpeedHistory, current: store.totalSpeed)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.2), value: store.activeCount > 0)
    }

    private func row(_ value: SidebarSelection, _ title: LocalizedStringKey, _ symbol: String) -> some View {
        Label(title, systemImage: symbol)
            .badge(store.count(for: value))
            .tag(value)
    }
}
