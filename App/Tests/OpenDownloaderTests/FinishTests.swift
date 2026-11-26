import Foundation
import Testing

@testable import OpenDownloader

/// Pelaksana palsu: tes tidak boleh menidurkan atau mematikan Mac.
final class FakePerformer: PowerActionPerformer {
    private(set) var performed: [FinishAction] = []
    func perform(_ action: FinishAction) { performed.append(action) }
}

@Suite("FinishPlanner")
struct FinishPlannerTests {
    @Test("nothing happens until a download has been active")
    func needsActivity() {
        var planner = FinishPlanner()
        #expect(planner.update(active: 0, paused: 0, action: .sleep) == nil)
    }

    @Test("when the last active download finishes the action is requested once")
    func triggersOnce() {
        var planner = FinishPlanner()
        #expect(planner.update(active: 2, paused: 0, action: .sleep) == nil)
        #expect(planner.update(active: 1, paused: 0, action: .sleep) == nil)
        #expect(planner.update(active: 0, paused: 0, action: .sleep) == .sleep)
        #expect(planner.update(active: 0, paused: 0, action: .sleep) == nil)
    }

    @Test("paused downloads keep the planner waiting")
    func pausedKeepsWaiting() {
        var planner = FinishPlanner()
        _ = planner.update(active: 1, paused: 0, action: .shutDown)
        #expect(planner.update(active: 0, paused: 1, action: .shutDown) == nil)
        #expect(planner.update(active: 1, paused: 0, action: .shutDown) == nil, "retomado")
        #expect(planner.update(active: 0, paused: 0, action: .shutDown) == .shutDown)
    }

    @Test("the none action never triggers, and can be changed while waiting")
    func noneAndChanges() {
        var planner = FinishPlanner()
        _ = planner.update(active: 1, paused: 0, action: .none)
        #expect(planner.update(active: 0, paused: 0, action: .none) == nil)
        _ = planner.update(active: 1, paused: 0, action: .none)
        #expect(planner.update(active: 0, paused: 0, action: .quit) == .quit)
    }
}

@Suite("FinishCoordinator")
struct FinishCoordinatorTests {
    final class Clock {
        var now = Date(timeIntervalSince1970: 1_000_000)
    }

    private func make(countdown: TimeInterval = 60) -> (FinishCoordinator, FakePerformer, Clock) {
        let clock = Clock()
        let performer = FakePerformer()
        return (FinishCoordinator(performer: performer, countdown: countdown, now: { clock.now }), performer, clock)
    }

    private func finishOne(_ c: FinishCoordinator, _ action: FinishAction = .sleep) {
        c.update(active: 1, paused: 0, action: action)
        c.update(active: 0, paused: 0, action: action)
    }

    @Test("a countdown starts instead of acting immediately")
    func countdownFirst() {
        let (c, performer, clock) = make()
        finishOne(c)
        #expect(c.pending?.action == .sleep)
        #expect(c.pending?.deadline == clock.now.addingTimeInterval(60))
        #expect(performer.performed.isEmpty)
    }

    @Test("the action runs once when the countdown ends")
    func runsAtDeadline() {
        let (c, performer, clock) = make()
        finishOne(c)
        clock.now.addTimeInterval(59)
        c.tick()
        #expect(performer.performed.isEmpty)
        clock.now.addTimeInterval(2)
        c.tick()
        c.tick()
        #expect(performer.performed == [.sleep])
        #expect(c.pending == nil)
    }

    @Test("cancel stops the action")
    func cancel() {
        let (c, performer, clock) = make()
        finishOne(c, .shutDown)
        c.cancel()
        clock.now.addTimeInterval(120)
        c.tick()
        #expect(performer.performed.isEmpty)
        #expect(c.pending == nil)
    }

    @Test("new download activity cancels a pending action")
    func activityCancels() {
        let (c, performer, clock) = make()
        finishOne(c)
        c.update(active: 1, paused: 0, action: .sleep)
        #expect(c.pending == nil)
        clock.now.addTimeInterval(120)
        c.tick()
        #expect(performer.performed.isEmpty)
    }

    @Test("performNow skips the wait")
    func now() {
        let (c, performer, _) = make()
        finishOne(c, .quit)
        c.performNow()
        #expect(performer.performed == [.quit])
        #expect(c.pending == nil)
    }

    @Test("the remaining time counts down and never goes negative")
    func remaining() {
        let (c, _, clock) = make(countdown: 10)
        finishOne(c)
        clock.now.addTimeInterval(4)
        #expect(c.secondsRemaining == 6)
        clock.now.addTimeInterval(100)
        #expect(c.secondsRemaining == 0)
    }
}
