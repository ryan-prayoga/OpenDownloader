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
                    // Tanpa ini semua jendela bernama "Download" di menu Window dan Mission Control.
                    .navigationTitle(item.title)
            } else {
                // Dibatalkan, dibersihkan dari daftar, atau jendela sisa sesi sebelumnya.
                // Ditutup lewat `NSWindow`: `dismiss()` tidak menutup jendela yang dipulihkan SwiftUI.
                Color.clear.frame(height: 1).background(
                    WindowAccessor { window in DispatchQueue.main.async { window.close() } })
            }
        }
        .frame(width: 460)
        .translucentWindow()
        .background(WindowAccessor { [model] window in
            if let downloadID { model.downloadWindows.windowAppeared(window, for: downloadID) }
        })
    }
}

extension View {
    /// Latar jendela kecil yang tembus pandang, seperti panel sistem. macOS 14 memakai latar biasa.
    @ViewBuilder
    fileprivate func translucentWindow() -> some View {
        if #available(macOS 15.0, *) {
            containerBackground(.regularMaterial, for: .window).toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
        } else {
            background { Color(nsColor: .windowBackgroundColor).ignoresSafeArea() }
        }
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
        let isActive = card.status != .completed && card.status != .cancelled
        // Urutan menurut kepentingan: berkas apa, sejauh mana, opsi, lalu tindakan.
        VStack(alignment: .leading, spacing: GlassMetrics.dialogSpacing) {
            identity(host: card.host)

            VStack(alignment: .leading, spacing: 8) {
                progress(card)
                // Hanya keadaan yang perlu diketahui sebelum menekan Pause; sisanya ada di inspector.
                if isActive && item.snapshot.resumable == false {
                    noResumeWarning
                }
            }

            if isActive {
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
        .controlSize(.large)
        .glassButtons()
        .padding(GlassMetrics.dialogInset)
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

    /// Nama berkas, asalnya, dan tempat menyimpannya.
    private func identity(host: String?) -> some View {
        let folder = item.destination.deletingLastPathComponent().path
        return HStack(alignment: .top, spacing: 12) {
            FileTypeIcon(fileName: item.title, size: 44)
            VStack(alignment: .leading, spacing: 4) {
                Text(item.title).font(.headline).lineLimit(2).truncationMode(.middle)
                Group {
                    if let host {
                        Label(host, systemImage: "globe")
                    }
                    Label((folder as NSString).abbreviatingWithTildeInPath, systemImage: "folder")
                        .help(folder)
                }
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(.middle)
            }
            Spacer(minLength: 0)
        }
    }

    /// Satu blok: persen, status, dan sisa waktu di atas bar; ukuran dan kecepatan di bawahnya.
    private func progress(_ card: DownloadCardModel) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                if let fraction = card.fraction {
                    Text(card.status == .completed ? "100%" : Formatting.percent(fraction: fraction))
                        .font(.title2.weight(.semibold))
                        .contentTransition(.numericText(value: fraction))
                        .motion(value: Formatting.percent(fraction: fraction))
                }
                StatusBadge(card.status)
                Spacer(minLength: 8)
                if let timeRemaining = card.timeRemaining {
                    Text(timeRemaining).font(.callout)
                }
            }
            .monospacedDigit()

            ProgressBarView(fraction: card.fraction, status: card.status)

            if card.status == .failed, let message = card.errorMessage {
                Text(message)
                    .font(.callout)
                    .textSelection(.enabled)
                    .lineLimit(4)
                    .fixedSize(horizontal: false, vertical: true)
            }

            HStack {
                Text(card.sizeText()).textSelection(.enabled)
                Spacer(minLength: 8)
                // Satu-satunya info kecepatan di jendela ini.
                if card.status == .downloading {
                    Text(Formatting.speed(card.speedBytesPerSecond))
                }
            }
            .font(.callout)
            .monospacedDigit()
            .foregroundStyle(.secondary)
        }
    }

    /// Satu baris pendek; penjelasannya ada di tooltip.
    private var noResumeWarning: some View {
        Label {
            Text("No resume · pausing starts over")
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
        }
        .font(.callout)
        .help("This download can't continue from where it stopped. Pausing or retrying starts from the beginning.")
    }

    // Sengaja tanpa tombol default: jendela ini merebut fokus saat unduhan mulai, jadi Return yang
    // sedang diketik di aplikasi lain tidak boleh menjeda, membatalkan, atau membuka apa pun.
    private func buttons(_ status: DownloadStatus) -> some View {
        HStack {
            // Tindakan destruktif sendirian di kiri, jauh dari tombol yang sering ditekan.
            switch status {
            case .downloading, .paused:
                removeButton("Cancel Download…")
            case .failed:
                removeButton("Remove from List…")
            case .completed:
                Button("Show in Finder") { FileActions.reveal(item.destination) }
            case .cancelled:
                EmptyView()
            }
            Spacer()
            // Berkasnya baru ada setelah selesai; sebelum itu yang berguna adalah menyingkirkan jendela.
            if status == .downloading || status == .paused {
                Button("Hide", action: close)
                    .help(
                        status == .downloading
                            ? "The download continues. Double-click it in the list to show this window again."
                            : "The download stays paused. Double-click it in the list to show this window again.")
            } else {
                Button("Close", action: close)
            }
            switch status {
            case .downloading:
                Button("Pause") { store.pause(item.id) }
            case .paused:
                Button("Resume") { store.resume(item.id) }
            case .failed:
                Button("Retry") { store.resume(item.id) }
            case .completed:
                Button("Open") {
                    FileActions.open(item.destination)
                    close()
                }
            case .cancelled:
                EmptyView()
            }
        }
    }

    private func removeButton(_ title: LocalizedStringKey) -> some View {
        Button(title, role: .destructive) {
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
