import CoreBridge
import AppKit
import Foundation
import Observation

/// Status UI yang dipakai bersama oleh jendela utama dan popover menu bar.
/// Sengaja berupa kelas `@Observable`, bukan `@State`: lihat `GlassUI/HoverState.swift`.
@Observable
final class UIState {
    var showAddSheet = false
    /// Kolom pencarian di toolbar sedang dipakai.
    var isSearching = false
    /// Menunggu konfirmasi di jendela utama.
    var pendingDeletion: DeletionRequest?
    /// Memunculkan lagi jendela unduhan yang disembunyikan.
    @ObservationIgnored var showDownloadWindow: (UInt64) -> Void = { _ in }
    /// Tertutup sampai pengguna membukanya; pilihannya diingat.
    var showInspector = UserDefaults.standard.bool(forKey: UIState.showInspectorKey) {
        didSet { UserDefaults.standard.set(showInspector, forKey: Self.showInspectorKey) }
    }
    var isDropTargeted = false
    var isMenuDropTargeted = false
    var addText = ""
    var videoInspection: Task<Void, Never>?
    var videoPages: [VideoPageChoices] = []
    var videoSelections: [URL: Set<URL>] = [:]
    var videoMetadata: [URL: WebVideoMetadata] = [:]
    var scheduleEnabled = false
    /// Format audio untuk halaman video di sheet Add Download; `nil` = video.
    var addAudio: AudioFormat?
    var scheduleDate = Date().addingTimeInterval(3600)

    private static let showInspectorKey = "showInspector"

    /// Dipanggil saat sheet Add Download dibuka. Aplikasi bisa menyala berhari-hari, jadi "satu jam
    /// lagi" dihitung dari sekarang, kecuali pengguna sudah memilih waktu yang belum lewat.
    func refreshScheduleDate(now: Date = Date()) {
        if !scheduleEnabled || scheduleDate <= now { scheduleDate = now.addingTimeInterval(3600) }
    }
}

/// Akar komposisi: membuat engine, store, dan layanan sistem lalu menyambungkannya.
@Observable
final class AppModel {
    let ui = UIState()
    @ObservationIgnored let downloadWindows = DownloadWindowPresenter()
    let updates = UpdateChecker(
        currentVersion: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0")
    @ObservationIgnored private var updateTask: Task<Void, Never>?
    private(set) var store: DownloadStore?
    private(set) var startupError: String?
    /// `nil` saat integrasi browser aktif; selain itu alasan soket IPC tidak bisa dibuka.
    private(set) var ipcError: String?

    @ObservationIgnored let notifications = NotificationService()
    let finish = FinishCoordinator(performer: SystemPowerPerformer())
    @ObservationIgnored private var engine: DownloadEngine?
    @ObservationIgnored private var terminationObserver: (any NSObjectProtocol)?
    @ObservationIgnored private let settings = AppSettings()
    @ObservationIgnored private let keepAwake = KeepAwake()

    init() {
        notifications.configure()
        // Diulang tiap jam; `checkIfDue` sendiri membatasi ke sekali sehari.
        updateTask = Task { [updates] in
            while !Task.isCancelled {
                await updates.checkIfDue()
                try? await Task.sleep(for: .seconds(3600))
            }
        }
        do {
            let database = try Self.databaseURL()
            let videoResolver = WebVideoResolver()
            let engine = try DownloadEngine.withBrowser(
                dbPath: database.path,
                settings: EngineSettings(
                    maxSegments: UInt32(settings.maxConnections), minSegmentSizeBytes: 1_048_576, maxRetries: 5),
                browser: videoResolver)
            let folder = database.deletingLastPathComponent()
            let store = DownloadStore(
                engine: engine, downloadsFolder: settings.downloadsFolder, scheduleDefaults: .standard,
                historyURL: folder.appendingPathComponent("completed-downloads.json"),
                unfinishedURL: folder.appendingPathComponent("unfinished-downloads.json"))
            store.onRefresh = { [weak store, finish, settings, keepAwake] items in
                let active = items.filter { $0.snapshot.state == .downloading }.count
                keepAwake.update(isDownloading: active > 0)
                finish.update(active: active, paused: store?.pausedCount ?? 0, action: settings.finishAction)
                finish.tick()
            }
            store.sessionResolver = GofileSessionResolver()
            store.webVideoResolver = videoResolver
            store.onStarted = { [downloadWindows] id in downloadWindows.present(id) }
            store.showCompletionWindowByDefault = settings.showCompletionWindow
            store.sortsIntoCategoryFolders = settings.sortIntoCategoryFolders
            ui.showDownloadWindow = { [downloadWindows] id in downloadWindows.present(id) }
            store.onCompleted = { [weak store, notifications, settings, downloadWindows] item in
                downloadWindows.completed(item.id, show: store?.showsCompletionWindow(item.id) ?? false)
                if settings.notificationsEnabled { notifications.notifyCompleted(item) }
            }
            store.onFailed = { [notifications, settings] item in
                if settings.notificationsEnabled { notifications.notifyFailed(item) }
            }
            notifications.onOpenFailed = { [weak store, downloadWindows] notice in
                if let id = store?.downloadID(for: notice) { downloadWindows.present(id) }
            }
            AppDelegate.quitPrompt = { [store] isAutomatic in
                store.refresh()
                return QuitPrompt(snapshots: store.items.map(\.snapshot), isAutomatic: isAutomatic)
            }
            self.engine = engine
            self.store = store
            store.startPolling()
            startBrowserIntegration(engine: engine, store: store)
            terminationObserver = NotificationCenter.default.addObserver(
                forName: NSApplication.willTerminateNotification, object: nil, queue: .main
            ) { [engine, store] _ in
                MainActor.assumeIsolated { store.suspendForQuit() }
                engine.stopIpc()
            }
            if settings.notificationsEnabled { notifications.requestAuthorization() }
        } catch {
            startupError = "\(error.localizedDescription)"
        }
    }

    /// Membuka soket untuk native host Chrome. Kegagalan tidak menghentikan aplikasi.
    private func startBrowserIntegration(engine: DownloadEngine, store: DownloadStore) {
        do {
            try engine.startIpc(socketPath: Self.socketURL().path, handler: HostIpcHandler(store: store))
        } catch {
            ipcError = Self.describe(error)
        }
    }

    private static func describe(_ error: any Error) -> String {
        if let engineError = error as? EngineError {
            switch engineError {
            case .InvalidRequest(let m), .UnknownDownload(let m), .InvalidState(let m), .Internal(let m): return m
            }
        }
        return error.localizedDescription
    }

    /// `~/Library/Application Support/OpenDownloader/ipc.sock`
    private static func socketURL() throws -> URL {
        try databaseURL().deletingLastPathComponent().appendingPathComponent("ipc.sock")
    }

    /// `~/Library/Application Support/OpenDownloader/state.db`
    private static func databaseURL() throws -> URL {
        let base = try FileManager.default.url(
            for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        let folder = base.appendingPathComponent("OpenDownloader", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder.appendingPathComponent("state.db")
    }
}
