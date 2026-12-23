import FerryCore
import SwiftUI

/// A small picture of what a mode does with a deletion: the question people
/// ask before they trust a sync. Decoration for the sentence beside it,
/// which says the same in words, so it is hidden from VoiceOver.
struct ModePicture: View {
    let mode: SyncMode

    enum Fate {
        case deleted
        case trashed
        case kept
        case restored

        var badge: String {
            switch self {
            case .deleted: "xmark.circle.fill"
            case .trashed: "trash.circle.fill"
            case .kept: "checkmark.circle.fill"
            case .restored: "arrow.counterclockwise.circle.fill"
            }
        }

        var tint: Color {
            switch self {
            case .deleted: .red
            case .trashed: .orange
            case .kept: .green
            case .restored: .blue
            }
        }
    }

    var body: some View {
        VStack(spacing: 6) {
            switch mode {
            case .twoWay:
                row(.deleted, "arrow.right", .trashed)
                row(.trashed, "arrow.left", .deleted)
            case .mirror:
                row(.deleted, "arrow.right", .trashed)
                row(.kept, "arrow.right", .restored)
            case .addOnly:
                row(.deleted, "arrow.right", .kept)
                row(.kept, "minus", .deleted)
            }
        }
        .accessibilityHidden(true)
    }

    private func row(_ first: Fate, _ arrow: String, _ second: Fate) -> some View {
        HStack(spacing: 6) {
            file(first)
            Image(systemName: arrow)
                .font(.caption2.weight(.bold))
                .foregroundStyle(.tertiary)
                .frame(width: 14)
            file(second)
        }
    }

    private func file(_ fate: Fate) -> some View {
        Image(systemName: "doc.fill")
            .font(.title3)
            .foregroundStyle(fate == .deleted ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.secondary))
            .overlay(alignment: .bottomTrailing) {
                Image(systemName: fate.badge)
                    .font(.caption2)
                    .foregroundStyle(.white, fate.tint)
                    .offset(x: 5, y: 3)
            }
            .frame(width: 30, height: 28)
    }
}

/// One mode as a choice: its name, what it does, what happens to a
/// deletion, and the picture.
struct ModeCard: View {
    let mode: SyncMode
    let selected: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: selected ? "largecircle.fill.circle" : "circle")
                .font(.title3)
                .foregroundStyle(selected ? AnyShapeStyle(.tint) : AnyShapeStyle(.tertiary))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(mode.title)
                    .font(.body.weight(.semibold))
                Text(mode.blurb)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                Text(mode.deletionLine)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 4)
            ModePicture(mode: mode)
        }
        .padding(.vertical, 4)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }
}

#if DEBUG
    #Preview {
        Form {
            ForEach([SyncMode.twoWay, .mirror, .addOnly], id: \.self) { mode in
                ModeCard(mode: mode, selected: mode == .twoWay)
            }
        }
    }
#endif
