import CoreBridge
import Foundation
import Observation

/// Unduhan yang menunggu waktu mulainya.
struct ScheduledDownload: Codable, Identifiable, Equatable {
    var id = UUID()
    var url: String
    var startAt: Date

    /// Nama berkas yang diperkirakan dari tautannya.
    var fileName: String {
        DestinationPlanner.fileName(from: URL(string: url) ?? URL(fileURLWithPath: "/download"))
    }
}

struct VideoPageChoices: Identifiable {
    let page: URL
    let videos: [WebVideoChoice]

    var id: URL { page }
}

/// Sumber kebenaran UI: membungkus engine Rust, memetakan snapshot ke item, dan menyimpan
/// pilihan sidebar. Engine dibaca dengan polling (`refresh()`), bukan callback.
@Observable
final class DownloadStore {
    static let scheduleKey = "scheduledDownloads"
    static let sortOrderKey = "downloadSortOrder"

    private(set) var items: [DownloadItem] = [] {
        didSet {
            let updated = Self.tally(items)
            if updated != counts { counts = updated }
        }
    }
    /// Jumlah per pilihan sidebar. Terpisah dari `items` supaya sidebar tidak digambar ulang
    /// setiap kali hanya progres yang berubah.
    private var counts: [SidebarSelection: Int] = [:]
    /// Menunggu waktu mulai; dimulai otomatis oleh `refresh()` saat waktunya tiba.
    private(set) var scheduled: [ScheduledDownload] = []
    var selection: SidebarSelection = .all {
        // Yang tidak lagi tampil tidak boleh tetap bertanda lalu ikut terhapus.
        didSet { deselectHidden() }
    }
    /// Menyaring daftar menurut nama berkas atau situs asal.
    var searchText = "" {
        didSet { deselectHidden() }
    }
    var sortOrder: DownloadSortOrder = .newest {
        didSet { scheduleDefaults?.set(sortOrder.rawValue, forKey: Self.sortOrderKey) }
    }
    /// Bawaan dari Settings untuk jendela saat selesai; berlaku juga bagi unduhan yang sedang berjalan.
    var showCompletionWindowByDefault = true
    /// Pilihan khusus per unduhan, kalau pengguna mengubahnya di jendela unduhan.
    private var completionWindowChoices: [UInt64: Bool] = [:]
    /// Unduhan yang ditandai di daftar.
    private(set) var selectedIDs: Set<UInt64> = []
    /// Mode pilih: klik biasa menandai atau melepas tanda.
    private(set) var isSelecting = false
    /// Titik awal rentang Shift-klik.
    @ObservationIgnored private var selectionAnchor: UInt64?
    /// Yang terakhir dipilih; titik berangkat tombol panah.
    @ObservationIgnored private var selectionCursor: UInt64?
    /// Pesan galat terakhir untuk ditampilkan; UI mengosongkannya setelah ditampilkan.
    var lastError: String?

    /// Dipanggil dengan ID setiap kali engine menerima satu unduhan baru (dari UI, extension, atau jadwal).
    /// Tidak dipanggil untuk beberapa tautan sekaligus: layar akan penuh jendela.
    @ObservationIgnored var onStarted: ((UInt64) -> Void)?

    /// Dipanggil sekali per unduhan saat statusnya menjadi `completed`.
    @ObservationIgnored var onCompleted: ((DownloadItem) -> Void)?

    /// Dipanggil sekali setiap unduhan berpindah ke `failed` (juga saat gagal lagi setelah dicoba ulang).
    @ObservationIgnored var onFailed: ((DownloadItem) -> Void)?

    /// Dipanggil setelah setiap `refresh()` dengan item yang tampil.
    @ObservationIgnored var onRefresh: (([DownloadItem]) -> Void)?

    /// Folder tujuan unduhan baru; boleh diganti saat aplikasi berjalan.
    @ObservationIgnored var downloadsFolder: URL

    /// Unduhan baru masuk ke subfolder kategorinya; berlaku langsung untuk unduhan berikutnya.
    @ObservationIgnored var sortsIntoCategoryFolders = false

    /// Batas tinggi video untuk unduhan baru (HLS, DASH, situs video); `nil` = terbaik. Berlaku
    /// langsung, tanpa membuka ulang aplikasi.
    @ObservationIgnored var maxVideoHeight: UInt32?

    /// Unduhan selesai yang disembunyikan dari popover menu bar. Hanya memengaruhi popover.
    private(set) var menuHidden: Set<UInt64> = []

    /// Mengambil sesi browser untuk situs yang menolak permintaan tanpa itu (gofile). `nil` = tidak ada.
    @ObservationIgnored var sessionResolver: (any DownloadSessionResolving)?
    @ObservationIgnored var webVideoResolver: WebVideoResolver?

    @ObservationIgnored private let engine: any DownloadEngineProtocol
    @ObservationIgnored private let fileExists: (URL) -> Bool
    @ObservationIgnored private let trashFile: (URL) throws -> Void
    @ObservationIgnored private var requests: [UInt64: URL] = [:]
    @ObservationIgnored private var specs: [UInt64: DownloadSpec] = [:]
    /// Dari sesi sebelumnya dan belum dilanjutkan.
    @ObservationIgnored private var untouched: Set<UInt64> = []
    /// Lokasi baru berkas yang dipindah dengan menyeretnya; engine hanya tahu lokasi lamanya.
    @ObservationIgnored private var movedPaths: [UInt64: String] = [:]
    @ObservationIgnored private var unfinishedURL: URL?
    @ObservationIgnored private var savedUnfinished: [UnfinishedDownload] = []
    @ObservationIgnored private var knownStates: [UInt64: DownloadState] = [:]
    @ObservationIgnored private var hidden: Set<UInt64> = []
    @ObservationIgnored private var pollTask: Task<Void, Never>?
    @ObservationIgnored private let now: () -> Date
    @ObservationIgnored private let scheduleDefaults: UserDefaults?
    @ObservationIgnored private var historyURL: URL?
    @ObservationIgnored private var restoredItems: [DownloadItem] = []
    @ObservationIgnored private var historyNeedsSave = false

    init(
        engine: any DownloadEngineProtocol, downloadsFolder: URL,
        fileExists: @escaping (URL) -> Bool = { FileManager.default.fileExists(atPath: $0.path) },
        now: @escaping () -> Date = Date.init,
        scheduleDefaults: UserDefaults? = nil,
        historyURL: URL? = nil,
        unfinishedURL: URL? = nil,
        trashFile: @escaping (URL) throws -> Void = DownloadStore.moveToTrash
    ) {
        self.engine = engine
        self.downloadsFolder = downloadsFolder
        self.fileExists = fileExists
        self.trashFile = trashFile
        self.now = now
        self.scheduleDefaults = scheduleDefaults
        self.historyURL = historyURL
        self.unfinishedURL = unfinishedURL
        if let data = scheduleDefaults?.data(forKey: Self.scheduleKey),
            let saved = try? JSONDecoder().decode([ScheduledDownload].self, from: data)
        {
            scheduled = saved
        }
        if let saved = scheduleDefaults?.string(forKey: Self.sortOrderKey).flatMap(DownloadSortOrder.init) {
            sortOrder = saved
        }
        if let historyURL {
            do {
                let saved = try JSONDecoder().decode([CompletedDownload].self, from: Data(contentsOf: historyURL))
                // Engine mengulang ID dari 1. Riwayat memakai ID dari ujung rentang yang lain.
                restoredItems = saved.enumerated().map { index, entry in
                    let id = UInt64(Int64.max) - UInt64(index)
                    if entry.hiddenFromMenu == true { menuHidden.insert(id) }
                    return entry.item(id: id)
                }
                items = restoredItems
            } catch CocoaError.fileReadNoSuchFile {
                // Riwayat belum pernah ditulis.
            } catch {
                // Pertahankan berkas yang tidak bisa dibaca agar data lama tidak tertimpa.
                self.historyURL = nil
                lastError = "Could not read download history: \(error.localizedDescription)"
            }
        }
        restoreUnfinished()
    }

    /// Daftarkan lagi unduhan yang belum selesai ke engine, dijeda. Tidak ada yang mulai sendiri.
    private func restoreUnfinished() {
        guard let unfinishedURL else { return }
        let saved: [UnfinishedDownload]
        do {
            saved = try JSONDecoder().decode([UnfinishedDownload].self, from: Data(contentsOf: unfinishedURL))
        } catch CocoaError.fileReadNoSuchFile {
            return
        } catch {
            // Sama dengan riwayat: jangan menimpa berkas yang tidak bisa dibaca.
            self.unfinishedURL = nil
            lastError = "Could not read unfinished downloads: \(error.localizedDescription)"
            return
        }
        for entry in saved {
            guard let url = URL(string: entry.url) else { continue }
            do {
                let id = try engine.restoreDownload(
                    spec: entry.spec, totalBytes: entry.totalBytes, downloadedBytes: entry.downloadedBytes,
                    resumable: entry.resumable, error: entry.error)
                requests[id] = url
                specs[id] = entry.spec
                untouched.insert(id)
                completionWindowChoices[id] = entry.showsCompletionWindow
                // Kegagalan lama tidak diberitahukan lagi.
                knownStates[id] = entry.error == nil ? .paused : .failed
            } catch {
                lastError = "Could not restore a download: \(Self.message(for: error))"
            }
        }
        savedUnfinished = saved
        synchronizeDownloads(notify: false)
    }

    // MARK: Turunan

    /// Unduhan yang dimaksud satu notifikasi gagal; `nil` kalau sudah disingkirkan dari daftar. Notifikasi
    /// dari sesi sebelumnya dicocokkan lewat tujuan berkasnya.
    func downloadID(for notice: FailureNotice) -> UInt64? {
        if notice.session == DownloadWindowRef.currentSession.uuidString, item(notice.id) != nil { return notice.id }
        return items.last { $0.snapshot.destPath == notice.path && $0.snapshot.state != .completed }?.id
    }

    var activeCount: Int { count(for: .downloading) }

    var totalSpeed: UInt64 {
        items.filter { $0.snapshot.state == .downloading }.reduce(0) { $0 + $1.snapshot.speedBytesPerSec }
    }

    var visibleItems: [DownloadItem] {
        items.filter { Self.matches($0, selection) && matchesSearch($0.title, $0.sourceHost) }
    }

    /// Tautan terjadwal yang cocok dengan pilihan sidebar: semuanya, atau menurut kategorinya.
    var visibleScheduled: [ScheduledDownload] {
        scheduled.filter { link in
            let inSelection = switch selection {
            case .all: true
            case .category(let category): DownloadCategory.classify(fileName: link.fileName) == category
            case .downloading, .paused, .completed, .failed: false
            }
            return inSelection && matchesSearch(link.fileName, URL(string: link.url)?.host())
        }
    }

    var isSearching: Bool { !searchQuery.isEmpty }

    private var searchQuery: String { searchText.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func matchesSearch(_ name: String, _ host: String?) -> Bool {
        let query = searchQuery
        return query.isEmpty || name.localizedStandardContains(query) || host?.localizedStandardContains(query) == true
    }

    func count(for selection: SidebarSelection) -> Int { counts[selection] ?? 0 }

    private static func tally(_ items: [DownloadItem]) -> [SidebarSelection: Int] {
        var counts: [SidebarSelection: Int] = [.all: items.count]
        for item in items {
            counts[.category(item.category), default: 0] += 1
            switch item.snapshot.state {
            case .downloading: counts[.downloading, default: 0] += 1
            case .paused: counts[.paused, default: 0] += 1
            case .completed: counts[.completed, default: 0] += 1
            case .failed: counts[.failed, default: 0] += 1
            case .cancelled: break
            }
        }
        return counts
    }

    /// Yang ditampilkan inspector: hanya kalau tepat satu yang ditandai.
    var selectedItem: DownloadItem? { selectedIDs.count == 1 ? selectedIDs.first.flatMap(item) : nil }

    // MARK: Pilihan

    enum SelectionClick { case replace, toggle, range }

    /// Dalam urutan di layar.
    var displayedItems: [DownloadItem] { sortOrder.apply(to: visibleItems) }

    private func deselectHidden() {
        guard !selectedIDs.isEmpty else { return }
        selectedIDs.formIntersection(visibleItems.map(\.id))
    }

    /// Yang ditandai dan sedang tampil; hanya ini yang bisa dihapus lewat pilihan.
    private var selectedVisibleIDs: [UInt64] { displayedItems.map(\.id).filter(selectedIDs.contains) }

    var selectedVisibleCount: Int { selectedVisibleIDs.count }

    var showsSelectionBar: Bool { isSelecting || selectedVisibleCount > 1 }

    var allVisibleSelected: Bool { !visibleItems.isEmpty && selectedVisibleCount == visibleItems.count }

    func select(_ id: UInt64, _ click: SelectionClick = .replace) {
        selectionCursor = id
        if click == .range, let anchor = selectionAnchor {
            let order = displayedItems.map(\.id)
            if let from = order.firstIndex(of: anchor), let to = order.firstIndex(of: id) {
                selectedIDs = Set(order[min(from, to)...max(from, to)])
                return
            }
        }
        if click == .toggle || (click == .replace && isSelecting) {
            selectedIDs.formSymmetricDifference([id])
        } else {
            selectedIDs = [id]
        }
        selectionAnchor = id
    }

    /// Tombol panah: pindah ke unduhan di atas atau bawahnya; `extending` (⇧) memperluas rentang.
    /// Mengembalikan yang dituju. Di mode pilih tidak berlaku, supaya tanda yang ada tidak hilang.
    @discardableResult
    func moveSelection(by step: Int, extending: Bool = false) -> UInt64? {
        let order = displayedItems.map(\.id)
        guard !isSelecting, !order.isEmpty else { return nil }
        let current = selectedIDs.isEmpty ? nil : selectionCursor.flatMap(order.firstIndex)
        let target = current.map { min(max($0 + step, 0), order.count - 1) } ?? (step > 0 ? 0 : order.count - 1)
        select(order[target], extending && current != nil ? .range : .replace)
        return order[target]
    }

    func startSelecting() { isSelecting = true }

    func selectAllVisible() { selectedIDs = Set(visibleItems.map(\.id)) }

    /// Melepas semua tanda tetapi tetap di mode pilih, juga kalau bar muncul lewat ⌘-klik.
    func deselectAll() {
        isSelecting = true
        selectedIDs = []
        selectionAnchor = nil
    }

    func endSelecting() {
        isSelecting = false
        selectedIDs = []
        selectionAnchor = nil
    }

    func deletionRequestForSelection() -> DeletionRequest? {
        deletionRequest(downloads: selectedVisibleIDs)
    }

    func item(_ id: UInt64) -> DownloadItem? { items.first { $0.id == id } }

    func showsCompletionWindow(_ id: UInt64) -> Bool {
        completionWindowChoices[id] ?? showCompletionWindowByDefault
    }

    func setShowsCompletionWindow(_ show: Bool, for id: UInt64) {
        completionWindowChoices[id] = show
        saveUnfinished()
    }

    private static func matches(_ item: DownloadItem, _ selection: SidebarSelection) -> Bool {
        let state = item.snapshot.state
        switch selection {
        case .all: return true
        case .downloading: return state == .downloading
        case .paused: return state == .paused
        case .completed: return state == .completed
        case .failed: return state == .failed
        case .category(let category): return item.category == category
        }
    }

    // MARK: Menambah

    @discardableResult
    func add(urlString: String, audio: AudioFormat? = nil) -> Bool {
        guard let url = URLInput.parse(urlString).first else {
            lastError = "That is not a valid http or https link."
            return false
        }
        return add(url: url, audio: audio)
    }

    /// Menambah semua tautan di `text`. Mengembalikan jumlah yang berhasil ditambahkan.
    @discardableResult
    func addLinks(from text: String, audio: AudioFormat? = nil, selectedVideos: [URL: [WebVideoChoice]] = [:]) -> Int {
        let urls = URLInput.parse(text)
        guard !urls.isEmpty else {
            lastError = "No http or https links were found."
            return 0
        }
        var accepted = 0
        let isBatch = urls.reduce(0) { $0 + (selectedVideos[$1]?.count ?? 1) } > 1
        for page in urls {
            guard let videos = selectedVideos[page] else {
                if add(url: page, audio: audio, isBatch: isBatch) { accepted += 1 }
                continue
            }
            for video in videos {
                do {
                    let headers = Self.headerFields(cookies: nil, referrer: nil, userAgent: video.userAgent)
                    _ = try performAdd(url: video.url, suggestedName: nil, headers: headers, audio: audio, isBatch: isBatch)
                    lastError = nil
                    accepted += 1
                } catch {
                    lastError = Self.message(for: error)
                }
            }
        }
        return accepted
    }

    func videoMetadata(for video: WebVideoChoice, on page: URL, audio: AudioFormat?) async -> WebVideoMetadata {
        if isPageUrl(url: video.url.absoluteString),
           let preview = await engine.inspectVideo(
               url: video.url.absoluteString, page: page.absoluteString, maxHeight: maxVideoHeight, audio: audio) {
            return WebVideoMetadata(
                duration: preview.duration, bytes: preview.bytes, estimatedSize: preview.estimatedSize,
                sizeProfileHeight: preview.sizeProfileHeight)
        }
        return await WebVideoMetadata.load(for: video)
    }

    func videoPages(in text: String) async -> [VideoPageChoices] {
        guard let webVideoResolver else { return [] }
        var pages: [VideoPageChoices] = []
        let pageExtensions: Set<String> = ["", "html", "htm", "xhtml", "shtml", "asp", "aspx", "php", "jsp"]
        for page in URLInput.parse(text) {
            guard !Task.isCancelled else { return [] }
            guard (page.fragment ?? "").isEmpty, pageExtensions.contains(page.pathExtension.lowercased()),
                  !isPageUrl(url: page.absoluteString), GofileLink(url: page) == nil
            else { continue }
            let videos = await webVideoResolver.choices(on: page)
            if videos.count > 1 { pages.append(VideoPageChoices(page: page, videos: videos)) }
        }
        return pages
    }

    @discardableResult
    func add(url: URL, audio: AudioFormat? = nil, isBatch: Bool = false) -> Bool {
        if let resolver = sessionResolver, let link = GofileLink(url: url) {
            addAfterResolvingSession(link, with: resolver, isBatch: isBatch)
            return true
        }
        do {
            _ = try performAdd(url: url, suggestedName: nil, headers: [], audio: audio, isBatch: isBatch)
            lastError = nil
            return true
        } catch {
            lastError = Self.message(for: error)
            return false
        }
    }

    /// Tautan yang butuh sesi browser: buka sesinya dulu (beberapa detik), baru serahkan ke engine.
    /// Kegagalannya dilaporkan lewat `lastError`.
    private func addAfterResolvingSession(
        _ link: GofileLink, with resolver: any DownloadSessionResolving, isBatch: Bool
    ) {
        Task { [weak self] in
            do {
                let cookie = try await resolver.cookieHeader(for: link)
                guard let self else { return }
                _ = try self.performAdd(
                    url: link.downloadURL, suggestedName: nil, headers: [HeaderField(name: "Cookie", value: cookie)],
                    isBatch: isBatch)
                self.lastError = nil
            } catch {
                self?.lastError = Self.message(for: error)
            }
        }
    }

    /// Permintaan dari native host Chrome. Galat dilempar (bukan disimpan di `lastError`) karena
    /// alasannya dibalas ke extension.
    func addFromHost(_ request: IpcAddRequest) throws -> UInt64 {
        guard let url = URLInput.parse(request.url).first else {
            throw EngineError.InvalidRequest(message: "That is not a valid http or https link.")
        }
        let headers = Self.headerFields(cookies: request.cookies, referrer: request.referrer, userAgent: request.userAgent)
        return try performAdd(
            url: url, suggestedName: request.filename, headers: headers, audio: request.audioFormat,
            quality: request.maxHeight)
    }

    /// Header untuk mengunduh ulang dengan sesi browser yang sama; field kosong dilewati.
    static func headerFields(cookies: String?, referrer: String?, userAgent: String?) -> [HeaderField] {
        [("Cookie", cookies), ("Referer", referrer), ("User-Agent", userAgent)].compactMap { name, value in
            guard let value, !value.isEmpty else { return nil }
            return HeaderField(name: name, value: value)
        }
    }

    private func performAdd(
        url: URL, suggestedName: String?, headers: [HeaderField], audio requestedAudio: AudioFormat? = nil,
        quality: UInt32? = nil, isBatch: Bool = false
    ) throws -> UInt64 {
        let suggested = suggestedName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        // Hanya halaman video (yt-dlp) yang bisa jadi audio; berkas lain mengabaikan permintaan audio.
        let audio = isPageUrl(url: url.absoluteString) ? requestedAudio : nil
        var fileName = suggested.isEmpty
            ? DestinationPlanner.fileName(from: url, audio: audio) : DestinationPlanner.sanitize(suggested)
        if let audio { fileName = DestinationPlanner.audioFileName(fileName, format: audio) }
        let taken = Set(items.map(\.snapshot.destPath))
        let destination = DestinationPlanner.uniqueDestination(
            folder: destinationFolder(for: fileName), fileName: fileName,
            exists: { [fileExists] in fileExists($0) || taken.contains($0.path) })
        let spec = DownloadSpec(url: url.absoluteString, destPath: destination.path, headers: headers, expectedSha256: nil,
            maxHeight: quality ?? maxVideoHeight, audioFormat: audio)

        let id = try engine.addDownload(spec: spec)
        requests[id] = url
        specs[id] = spec
        // Jendela saat selesai juga ditahan untuk rombongan; bisa dinyalakan per unduhan.
        if isBatch { completionWindowChoices[id] = false }
        refresh()
        if !isBatch { onStarted?(id) }
        return id
    }

    /// Folder untuk berkas bernama `fileName`. Folder kategori dibuat saat pertama dibutuhkan;
    /// kalau tidak bisa (mis. ada berkas biasa dengan nama itu), dipakai folder unduhan utama.
    private func destinationFolder(for fileName: String) -> URL {
        guard sortsIntoCategoryFolders else { return downloadsFolder }
        let folder = downloadsFolder.appendingPathComponent(
            DownloadCategory.classify(fileName: fileName).title, isDirectory: true)
        do {
            // Berhasil juga kalau foldernya sudah ada.
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            return folder
        } catch {
            return downloadsFolder
        }
    }

    // MARK: Penjadwalan

    /// Jadwalkan semua tautan di `text` mulai `date`. Waktu yang sudah lewat memulai langsung.
    /// Mengembalikan jumlah tautan yang diterima.
    @discardableResult
    func schedule(text: String, at date: Date) -> Int {
        let urls = URLInput.parse(text)
        guard !urls.isEmpty else {
            lastError = "No http or https links were found."
            return 0
        }
        if date <= now() { return urls.filter { add(url: $0, isBatch: urls.count > 1) }.count }
        scheduled.append(contentsOf: urls.map { ScheduledDownload(url: $0.absoluteString, startAt: date) })
        persistSchedules()
        return urls.count
    }

    func startScheduledNow(_ id: UUID) {
        guard let item = scheduled.first(where: { $0.id == id }) else { return }
        removeScheduled(id)
        if let url = URL(string: item.url) { add(url: url) }
    }

    func removeScheduled(_ id: UUID) {
        scheduled.removeAll { $0.id == id }
        persistSchedules()
    }

    private func persistSchedules() {
        guard let scheduleDefaults else { return }
        scheduleDefaults.set(try? JSONEncoder().encode(scheduled), forKey: Self.scheduleKey)
    }

    private func startDueSchedules() {
        let due = scheduled.filter { $0.startAt <= now() }
        guard !due.isEmpty else { return }
        scheduled.removeAll { item in due.contains { $0.id == item.id } }
        persistSchedules()
        for item in due {
            if let url = URL(string: item.url) { add(url: url, isBatch: due.count > 1) }
        }
    }

    // MARK: Kontrol

    func pause(_ id: UInt64) { control { try engine.pause(id: id) } }
    func resume(_ id: UInt64) {
        untouched.remove(id)
        control { try engine.resume(id: id) }
    }

    /// Dijeda di sesi ini. Yang dibiarkan sejak aplikasi dibuka tidak dihitung, supaya sisa lama tidak
    /// menahan aksi "setelah selesai".
    var pausedCount: Int {
        items.filter { $0.snapshot.state == .paused && !untouched.contains($0.id) }.count
    }

    func cancel(_ id: UInt64) {
        control { try engine.cancel(id: id) }
        hidden.insert(id)
        selectedIDs.remove(id)
        refresh()
    }

    func pauseAll() {
        for item in items where item.snapshot.state == .downloading { pause(item.id) }
    }

    func resumeAll() {
        for item in items where item.snapshot.state == .paused { resume(item.id) }
    }

    // MARK: Memindahkan

    /// Berkas `id` sudah dipindah ke `url`, misalnya diseret ke folder lain.
    func fileMoved(_ id: UInt64, to url: URL) {
        guard let item = item(id), item.snapshot.state == .completed, item.destination.path != url.path else { return }
        if let index = restoredItems.firstIndex(where: { $0.id == id }) {
            restoredItems[index] = item.moved(to: url.path)
        } else {
            movedPaths[id] = url.path
        }
        historyNeedsSave = true
        synchronizeDownloads(notify: false)
    }

    // MARK: Menghapus

    /// `nil` kalau tidak ada yang bisa dihapus.
    func deletionRequest(downloads ids: [UInt64], scheduled scheduledIDs: [UUID] = []) -> DeletionRequest? {
        let targets = ids.compactMap(item)
        let links = scheduledIDs.filter { id in scheduled.contains { $0.id == id } }
        guard !targets.isEmpty || !links.isEmpty else { return nil }
        var request = DeletionRequest(downloadIDs: targets.map(\.id), scheduledIDs: links)
        request.completed = targets.filter { $0.snapshot.state == .completed }.count
        request.unfinished = targets.count - request.completed
        if request.count == 1 { request.singleName = targets.first?.title }
        return request
    }

    /// "Remove All": persis yang sedang tampil menurut pilihan sidebar dan pencarian.
    func deletionRequestForVisible() -> DeletionRequest? {
        deletionRequest(downloads: visibleItems.map(\.id), scheduled: visibleScheduled.map(\.id))
    }

    /// Sembunyikan satu unduhan selesai dari popover menu bar. Tetap ada di jendela utama dan berkasnya utuh.
    func hideFromMenu(_ id: UInt64) {
        guard item(id)?.snapshot.state == .completed, !menuHidden.contains(id) else { return }
        menuHidden.insert(id)
        historyNeedsSave = true
        saveHistory()
    }

    /// Sembunyikan semua unduhan selesai dari popover, bukan hanya yang tampil di sana.
    func hideCompletedFromMenu() {
        let ids = items.filter { $0.snapshot.state == .completed }.map(\.id).filter { !menuHidden.contains($0) }
        guard !ids.isEmpty else { return }
        menuHidden.formUnion(ids)
        historyNeedsSave = true
        saveHistory()
    }

    /// Dijalankan setelah pengguna mengonfirmasi. Status dibaca ulang karena unduhan bisa selesai
    /// selagi dialog terbuka. `trashFiles` hanya mengenai unduhan yang sudah selesai.
    func delete(_ request: DeletionRequest, trashFiles: Bool) {
        refresh()
        var failures: [String] = []
        for item in request.downloadIDs.compactMap(item) {
            if item.snapshot.state != .completed {
                cancel(item.id)
                continue
            }
            if trashFiles {
                do {
                    try trashFile(item.destination)
                } catch {
                    // Tetap di daftar supaya pengguna masih bisa menemukan berkasnya.
                    failures.append("\(item.title): \(error.localizedDescription)")
                    continue
                }
            }
            hidden.insert(item.id)
            historyNeedsSave = true
            selectedIDs.remove(item.id)
        }
        restoredItems.removeAll { hidden.contains($0.id) }
        request.scheduledIDs.forEach(removeScheduled)
        if !failures.isEmpty {
            lastError = "Could not move to the Trash:\n" + failures.joined(separator: "\n")
        }
        refresh()
        // Selesai menghapus yang ditandai; yang gagal dipindah ke Trash tetap bertanda.
        if isSelecting && selectedIDs.isEmpty { endSelecting() }
    }

    /// Ke Trash, bukan dihapus permanen. Berkas yang sudah tidak ada dianggap beres; folder ditolak.
    nonisolated static func moveToTrash(_ url: URL) throws {
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory) else { return }
        guard !isDirectory.boolValue else {
            throw CocoaError(.fileWriteInvalidFileName, userInfo: [NSLocalizedDescriptionKey: "Not a file."])
        }
        try FileManager.default.trashItem(at: url, resultingItemURL: nil)
    }

    private func control(_ operation: () throws -> Void) {
        do {
            try operation()
        } catch {
            lastError = Self.message(for: error)
        }
        refresh()
    }

    // MARK: Sinkronisasi

    func refresh() {
        startDueSchedules()
        synchronizeDownloads(notify: true)
    }

    /// Simpan unduhan yang selesai sejak polling terakhir, tanpa memulai jadwal atau membuka jendela.
    func flushHistory() {
        synchronizeDownloads(notify: false)
        saveUnfinished(includingProgress: true)
    }

    /// Dipanggil saat aplikasi ditutup. Engine menahan sampai 1 MiB per segmen di memori; menjeda
    /// menuliskannya, jadi unduhan berlanjut dari titik terakhir. Menunggu paling lama `timeout`.
    func suspendForQuit(timeout: TimeInterval = 2) {
        func running() -> [UInt64] {
            engine.snapshots().filter { $0.state == .downloading && !hidden.contains($0.id) }.map(\.id)
        }
        for id in running() { try? engine.pause(id: id) }
        let deadline = Date().addingTimeInterval(timeout)
        while !running().isEmpty && Date() < deadline { Thread.sleep(forTimeInterval: 0.02) }
        flushHistory()
    }

    private func synchronizeDownloads(notify: Bool) {
        var updated = restoredItems
        var completions: [DownloadItem] = []
        var failures: [DownloadItem] = []

        for snapshot in engine.snapshots() {
            guard let url = requests[snapshot.id], !hidden.contains(snapshot.id) else { continue }

            var item = DownloadItem(
                sourceHost: url.host(percentEncoded: false), snapshot: snapshot, sourceURL: url)
            if let path = movedPaths[snapshot.id] { item = item.moved(to: path) }
            if snapshot.state == .completed, knownStates[snapshot.id] != .completed { completions.append(item) }
            if snapshot.state == .failed, knownStates[snapshot.id] != .failed { failures.append(item) }
            knownStates[snapshot.id] = snapshot.state
            if snapshot.state != .cancelled { updated.append(item) }
        }

        // Hanya ditulis kalau berubah: `refresh()` berjalan terus, juga saat tidak ada unduhan.
        if updated != items { items = updated }
        if !selectedIDs.isEmpty {
            let remaining = selectedIDs.intersection(updated.map(\.id))
            if remaining != selectedIDs { selectedIDs = remaining }
        }
        if !completions.isEmpty { historyNeedsSave = true }
        // Riwayat dulu: kalau terputus di antaranya, yang selesai tercatat dua kali, bukan hilang.
        saveHistory()
        saveUnfinished()
        guard notify else { return }
        completions.forEach { onCompleted?($0) }
        failures.forEach { onFailed?($0) }
        onRefresh?(updated)
    }

    private func saveHistory() {
        guard historyNeedsSave, let historyURL else { return }
        do {
            let completed = items.filter { $0.snapshot.state == .completed }
                .map { CompletedDownload($0, hiddenFromMenu: menuHidden.contains($0.id)) }
            try JSONEncoder().encode(completed).write(to: historyURL, options: .atomic)
            historyNeedsSave = false
        } catch {
            let message = "Could not save download history: \(error.localizedDescription)"
            if lastError != message { lastError = message }
        }
    }

    /// Ditulis kalau daftar atau statusnya berubah. Progres saja tidak: engine menyimpannya sendiri,
    /// jadi cukup ditulis saat aplikasi ditutup (`includingProgress`).
    private func saveUnfinished(includingProgress: Bool = false) {
        guard let unfinishedURL else { return }
        let current = items.compactMap { item -> UnfinishedDownload? in
            guard item.snapshot.state != .completed, let spec = specs[item.id] else { return nil }
            return UnfinishedDownload(
                spec: spec, snapshot: item.snapshot, showsCompletionWindow: completionWindowChoices[item.id])
        }
        func withoutProgress(_ list: [UnfinishedDownload]) -> [UnfinishedDownload] {
            list.map { var entry = $0; entry.downloadedBytes = 0; return entry }
        }
        guard includingProgress ? current != savedUnfinished : withoutProgress(current) != withoutProgress(savedUnfinished)
        else { return }
        do {
            try JSONEncoder().encode(current).write(to: unfinishedURL, options: .atomic)
            // Tautannya bisa berisi token.
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: unfinishedURL.path)
            savedUnfinished = current
        } catch {
            let message = "Could not save unfinished downloads: \(error.localizedDescription)"
            if lastError != message { lastError = message }
        }
    }

    /// Mulai membaca engine secara berkala: dua kali sedetik saat ada unduhan aktif, lebih jarang saat idle.
    func startPolling() {
        guard pollTask == nil else { return }
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                self.refresh()
                try? await Task.sleep(for: .milliseconds(self.activeCount > 0 ? 500 : 700))
            }
        }
    }

    private static func message(for error: any Error) -> String {
        if let engineError = error as? EngineError {
            switch engineError {
            case .InvalidRequest(let message), .UnknownDownload(let message),
                .InvalidState(let message), .Internal(let message):
                return message
            }
        }
        return error.localizedDescription
    }
}
