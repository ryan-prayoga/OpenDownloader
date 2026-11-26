import CoreBridge
import Foundation
import Testing

@testable import OpenDownloader

@Suite("Scheduled downloads")
struct ScheduleTests {
    final class Clock {
        var now = Date(timeIntervalSince1970: 1_000_000)
    }

    private func makeStore(defaults: UserDefaults? = nil, clock: Clock = Clock()) -> (DownloadStore, FakeEngine, Clock) {
        let engine = FakeEngine()
        let store = DownloadStore(
            engine: engine, downloadsFolder: URL(fileURLWithPath: "/tmp/dl"), fileExists: { _ in false },
            now: { clock.now }, scheduleDefaults: defaults)
        return (store, engine, clock)
    }

    private func isolatedDefaults() -> UserDefaults {
        let name = "odl-sched-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defaults.removePersistentDomain(forName: name)
        return defaults
    }

    @Test("a scheduled download waits for its time")
    func waits() {
        let (store, engine, clock) = makeStore()
        #expect(store.schedule(text: "https://x.com/a.zip", at: clock.now.addingTimeInterval(3600)) == 1)
        #expect(store.scheduled.count == 1)
        #expect(engine.specs.isEmpty)
        store.refresh()
        #expect(engine.specs.isEmpty)
        #expect(store.items.isEmpty)
    }

    @Test("it starts once its time has come")
    func starts() {
        let (store, engine, clock) = makeStore()
        _ = store.schedule(text: "https://x.com/a.zip", at: clock.now.addingTimeInterval(3600))
        clock.now.addTimeInterval(3601)
        store.refresh()
        #expect(engine.specs.map(\.url) == ["https://x.com/a.zip"])
        #expect(store.scheduled.isEmpty)
        #expect(store.items.map(\.title) == ["a.zip"])
        store.refresh()
        #expect(engine.specs.count == 1, "tidak boleh dimulai dua kali")
    }

    @Test("a time in the past starts immediately")
    func past() {
        let (store, engine, clock) = makeStore()
        _ = store.schedule(text: "https://x.com/a.zip", at: clock.now.addingTimeInterval(-60))
        #expect(engine.specs.count == 1)
        #expect(store.scheduled.isEmpty)
    }

    @Test("several links and invalid text")
    func multiple() {
        let (store, _, clock) = makeStore()
        #expect(store.schedule(text: "https://x.com/a.zip\nhttps://x.com/b.zip", at: clock.now.addingTimeInterval(60)) == 2)
        #expect(store.schedule(text: "nope", at: clock.now.addingTimeInterval(60)) == 0)
        #expect(store.lastError != nil)
        #expect(store.scheduled.count == 2)
    }

    @Test("start now and remove")
    func manual() throws {
        let (store, engine, clock) = makeStore()
        _ = store.schedule(text: "https://x.com/a.zip\nhttps://x.com/b.zip", at: clock.now.addingTimeInterval(3600))
        let first = try #require(store.scheduled.first)
        let second = try #require(store.scheduled.last)
        store.startScheduledNow(first.id)
        store.removeScheduled(second.id)
        #expect(engine.specs.map(\.url) == ["https://x.com/a.zip"])
        #expect(store.scheduled.isEmpty)
    }

    @Test("schedules survive a restart and overdue ones start at the next refresh")
    func persistence() {
        let defaults = isolatedDefaults()
        let clock = Clock()
        let (first, _, _) = makeStore(defaults: defaults, clock: clock)
        _ = first.schedule(text: "https://x.com/a.zip", at: clock.now.addingTimeInterval(100))
        _ = first.schedule(text: "https://x.com/later.zip", at: clock.now.addingTimeInterval(100_000))

        clock.now.addTimeInterval(500) // aplikasi mati saat jadwal pertama lewat
        let (second, engine, _) = makeStore(defaults: defaults, clock: clock)
        #expect(second.scheduled.count == 2)
        second.refresh()
        #expect(engine.specs.map(\.url) == ["https://x.com/a.zip"])
        #expect(second.scheduled.map(\.url) == ["https://x.com/later.zip"])

        let (third, _, _) = makeStore(defaults: defaults, clock: clock)
        #expect(third.scheduled.map(\.url) == ["https://x.com/later.zip"], "yang sudah jalan tidak muncul lagi")
    }

    @Test("corrupt stored data is ignored instead of crashing")
    func corrupt() {
        let defaults = isolatedDefaults()
        defaults.set(Data("bukan json".utf8), forKey: DownloadStore.scheduleKey)
        let (store, _, _) = makeStore(defaults: defaults)
        #expect(store.scheduled.isEmpty)
    }
}
