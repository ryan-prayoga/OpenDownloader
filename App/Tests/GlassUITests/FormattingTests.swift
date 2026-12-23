import Foundation
import Testing

@testable import GlassUI

@Suite("Formatting")
struct FormattingTests {
    private let en = Locale(identifier: "en_US")

    @Test("byte count uses decimal file units")
    func bytes() {
        #expect(Formatting.bytes(1_500_000, locale: en) == "1.5 MB")
        #expect(Formatting.bytes(4_600_000_000, locale: en) == "4.6 GB")
        #expect(Formatting.bytes(0, locale: en).hasSuffix("bytes") || Formatting.bytes(0, locale: en).hasSuffix("KB"))
    }

    @Test("byte count survives values above Int64.max")
    func hugeBytes() {
        #expect(!Formatting.bytes(UInt64.max, locale: en).isEmpty)
    }

    @Test("speed shows a dash when idle")
    func speed() {
        #expect(Formatting.speed(0, locale: en) == "—")
        #expect(Formatting.speed(38_400_000, locale: en) == "38.4 MB/s")
    }

    @Test("duration is HH:MM:SS", arguments: [
        (0.0, "00:00:00"), (32.0, "00:00:32"), (59.9, "00:00:59"), (60.0, "00:01:00"),
        (3_661.0, "01:01:01"), (359_999.0, "99:59:59"),
    ])
    func duration(seconds: Double, expected: String) {
        #expect(Formatting.duration(seconds: seconds) == expected)
    }

    @Test("durations beyond 99:59:59 are capped, not wrapped")
    func durationCap() {
        #expect(Formatting.duration(seconds: 360_000) == ">99:59:59")
        #expect(Formatting.duration(seconds: .infinity) == ">99:59:59")
    }

    @Test("negative or NaN durations read as zero")
    func durationInvalid() {
        #expect(Formatting.duration(seconds: -5) == "00:00:00")
        #expect(Formatting.duration(seconds: .nan) == "00:00:00")
    }

    @Test("rough durations drop the units that do not matter", arguments: [
        (0.0, "0 sec"), (59.9, "59 sec"), (60.0, "1 min"), (270.0, "4 min"), (3_600.0, "1 hr"),
        (3_900.0, "1 hr 5 min"), (86_400.0, "1 day"), (200_000.0, "2 days"), (.infinity, "over 99 days"),
        (-5.0, "0 sec"), (.nan, "0 sec"),
    ])
    func roughDuration(seconds: Double, expected: String) {
        #expect(Formatting.roughDuration(seconds: seconds) == expected)
    }

    @Test("eta needs a positive speed")
    func eta() {
        #expect(Formatting.eta(remainingBytes: 1_000, bytesPerSecond: 0) == nil)
        #expect(Formatting.eta(remainingBytes: 0, bytesPerSecond: 0) == "0 sec")
        #expect(Formatting.eta(remainingBytes: 3_200, bytesPerSecond: 100) == "32 sec")
        #expect(Formatting.eta(remainingBytes: 3_201, bytesPerSecond: 100) == "33 sec")  // dibulatkan ke atas
    }

    @Test("fraction is clamped and nil for unknown totals")
    func fraction() {
        #expect(Formatting.fraction(downloaded: 50, total: 200) == 0.25)
        #expect(Formatting.fraction(downloaded: 300, total: 200) == 1)
        #expect(Formatting.fraction(downloaded: 5, total: nil) == nil)
        #expect(Formatting.fraction(downloaded: 5, total: 0) == nil)
    }

    @Test("percent never shows 100 before completion")
    func percent() {
        #expect(Formatting.percent(fraction: 0.996) == "99%")
        #expect(Formatting.percent(fraction: 1) == "100%")
        #expect(Formatting.percent(fraction: 0) == "0%")
        #expect(Formatting.percent(fraction: -1) == "0%")
        #expect(Formatting.percent(fraction: 7) == "100%")
    }
}
