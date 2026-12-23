/// Urutan kartu di daftar.
enum DownloadSortOrder: String, CaseIterable, Identifiable {
    case newest, oldest, name, size

    var id: String { rawValue }

    var title: String {
        switch self {
        case .newest: "Newest First"
        case .oldest: "Oldest First"
        case .name: "Name"
        case .size: "Largest First"
        }
    }

    /// `items` datang dari yang terlama ke yang terbaru.
    func apply(to items: [DownloadItem]) -> [DownloadItem] {
        switch self {
        case .newest: items.reversed()
        case .oldest: items
        case .name: items.sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
        case .size: items.sorted { Self.size($0) > Self.size($1) }
        }
    }

    private static func size(_ item: DownloadItem) -> UInt64 {
        item.snapshot.totalBytes ?? item.snapshot.downloadedBytes
    }
}
