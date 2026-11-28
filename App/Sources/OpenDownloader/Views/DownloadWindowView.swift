import AppKit
import Combine
import GlassUI
import SwiftUI

/// Jendela kecil untuk satu unduhan: progres, kecepatan, sisa waktu, dan kontrolnya.
/// Menutup jendela tidak menghentikan unduhan.
struct DownloadWindowView: View {
    let model: AppModel
    let downloadID: UInt64?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Group {
            if let store = model.store, let downloadID, let item = store.item(downloadID) {
                DownloadDetail(store: store, item: item, close: { dismiss() })
            } else {
                // Dibatalkan, dibersihkan dari daftar, atau jendela sisa sesi sebelumnya.
                // Ditutup lewat `NSWindow`: `dismiss()` tidak menutup jendela yang dipulihkan SwiftUI.
                Color.clear.frame(height: 1).background(
                    WindowAccessor { window in DispatchQueue.main.async { window.close() } })
            }
        }
        .frame(width: 460)
        .background { Color(nsColor: .windowBackgroundColor).ignoresSafeArea() }
        .background(WindowAccessor { [model] window in
            if let downloadID { model.downloadWindows.windowAppeared(window, for: downloadID) }
        })
    }
}

/// Konfirmasi hapus milik jendela ini. Bukan `@State`: lihat `GlassUI/HoverState.swift`.
private final class DeletionPrompt: ObservableObject {
    @Published var request: DeletionRequest?
}

private struct DownloadDetail: View {
    let store: DownloadStore
    let item: DownloadItem
    let close: () -> Void
    @StateObject private var prompt = DeletionPrompt()

    var body: some View {
        let card = item.cardModel
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                FileTypeIcon(fileName: item.title, size: 44)
                VStack(alignment: .leading, spacing: 4) {
                    Text(item.title).font(.headline).lineLimit(2).truncationMode(.middle)
                    HStack(spacing: 8) {
                        StatusBadge(card.status)
                        Text(card.host ?? "").font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                Spacer(minLength: 0)
            }

            HStack(spacing: 12) {
                ProgressBarView(fraction: card.fraction, status: card.status)
                if let fraction = card.fraction {
                    Text(card.status == .completed ? "100%" : Formatting.percent(fraction: fraction))
                        .font(.title3.weight(.semibold))
                        .monospacedDigit()
                        .frame(minWidth: 52, alignment: .trailing)
                }
            }

            // Satu-satunya info kecepatan di jendela ini, di baris yang sama dengan ukuran dan sisa waktu.
            Text(card.status == .downloading ? "\(Formatting.speed(card.speedBytesPerSecond)) • \(card.detail())" : card.detail())
                .font(.callout)
                .monospacedDigit()
                .foregroundStyle(.secondary)
                .textSelection(.enabled)
                .lineLimit(4)
                .fixedSize(horizontal: false, vertical: true)

            if card.status != .completed && card.status != .cancelled {
                resumeNote(item.snapshot.resumable)
            }

            Text(item.destination.deletingLastPathComponent().path)
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(.middle)

            if card.status != .completed && card.status != .cancelled {
                Toggle(
                    "Show this window when the download completes",
                    isOn: Binding(
                        get: { store.showsCompletionWindow(item.id) },
                        set: { store.setShowsCompletionWindow($0, for: item.id) })
                )
                .toggleStyle(.checkbox)
            }

            Divider()

            buttons(card.status)
        }
        .padding(20)
        .sheet(item: $prompt.request) { request in
            DeleteConfirmationView(
                request: request,
                cancel: { prompt.request = nil },
                confirm: { trashFiles in
                    prompt.request = nil
                    store.delete(request, trashFiles: trashFiles)
                    close()
                })
        }
    }

    /// Satu baris pendek; penjelasannya ada di tooltip.
    private func resumeNote(_ resumable: Bool?) -> some View {
        let note: (text: String, symbol: String, color: Color, help: String) =
            switch resumable {
            case true?:
                ("Resume supported", "checkmark.circle.fill", .green,
                 "Pause and continue later, as long as OpenDownloader stays open.")
            case false?:
                ("No resume · pausing starts over", "exclamationmark.triangle.fill", .orange,
                 "This download can't continue from where it stopped. Pausing or retrying starts from the beginning.")
            case nil:
                ("Checking resume support…", "ellipsis.circle", .secondary, "Waiting for the server.")
            }
        return Label {
            Text(note.text).foregroundStyle(.secondary)
        } icon: {
            Image(systemName: note.symbol).foregroundStyle(note.color)
        }
        .font(.caption)
        .help(note.help)
    }

    // Sengaja tanpa tombol default: jendela ini merebut fokus saat unduhan mulai, jadi Return yang
    // sedang diketik di aplikasi lain tidak boleh menjeda, membatalkan, atau membuka apa pun.
    private func buttons(_ status: DownloadStatus) -> some View {
        HStack {
            // Berkasnya baru ada setelah selesai; sebelum itu yang berguna adalah menyingkirkan jendela.
            if status == .completed {
                Button("Show in Finder") { FileActions.reveal(item.destination) }
            } else {
                Button("Hide", action: close)
                    .help("The download continues. Double-click it in the list to show this window again.")
            }
            Spacer()
            switch status {
            case .downloading:
                cancelButton
                Button("Pause") { store.pause(item.id) }
            case .paused:
                cancelButton
                Button("Resume") { store.resume(item.id) }
            case .failed:
                cancelButton
                Button("Retry") { store.resume(item.id) }
            case .completed:
                Button("Close", action: close)
                Button("Open") {
                    FileActions.open(item.destination)
                    close()
                }
            case .cancelled:
                Button("Close", action: close)
            }
        }
    }

    private var cancelButton: some View {
        Button("Cancel Download…", role: .destructive) {
            prompt.request = store.deletionRequest(downloads: [item.id])
        }
    }
}

/// Memberi tahu `NSWindow` tempat view ini dipasang.
private struct WindowAccessor: NSViewRepresentable {
    let onWindow: (NSWindow) -> Void

    func makeNSView(context: Context) -> NSView { AccessorView(onWindow) }
    func updateNSView(_ nsView: NSView, context: Context) {}

    private final class AccessorView: NSView {
        private let onWindow: (NSWindow) -> Void

        init(_ onWindow: @escaping (NSWindow) -> Void) {
            self.onWindow = onWindow
            super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { fatalError("tidak dipakai") }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let window { onWindow(window) }
        }
    }
}
