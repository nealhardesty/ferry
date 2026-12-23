import FerryCore
import SwiftUI

/// One of the core's notices about vaults (SPEC §10.6, §10.9), shown in the
/// core's own words: they are the same in the command-line tool and in every
/// app, and are not reworded here.
struct VaultNoticeCard: View {
    let notice: VaultNotice

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: notice.level == .caution ? "exclamationmark.shield.fill" : "info.circle")
                .foregroundStyle(notice.level == .caution ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                .imageScale(.large)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: notice.title)
                    .font(.body.weight(.semibold))
                    .fixedSize(horizontal: false, vertical: true)
                Text(verbatim: notice.text)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("vault.notice.\(notice.code)")
    }
}

/// The strength of a password being chosen, as four segments and a word.
/// The word carries it; the colour only repeats it (SPEC §22.7).
struct PasswordStrengthMeter: View {
    let strength: PasswordStrength

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 4) {
                ForEach(0..<4, id: \.self) { index in
                    Capsule()
                        .fill(index < strength.filled ? AnyShapeStyle(tint) : AnyShapeStyle(.quaternary))
                        .frame(height: 5)
                }
            }
            .accessibilityHidden(true)
            Text(strength.title)
                .font(.subheadline.weight(.semibold))
            Text(strength.advice)
                .font(.footnote)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text("Password strength"))
        .accessibilityValue(
            Text(verbatim: "\(String(localized: strength.title)). \(String(localized: strength.advice))")
        )
        .accessibilityIdentifier("vault.create.strength")
    }

    private var tint: Color {
        switch strength.level {
        case .empty, .tooShort, .weak: .red
        case .fair: .orange
        case .good: .yellow
        case .strong: .green
        }
    }
}

#if DEBUG
    #Preview {
        Form {
            ForEach(PreviewCore().vaultNotices, id: \.code) { VaultNoticeCard(notice: $0) }
            PasswordStrengthMeter(strength: .assess("correct horse battery"))
            PasswordStrengthMeter(strength: .assess("abc"))
        }
    }
#endif
