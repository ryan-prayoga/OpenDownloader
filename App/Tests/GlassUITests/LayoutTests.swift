import CoreGraphics
import Testing

@testable import GlassUI

@Suite("SegmentLayout")
struct SegmentLayoutTests {
    private func seg(_ start: UInt64, _ length: UInt64, _ done: UInt64) -> SegmentModel {
        SegmentModel(start: start, length: length, done: done)
    }

    @Test("four equal segments map to quarters of the track")
    func quarters() {
        let fills = SegmentLayout.fills(
            segments: [seg(0, 100, 100), seg(100, 100, 50), seg(200, 100, 0), seg(300, 100, 25)], total: 400)
        #expect(fills.count == 4)
        #expect(fills.map(\.trackStart) == [0, 0.25, 0.5, 0.75])
        #expect(fills.map(\.trackEnd) == [0.25, 0.5, 0.75, 1])
        #expect(fills.map(\.filledEnd) == [0.25, 0.375, 0.5, 0.75 + 0.25 * 0.25])
    }

    @Test("progress beyond the segment length is clamped")
    func clamped() {
        let fills = SegmentLayout.fills(segments: [seg(0, 100, 999)], total: 100)
        #expect(fills[0].filledEnd == 1)
    }

    @Test("empty segments and unknown totals yield nothing")
    func empty() {
        #expect(SegmentLayout.fills(segments: [], total: 100).isEmpty)
        #expect(SegmentLayout.fills(segments: [seg(0, 10, 5)], total: 0).isEmpty)
    }

    @Test("zero-length segments are skipped")
    func zeroLength() {
        let fills = SegmentLayout.fills(segments: [seg(0, 0, 0), seg(0, 100, 10)], total: 100)
        #expect(fills.count == 1)
        #expect(fills[0].index == 1)
    }

    @Test("segments reaching past the total are clipped to the track")
    func pastTotal() {
        let fills = SegmentLayout.fills(segments: [seg(90, 100, 100)], total: 100)
        #expect(fills[0].trackEnd == 1)
        #expect(fills[0].filledEnd == 1)
    }
}

@Suite("Sparkline")
struct SparklineTests {
    @Test("points span the full width and invert the y axis")
    func basic() {
        let points = Sparkline.points(samples: [0, 50, 100], width: 200, height: 100, maxValue: 100)
        #expect(points == [CGPoint(x: 0, y: 100), CGPoint(x: 100, y: 50), CGPoint(x: 200, y: 0)])
    }

    @Test("scale defaults to the largest sample")
    func autoScale() {
        let points = Sparkline.points(samples: [10, 20], width: 10, height: 10, maxValue: nil)
        #expect(points.last == CGPoint(x: 10, y: 0))
    }

    @Test("a single sample becomes a flat line across the width")
    func single() {
        let points = Sparkline.points(samples: [5], width: 100, height: 10, maxValue: 10)
        #expect(points == [CGPoint(x: 0, y: 5), CGPoint(x: 100, y: 5)])
    }

    @Test("no samples or all zeros stay on the baseline without dividing by zero")
    func zeros() {
        #expect(Sparkline.points(samples: [], width: 100, height: 10, maxValue: nil).isEmpty)
        let flat = Sparkline.points(samples: [0, 0, 0], width: 100, height: 10, maxValue: nil)
        #expect(flat.allSatisfy { $0.y == 10 })
    }

    @Test("samples above the scale are clipped to the top")
    func clip() {
        let points = Sparkline.points(samples: [500], width: 10, height: 10, maxValue: 100)
        #expect(points.allSatisfy { $0.y == 0 })
    }
}
