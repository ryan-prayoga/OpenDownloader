import SwiftUI

/// Bilah kapsul melayang bergaya Liquid Glass. Isi: `GlassToolbarButton` dan `GlassToolbarDivider`.
public struct GlassToolbar<Content: View>: View {
    private let tint: Color?
    private let content: Content

    public init(tint: Color? = nil, @ViewBuilder content: () -> Content) {
        self.tint = tint
        self.content = content()
    }

    public var body: some View {
        GlassGroup(spacing: GlassMetrics.grid) {
            // Utamakan tombol berlabel; kalau lebarnya tidak cukup, pakai ikon saja
            // daripada membiarkan label terpecah per huruf.
            ViewThatFits(in: .horizontal) {
                bar.environment(\.glassToolbarCompact, false)
                bar.environment(\.glassToolbarCompact, true)
            }
        }
    }

    private var bar: some View {
        HStack(spacing: GlassMetrics.subGrid) { content }
            .padding(.horizontal, GlassMetrics.grid)
            .padding(.vertical, 6)
            .glassSurface(in: Capsule(), tint: tint, interactive: true)
    }
}

private struct GlassToolbarCompactKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// Benar saat toolbar terlalu sempit untuk label tombol.
    var glassToolbarCompact: Bool {
        get { self[GlassToolbarCompactKey.self] }
        set { self[GlassToolbarCompactKey.self] = newValue }
    }
}

public struct GlassToolbarDivider: View {
    public init() {}

    public var body: some View {
        Divider().frame(height: 18).padding(.horizontal, GlassMetrics.subGrid)
    }
}

public struct GlassToolbarButton: View {
    private let title: LocalizedStringKey
    private let systemImage: String
    private let showsTitle: Bool
    private let action: () -> Void
    @Environment(\.glassToolbarCompact) private var compact

    public init(
        _ title: LocalizedStringKey, systemImage: String, showsTitle: Bool = true,
        action: @escaping () -> Void
    ) {
        self.title = title
        self.systemImage = systemImage
        self.showsTitle = showsTitle
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            if showsTitle && !compact {
                Label(title, systemImage: systemImage).labelStyle(.titleAndIcon).lineLimit(1)
            } else {
                Label(title, systemImage: systemImage).labelStyle(.iconOnly)
            }
        }
        .buttonStyle(GlassToolbarButtonStyle())
        .help(Text(title))
    }
}

/// Tombol kapsul: sorotan saat hover, redup saat ditekan atau dinonaktifkan. Tinggi minimal 32 pt.
public struct GlassToolbarButtonStyle: ButtonStyle {
    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        StyledLabel(configuration: configuration)
    }

    private struct StyledLabel: View {
        let configuration: ButtonStyleConfiguration
        @StateObject private var hover = HoverState()
        @Environment(\.isEnabled) private var isEnabled

        var body: some View {
            configuration.label
                .font(.callout.weight(.medium))
                .foregroundStyle(isEnabled ? .primary : .tertiary)
                .padding(.horizontal, 12)
                .frame(minWidth: GlassMetrics.toolbarTarget, minHeight: GlassMetrics.toolbarTarget)
                .background(
                    Capsule().fill(.primary.opacity(configuration.isPressed ? 0.16 : (hover.isHovering ? 0.08 : 0)))
                )
                .scaleEffect(configuration.isPressed ? 0.96 : 1)
                .contentShape(Capsule())
                .onHover { hover.isHovering = $0 }
                .motion(GlassMotion.touch, value: hover.isHovering)
                .motion(GlassMotion.touch, value: configuration.isPressed)
        }
    }
}

/// Tombol ikon bulat untuk aksi di dalam baris; bawaannya 32 pt, lebih kecil untuk baris padat.
/// Lingkarannya baru tampak di bawah pointer, supaya deretan tombol tidak bersaing dengan isinya.
public struct GlassIconButtonStyle: ButtonStyle {
    private let size: CGFloat

    public init(size: CGFloat = GlassMetrics.toolbarTarget) {
        self.size = size
    }

    public func makeBody(configuration: Configuration) -> some View {
        StyledLabel(configuration: configuration, size: size)
    }

    private struct StyledLabel: View {
        let configuration: ButtonStyleConfiguration
        let size: CGFloat
        @StateObject private var hover = HoverState()
        @Environment(\.isEnabled) private var isEnabled

        var body: some View {
            configuration.label
                .font(.system(size: size * 0.44, weight: .semibold))
                .foregroundStyle(isEnabled ? (hover.isHovering ? .primary : .secondary) : .tertiary)
                .frame(width: size, height: size)
                .background(
                    Circle().fill(.primary.opacity(configuration.isPressed ? 0.18 : (hover.isHovering ? 0.10 : 0)))
                )
                .scaleEffect(configuration.isPressed ? 0.9 : 1)
                .contentShape(Circle())
                .onHover { hover.isHovering = $0 }
                .motion(GlassMotion.touch, value: hover.isHovering)
                .motion(GlassMotion.touch, value: configuration.isPressed)
        }
    }
}
