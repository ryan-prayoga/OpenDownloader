import SwiftUI

/// Latar lembut berwarna di belakang kartu kaca, supaya kaca punya sesuatu untuk dibiaskan.
struct AmbientBackground: View {
    var body: some View {
        ZStack {
            Color(nsColor: .windowBackgroundColor)
            RadialGradient(
                colors: [Color.accentColor.opacity(0.22), .clear],
                center: .topLeading, startRadius: 0, endRadius: 520)
            RadialGradient(
                colors: [Color.purple.opacity(0.14), .clear],
                center: .bottomTrailing, startRadius: 0, endRadius: 480)
        }
        .ignoresSafeArea()
    }
}
