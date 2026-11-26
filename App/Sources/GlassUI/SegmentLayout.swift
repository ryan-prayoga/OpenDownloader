import CoreGraphics
import Foundation

/// Satu segmen unduhan (satu koneksi) dalam bentuk netral untuk UI.
public struct SegmentModel: Equatable, Hashable, Sendable {
    public var start: UInt64
    public var length: UInt64
    public var done: UInt64

    public init(start: UInt64, length: UInt64, done: UInt64) {
        self.start = start
        self.length = length
        self.done = done
    }
}

/// Posisi satu segmen pada lintasan 0...1 beserta batas bagian yang sudah terisi.
public struct SegmentFill: Equatable, Sendable {
    public var index: Int
    public var trackStart: Double
    public var trackEnd: Double
    public var filledEnd: Double
}

public enum SegmentLayout {
    /// Memetakan segmen ke lintasan 0...1. Segmen kosong dilewati, nilai di luar total dipotong.
    /// `index` adalah posisi segmen di array masukan.
    public static func fills(segments: [SegmentModel], total: UInt64) -> [SegmentFill] {
        guard total > 0 else { return [] }
        let totalValue = Double(total)
        func position(_ bytes: UInt64) -> Double { min(Double(bytes) / totalValue, 1) }
        func saturatingAdd(_ a: UInt64, _ b: UInt64) -> UInt64 {
            let (sum, overflow) = a.addingReportingOverflow(b)
            return overflow ? .max : sum
        }

        return segments.enumerated().compactMap { index, segment in
            guard segment.length > 0 else { return nil }
            let trackEnd = position(saturatingAdd(segment.start, segment.length))
            let done = min(segment.done, segment.length)
            return SegmentFill(
                index: index,
                trackStart: position(segment.start),
                trackEnd: trackEnd,
                filledEnd: min(position(saturatingAdd(segment.start, done)), trackEnd))
        }
    }
}

public enum Sparkline {
    /// Titik grafik garis dalam kotak `width` x `height` (y ke bawah, nilai besar di atas).
    /// `maxValue == nil` memakai sampel terbesar sebagai skala. Satu sampel digambar sebagai garis datar.
    public static func points(samples: [Double], width: Double, height: Double, maxValue: Double?) -> [CGPoint] {
        guard !samples.isEmpty else { return [] }
        let clean = samples.map { $0.isFinite ? max($0, 0) : 0 }
        let scale = max(maxValue ?? clean.max() ?? 0, 0)

        func y(_ value: Double) -> Double {
            guard scale > 0 else { return height }
            return height - min(value / scale, 1) * height
        }

        if clean.count == 1 {
            return [CGPoint(x: 0, y: y(clean[0])), CGPoint(x: width, y: y(clean[0]))]
        }
        let step = width / Double(clean.count - 1)
        return clean.enumerated().map { CGPoint(x: Double($0.offset) * step, y: y($0.element)) }
    }
}
