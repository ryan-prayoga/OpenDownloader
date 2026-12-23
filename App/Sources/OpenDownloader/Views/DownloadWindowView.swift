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
                    // Untuk menu Window dan Mission Control. Tidak ditampilkan di titlebar, karena nama
                    // berkasnya sudah ada tepat di bawahnya.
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
            // Titlebar kosong, jadi jendela boleh diseret dari mana saja.
            window.isMovableByWindowBackground = true
            if let downloadID { model.downloadWindows.windowAppeared(window, for: downloadID) }
        })
    }
}

extension View {
    /// Latar jendela kecil yang tembus pandang, seperti panel sistem. macOS 14 memakai latar biasa.
    @ViewBuilder
    fileprivate func translucentWindow() -> some View {
        if #available(macOS 15.0, *) {
            containerBackground(.regularMaterial, for: .window)
                .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
                .toolbar(removing: .title)
        } else {
            background { Color(nsColor: .windowBackgroundColor).ignoresSafeArea() }
        }
    }
}

/// Konfirmasi hapus milik jendela ini. Bukan `@State`: lihat `GlassUI/HoverState.swift`.
private final class DeletionPrompt: ObservableObject {
    @Published var request: DeletionRequest?
}

/// Tanda centang sesaat setelah tautan disalin.
private final class CopyFeedback: ObservableObject {
    @Published private(set) var isShown = false
    private var reset: Task<Void, Never>?

    func show() {
        isShown = true
        reset?.cancel()
        reset = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1.5))
            if !Task.isCancelled { self?.isShown = false }
        }
    }
}

private struct DownloadDetail: View {
    let store: DownloadStore
    let item: DownloadItem
    let close: () -> Void
    @StateObject private var prompt = DeletionPrompt()
    @StateObject private var copied = CopyFeedback()

    var body: some View {
        let card = item.cardModel
        let isActive = card.status != .completed && card.status != .cancelled
        // Urutan menurut kepentingan: berkas apa, sejauh mana, opsi, lalu tindakan.
        VStack(alignment: .leading, spacing: 20) {
            HStack(spacing: 8) {
                identity(host: card.host)
                    .overlay {
                        if card.status == .completed {
                            FileDragHandle(file: item.destination, onMoved: { store.fileMoved(item.id, to: $0) })
                                .accessibilityHidden(true)
                        }
                    }
                if let link = item.sourceURL { copyButton(link) }
            }

            VStack(alignment: .leading, spacing: 8) {
                progress(card)
                // Hanya keadaan yang perlu diketahui sebelum menekan Pause; sisanya ada di inspector.
                if isActive && item.snapshot.resumable == false {
                    noResumeWarning.transition(.materialize)
                }
            }

            // Setelah gagal tidak ada yang akan selesai sampai dicoba lagi.
            if isActive && card.status != .failed {
                Toggle(
                    "Show this window when the download completes",
                    isOn: Binding(
                        get: { store.showsCompletionWindow(item.id) },
                        set: { store.setShowsCompletionWindow($0, for: item.id) })
                )
                .toggleStyle(.checkbox)
                .controlSize(.regular)
                .foregroundStyle(.secondary)
                .transition(.materialize)
            }

            buttons(card.status)
        }
        .motion(value: card.status)
        .controlSize(.large)
        .glassButtons()
        .padding([.horizontal, .bottom], GlassMetrics.dialogInset)
        .padding(.top, 8)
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

    /// Nama berkas, lalu asal dan tempat menyimpannya dalam satu baris.
    private func identity(host: String?) -> some View {
        let folder = item.destination.deletingLastPathComponent().path
        let place = (folder as NSString).abbreviatingWithTildeInPath
        return HStack(spacing: 12) {
            FileTypeIcon(fileName: item.title, size: 48)
            VStack(alignment: .leading, spacing: 4) {
                Text(item.title)
                    .font(.headline)
                    .lineLimit(2)
                    .truncationMode(.middle)
                    .help(item.title)
                Text(host.map { "\($0) → \(place)" } ?? place)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(folder)
                    .accessibilityLabel(host.map { "From \($0), saved to \(place)" } ?? "Saved to \(place)")
            }
            Spacer(minLength: 0)
        }
    }

    private func copyButton(_ link: URL) -> some View {
        Button {
            FileActions.copyLink(link)
            copied.show()
        } label: {
            Image(systemName: copied.isShown ? "checkmark" : "link").contentTransition(.symbolEffect(.replace))
        }
        .buttonStyle(GlassIconButtonStyle())
        .motion(GlassMotion.touch, value: copied.isShown)
        .help(copied.isShown ? "Copied" : "Copy Link")
        .accessibilityLabel(copied.isShown ? "Copied" : "Copy Link")
    }

    /// Angka besar dan sisa waktu di atas bar; ukuran dan kecepatan di bawahnya.
    private func progress(_ card: DownloadCardModel) -> some View {
        // Persen tidak berarti lagi setelah selesai, dan tidak ada kalau server tidak menyebut ukurannya.
        let failed = card.status == .failed
        let percent = card.status == .completed || failed ? nil : card.fraction.map(Formatting.percent(fraction:))
        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                // Setelah gagal yang penting adalah kegagalannya, bukan sampai mana.
                Text(failed ? "Download failed" : card.activity ?? percent ?? card.sizeText())
                    .font(.largeTitle.weight(.semibold))
                    .contentTransition(.numericText(value: card.fraction ?? 0))
                    .motion(value: percent)
                    .textSelection(.enabled)
                Spacer(minLength: 8)
                // Selama mengunduh bar dan sisa waktu sudah menjelaskan statusnya.
                if failed {
                    Image(systemName: card.status.symbolName)
                        .font(.title2)
                        .foregroundStyle(card.status.tint)
                        .accessibilityHidden(true)
                        .transition(.materialize)
                } else if card.status != .downloading {
                    StatusBadge(card.status).transition(.materialize)
                } else if let timeRemaining = card.timeRemaining {
                    Text(timeRemaining).font(.body).foregroundStyle(.secondary).transition(.opacity)
                }
            }

            ProgressBarView(fraction: card.fraction, status: card.status)

            if card.status == .completed {
                Text("Drag the icon to a folder to move the file.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .transition(.opacity)
            }

            if failed, let message = card.errorMessage {
                Text(message)
                    .font(.callout)
                    .textSelection(.enabled)
                    .lineLimit(4)
                    .fixedSize(horizontal: false, vertical: true)
            }

            let showsSize = percent != nil || (failed && card.downloadedBytes > 0)
            if card.activity != nil {
                Text(card.phase == .preparing ? "Reading the video details" : "Download received. This can take a moment.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            } else if showsSize || card.status == .downloading {
                HStack {
                    if showsSize { Text(card.sizeText()).textSelection(.enabled) }
                    Spacer(minLength: 8)
                    // Satu-satunya info kecepatan di jendela ini.
                    if card.status == .downloading {
                        Text(Formatting.speed(card.speedBytesPerSecond))
                    }
                }
                .font(.callout)
                .foregroundStyle(.secondary)
            }
        }
        .monospacedDigit()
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
            // Tindakan destruktif sendirian di kiri dan tanpa kaca, supaya tidak bersaing dengan
            // tombol yang sering ditekan.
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
            // Berwarna hanya kalau unduhan menunggu pengguna; selama berjalan tidak ada yang mendesak.
            switch status {
            case .downloading:
                Button("Pause") { store.pause(item.id) }
            case .paused:
                Button("Resume") { store.resume(item.id) }.glassButtons(prominent: true)
            case .failed:
                Button("Retry") { store.resume(item.id) }.glassButtons(prominent: true)
            case .completed:
                Button("Open") {
                    FileActions.open(item.destination)
                    close()
                }
                .glassButtons(prominent: true)
            case .cancelled:
                EmptyView()
            }
        }
    }

    private func removeButton(_ title: LocalizedStringKey) -> some View {
        Button(title, role: .destructive) {
            prompt.request = store.deletionRequest(downloads: [item.id])
        }
        .buttonStyle(GlassToolbarButtonStyle())
        // Tulisannya sejajar dengan isi di atasnya; ruang tombolnya menonjol ke tepi.
        .padding(.leading, -12)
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
