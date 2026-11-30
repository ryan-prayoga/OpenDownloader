import GlassUI
import SwiftUI

/// Panel kanan: informasi berkas untuk unduhan terpilih.
struct InspectorView: View {
    let item: DownloadItem?

    var body: some View {
        if let item {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    HStack(spacing: 12) {
                        FileTypeIcon(fileName: item.title, size: 44)
                        VStack(alignment: .leading, spacing: 4) {
                            Text(item.title).font(.headline).lineLimit(2).truncationMode(.middle)
                            StatusBadge(item.cardModel.status)
                        }
                    }

                    section("Details") {
                        VStack(alignment: .leading, spacing: 8) {
                            detail("Source", item.sourceHost ?? "—")
                            detail("Category", item.category.title)
                            detail("Size", item.snapshot.totalBytes.map { Formatting.bytes($0) } ?? "Unknown")
                            detail("Received", Formatting.bytes(item.snapshot.downloadedBytes))
                            if item.snapshot.state != .completed {
                                detail("Resume", item.snapshot.resumable.map { $0 ? "Supported" : "Not supported" } ?? "Checking…")
                            }
                            detail("Location", item.destination.deletingLastPathComponent().path)
                        }
                    }

                    Button("Show in Finder") { FileActions.reveal(item.destination) }
                        .controlSize(.large)
                        .glassButtons()
                }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        } else {
            ContentUnavailableView("No selection", systemImage: "sidebar.trailing", description: Text("Select a download to see its details."))
        }
    }

    private func section<Content: View>(_ title: LocalizedStringKey, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
            content()
        }
    }

    private func detail(_ label: LocalizedStringKey, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(label).font(.caption).foregroundStyle(.secondary)
            Text(value).font(.callout).textSelection(.enabled).lineLimit(3).truncationMode(.middle)
        }
    }
}
