import Foundation
import Observation

/// Yang dilakukan setelah semua unduhan selesai.
enum FinishAction: String, CaseIterable, Identifiable {
    case none, sleep, shutDown, quit

    var id: String { rawValue }

    var title: String {
        switch self {
        case .none: "Do nothing"
        case .sleep: "Sleep the Mac"
        case .shutDown: "Shut down the Mac"
        case .quit: "Quit OpenDownloader"
        }
    }

    /// Kalimat untuk banner hitung mundur: "Your Mac will sleep in 42 s".
    var phrase: String {
        switch self {
        case .none: ""
        case .sleep: "Your Mac will sleep"
        case .shutDown: "Your Mac will shut down"
        case .quit: "OpenDownloader will quit"
        }
    }
}

/// Melaksanakan aksi daya. Dipisah supaya tes tidak menidurkan atau mematikan Mac.
protocol PowerActionPerformer {
    func perform(_ action: FinishAction)
}

/// Memutuskan kapan aksi diminta: setelah ada unduhan aktif, lalu semuanya selesai tanpa ada yang
/// dijeda (unduhan yang dijeda berarti pengguna belum selesai).
struct FinishPlanner {
    private var armed = false

    mutating func update(active: Int, paused: Int, action: FinishAction) -> FinishAction? {
        if active > 0 {
            armed = true
            return nil
        }
        guard armed, paused == 0 else { return nil }
        armed = false
        return action == .none ? nil : action
    }
}

/// Hitung mundur yang bisa dibatalkan sebelum aksi daya dijalankan.
@Observable
final class FinishCoordinator {
    struct Pending: Equatable {
        let action: FinishAction
        let deadline: Date
    }

    private(set) var pending: Pending?

    @ObservationIgnored private var planner = FinishPlanner()
    @ObservationIgnored private let performer: any PowerActionPerformer
    @ObservationIgnored private let countdown: TimeInterval
    @ObservationIgnored private let now: () -> Date

    init(performer: any PowerActionPerformer, countdown: TimeInterval = 60, now: @escaping () -> Date = Date.init) {
        self.performer = performer
        self.countdown = countdown
        self.now = now
    }

    /// Panggil setiap sinkronisasi dengan jumlah unduhan aktif dan dijeda.
    func update(active: Int, paused: Int, action: FinishAction) {
        if active > 0 { pending = nil } // unduhan baru membatalkan aksi yang menunggu
        if let requested = planner.update(active: active, paused: paused, action: action) {
            pending = Pending(action: requested, deadline: now().addingTimeInterval(countdown))
        }
    }

    /// Jalankan aksi kalau hitung mundur sudah habis.
    func tick() {
        guard let pending, now() >= pending.deadline else { return }
        self.pending = nil
        performer.perform(pending.action)
    }

    func cancel() { pending = nil }

    func performNow() {
        guard let pending else { return }
        self.pending = nil
        performer.perform(pending.action)
    }

    var secondsRemaining: Int {
        guard let pending else { return 0 }
        return max(0, Int(pending.deadline.timeIntervalSince(now()).rounded(.up)))
    }
}
