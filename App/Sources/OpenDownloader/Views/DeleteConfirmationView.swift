import Combine
import GlassUI
import SwiftUI

/// Pilihan di dialog; mulai dari "pertahankan berkas" setiap kali dialog dibuka.
/// Bukan `@State`: lihat `GlassUI/HoverState.swift`.
private final class DeleteOptions: ObservableObject {
    @Published var trashFiles = false
}

/// Konfirmasi sebelum menghapus unduhan, dengan pilihan ikut memindahkan berkasnya ke Trash.
/// Sengaja tanpa tombol default: Return yang tidak disengaja tidak boleh menghapus.
struct DeleteConfirmationView: View {
    let request: DeletionRequest
    let cancel: () -> Void
    let confirm: (_ trashFiles: Bool) -> Void
    @StateObject private var options = DeleteOptions()

    var body: some View {
        VStack(alignment: .leading, spacing: GlassMetrics.dialogSpacing) {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: "trash").font(.title).foregroundStyle(.red)
                VStack(alignment: .leading, spacing: 6) {
                    Text(request.title).font(.headline).lineLimit(3).truncationMode(.middle)
                    ForEach(request.consequences, id: \.self) { line in
                        Text(line).font(.callout).foregroundStyle(.secondary)
                    }
                }
                .fixedSize(horizontal: false, vertical: true)
            }

            if request.completed > 0 {
                VStack(alignment: .leading, spacing: GlassMetrics.grid) {
                    Toggle(isOn: $options.trashFiles) {
                        Text(
                            request.completed == 1
                                ? "Also move the downloaded file to the Trash"
                                : "Also move \(request.completed) downloaded files to the Trash")
                    }
                    .toggleStyle(.checkbox)
                    Text(
                        options.trashFiles
                            ? "You can restore from the Trash until it is emptied."
                            : "Downloaded files stay on your Mac."
                    )
                    .font(.caption)
                    .foregroundStyle(.secondary)
                }
                .glassBox()
            }

            HStack {
                Spacer()
                Button("Cancel", action: cancel).keyboardShortcut(.cancelAction)
                Button(options.trashFiles ? "Remove and Move to Trash" : "Remove", role: .destructive) { confirm(options.trashFiles) }
            }
        }
        .controlSize(.large)
        .glassButtons()
        .padding(GlassMetrics.dialogInset)
        .frame(width: 400)
    }
}
