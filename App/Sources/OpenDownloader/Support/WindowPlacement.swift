import CoreGraphics

/// Posisi jendela unduhan supaya semuanya terlihat sekaligus. Kaskade bawaan sistem hanya
/// menggeser sekitar 29 titik, jadi jendela saling menutupi dan terlihat seperti satu.
/// Koordinat AppKit: asal di kiri bawah.
nonisolated enum WindowPlacement {
    static let gap: CGFloat = 12

    /// Asal baru untuk `frame`: slot kosong terdekat di samping jendela lain, atau di bawah/atasnya
    /// kalau barisnya penuh. `nil` kalau `frame` tidak menimpa apa pun, atau layar sudah penuh.
    /// Samping didahulukan: tinggi jendela berubah mengikuti statusnya, dan tumbuhnya ke bawah.
    static func freeOrigin(for frame: CGRect, avoiding occupied: [CGRect], in visible: CGRect) -> CGPoint? {
        guard occupied.contains(where: frame.intersects) else { return nil }
        let beside = occupied.flatMap { other in
            let level = other.maxY - frame.height // sisi atas rata
            return [CGPoint(x: other.maxX + gap, y: level), CGPoint(x: other.minX - gap - frame.width, y: level)]
        }
        let stacked = occupied.flatMap { other in
            [CGPoint(x: other.minX, y: other.minY - gap - frame.height), CGPoint(x: other.minX, y: other.maxY + gap)]
        }
        let nearestFree = { (candidates: [CGPoint]) -> CGPoint? in
            let free = candidates.filter { origin in
                let moved = CGRect(origin: origin, size: frame.size)
                return visible.contains(moved) && !occupied.contains(where: moved.intersects)
            }
            let distance = { (point: CGPoint) in hypot(point.x - frame.minX, point.y - frame.minY) }
            return free.min { distance($0) < distance($1) }
        }
        return nearestFree(beside) ?? nearestFree(stacked)
    }
}
