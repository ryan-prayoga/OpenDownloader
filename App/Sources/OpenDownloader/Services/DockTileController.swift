import AppKit

/// Lencana jumlah unduhan aktif dan progress bar gabungan di ikon Dock.
final class DockTileController {
    private let progressView = DockProgressView(frame: .zero)
    private var lastBadge: String?
    private var lastPercent: Int?

    func update(items: [DownloadItem]) {
        let tile = NSApplication.shared.dockTile
        let badge = DockProgress.badge(items: items)
        let fraction = DockProgress.fraction(items: items)
        let percent = fraction.map { Int($0 * 100) }

        if badge != lastBadge {
            tile.badgeLabel = badge.isEmpty ? nil : badge
            lastBadge = badge
        }
        guard percent != lastPercent else { return }
        lastPercent = percent

        if let fraction {
            progressView.fraction = fraction
            if tile.contentView !== progressView { tile.contentView = progressView }
        } else {
            tile.contentView = nil
        }
        tile.display()
    }
}

/// Ikon aplikasi dengan bar progress di bagian bawah.
private final class DockProgressView: NSView {
    var fraction: Double = 0 {
        didSet { needsDisplay = true }
    }

    override func draw(_ dirtyRect: NSRect) {
        NSApplication.shared.applicationIconImage.draw(in: bounds)

        let track = NSRect(x: bounds.width * 0.1, y: bounds.height * 0.06, width: bounds.width * 0.8, height: bounds.height * 0.1)
        let radius = track.height / 2
        NSColor.black.withAlphaComponent(0.55).setFill()
        NSBezierPath(roundedRect: track, xRadius: radius, yRadius: radius).fill()

        var filled = track
        filled.size.width = max(track.height, track.width * min(max(fraction, 0), 1))
        NSColor.controlAccentColor.setFill()
        NSBezierPath(roundedRect: filled, xRadius: radius, yRadius: radius).fill()
    }
}
