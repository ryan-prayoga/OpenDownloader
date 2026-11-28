import CoreGraphics
import Testing

@testable import OpenDownloader

@Suite("Download window placement")
struct WindowPlacementTests {
    private let screen = CGRect(x: 0, y: 0, width: 2056, height: 1250)
    private let start = CGRect(x: 798, y: 500, width: 460, height: 316)

    /// Taruh `count` jendela satu per satu, semuanya diminta di tempat yang hampir sama (kaskade sistem).
    private func place(_ count: Int, in screen: CGRect) -> [CGRect] {
        var placed: [CGRect] = []
        for index in 0..<count {
            var frame = start.offsetBy(dx: CGFloat(index) * 29, dy: CGFloat(index) * -29)
            if let origin = WindowPlacement.freeOrigin(for: frame, avoiding: placed, in: screen) { frame.origin = origin }
            placed.append(frame)
        }
        return placed
    }

    private func overlappingPairs(_ frames: [CGRect]) -> Int {
        frames.indices.reduce(0) { total, i in
            total + frames.indices.filter { $0 > i && frames[i].intersects(frames[$0]) }.count
        }
    }

    @Test("a window that covers nothing stays where the system put it")
    func untouched() {
        #expect(WindowPlacement.freeOrigin(for: start, avoiding: [], in: screen) == nil)
        let far = CGRect(x: 0, y: 0, width: 460, height: 316)
        #expect(WindowPlacement.freeOrigin(for: start, avoiding: [far], in: screen) == nil)
    }

    @Test("several download windows are all visible at once, none covering another, all on screen")
    func sideBySide() {
        for count in [2, 3, 6] {
            let frames = place(count, in: screen)
            #expect(overlappingPairs(frames) == 0, "\(count) jendela")
            #expect(frames.allSatisfy { screen.contains($0) }, "\(count) jendela")
        }
    }

    @Test("the second window sits beside the first with their top edges aligned")
    func alignedTops() {
        let frames = place(2, in: screen)
        #expect(frames[1].maxY == frames[0].maxY)
        #expect(abs(frames[1].minX - frames[0].minX) == start.width + WindowPlacement.gap)
    }

    @Test("with no free room the window keeps the system position")
    func fullScreen() {
        let small = CGRect(x: 700, y: 400, width: 600, height: 500)
        #expect(WindowPlacement.freeOrigin(for: start.offsetBy(dx: 29, dy: -29), avoiding: [start], in: small) == nil)
    }

    @Test("a screen left of the main one, with negative coordinates, works too")
    func secondaryScreen() {
        let left = CGRect(x: -1920, y: 0, width: 1920, height: 1080)
        let first = CGRect(x: -1190, y: 400, width: 460, height: 316)
        var second = first.offsetBy(dx: 29, dy: -29)
        let origin = WindowPlacement.freeOrigin(for: second, avoiding: [first], in: left)
        #expect(origin != nil)
        second.origin = origin ?? second.origin
        #expect(!second.intersects(first) && left.contains(second))
    }
}
