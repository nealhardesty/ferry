import SwiftUI

/// How far a run has got, as every picture of it shows it (SPEC §16.1):
/// not known yet, or a part between nothing and all.
///
/// One mapping, so that the sidebar's ring, the strip, the list of what is
/// syncing and the sync's own screen can never disagree.
enum SyncProgress: Equatable, Sendable {
    /// Still comparing the folders: there is no total to be a part of.
    case unknown
    /// Between 0 and 1.
    case part(Double)

    init(_ fraction: Double?) {
        if let fraction, fraction.isFinite {
            self = .part(min(1, max(0, fraction)))
        } else {
            self = .unknown
        }
    }

    var fraction: Double? {
        if case .part(let value) = self { return value }
        return nil
    }

    /// What VoiceOver says of it: "42%", or that it is not known yet.
    var spoken: String {
        switch self {
        case .unknown: String(localized: "Working out what to do")
        case .part(let value): value.formatted(.percent.precision(.fractionLength(0)))
        }
    }
}

/// A ring that fills as a run gets on, round the square that stops it.
///
/// Not known yet: an arc that goes round, never a full ring. (Until
/// 2026-12-28 a running sync's Stop in the sidebar was the system's
/// "stop.circle", a square in a whole circle, which read as "100%".)
struct SyncProgressRing: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let progress: SyncProgress
    var size: CGFloat = 22
    @State private var turning = false

    var body: some View {
        ZStack {
            Circle().stroke(.tint.opacity(0.22), lineWidth: 2.5)
            switch progress {
            case .unknown:
                Circle()
                    .trim(from: 0, to: 0.25)
                    .stroke(.tint, style: StrokeStyle(lineWidth: 2.5, lineCap: .round))
                    .rotationEffect(.degrees(turning ? 270 : -90))
                    .animation(
                        reduceMotion ? nil : .linear(duration: 1.1).repeatForever(autoreverses: false), value: turning
                    )
                    .onAppear { turning = true }
            case .part(let value):
                Circle()
                    .trim(from: 0, to: value)
                    .stroke(.tint, style: StrokeStyle(lineWidth: 2.5, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                    .animation(.easeInOut(duration: 0.3), value: value)
            }
            RoundedRectangle(cornerRadius: 1.5)
                .fill(.tint)
                .frame(width: size * 0.32, height: size * 0.32)
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
