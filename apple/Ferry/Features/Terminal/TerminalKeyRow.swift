import SwiftUI

/// The keys a touch keyboard does not have (SPEC §16.2): Esc, Tab, Control,
/// the arrows and the signs a command line needs. A row of the pane and not
/// of the keyboard, so that two terminals side by side have one each.
struct TerminalKeyRow: View {
    let model: TerminalModel
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .body) private var unit: CGFloat = 40

    private static let signs: [(String, LocalizedStringResource)] = [
        ("|", "Vertical bar"), ("~", "Tilde"), ("/", "Slash"), ("-", "Hyphen"),
    ]

    var body: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 6) {
                key("esc", name: "Escape", id: "esc") { model.pressEscape() }
                key("tab", name: "Tab", id: "tab") { model.pressTab() }
                ControlKeyButton(model: model, width: width * 1.2, height: height)
                ForEach(
                    [
                        (TerminalModel.Arrow.left, "arrow.left", LocalizedStringResource("Left")),
                        (.down, "arrow.down", "Down"), (.up, "arrow.up", "Up"), (.right, "arrow.right", "Right"),
                    ], id: \.1
                ) { arrow, symbol, name in
                    RepeatingKey(symbol: symbol, width: width, height: height) { model.press(arrow) }
                        .accessibilityLabel(Text(name))
                        .accessibilityIdentifier("terminal.key.\(symbol)")
                }
                ForEach(Self.signs, id: \.0) { sign, name in
                    key(sign, name: name, id: sign) { model.type(sign) }
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
        }
        .scrollIndicators(.hidden)
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .background(.bar)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("Keys"))
        .accessibilityIdentifier("terminal.keys")
    }

    private var width: CGFloat { min(unit, 64) }
    private var height: CGFloat { max(44, min(unit, 56)) }

    private func key(
        _ text: String, name: LocalizedStringResource, id: String, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Text(verbatim: text)
                .font(.callout.weight(.medium).monospaced())
                .dynamicTypeSize(...DynamicTypeSize.accessibility1)
                .padding(.horizontal, 6)
                .frame(minWidth: width, minHeight: height - 8)
        }
        .buttonStyle(KeyStyle())
        .frame(minHeight: height)
        .accessibilityLabel(Text(name))
        .accessibilityIdentifier("terminal.key.\(id)")
    }
}

private struct KeyStyle: ButtonStyle {
    var isOn = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(isOn ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
            .background(
                isOn ? AnyShapeStyle(.tint) : AnyShapeStyle(Color(uiColor: .secondarySystemFill)),
                in: .rect(cornerRadius: 8)
            )
            .opacity(configuration.isPressed ? 0.5 : 1)
            .contentShape(.rect)
    }
}

/// Control: a tap holds it for the next key, two hold it until the next tap.
private struct ControlKeyButton: View {
    let model: TerminalModel
    let width: CGFloat
    let height: CGFloat
    @State private var tapped: Date?

    private var state: LocalizedStringResource {
        switch model.control {
        case .off: "Off"
        case .once: "For the next key"
        case .locked: "Locked"
        }
    }

    var body: some View {
        Button {
            // By hand and not with a gesture for two taps, which would hold
            // the first one back until it is sure.
            let now = Date()
            model.tapControl(twice: tapped.map { now.timeIntervalSince($0) < 0.4 } ?? false)
            tapped = now
        } label: {
            HStack(spacing: 3) {
                Text(verbatim: "ctrl")
                    .font(.callout.weight(.medium).monospaced())
                if model.control == .locked {
                    Image(systemName: "lock.fill").font(.caption2)
                }
            }
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
            .padding(.horizontal, 6)
            .frame(minWidth: width, minHeight: height - 8)
        }
        .buttonStyle(KeyStyle(isOn: model.control != .off))
        .frame(minHeight: height)
        .accessibilityLabel(Text("Control"))
        .accessibilityValue(Text(state))
        .accessibilityHint(Text("Tap for the next key. Tap twice to lock it."))
        .accessibilityIdentifier("terminal.key.control")
    }
}

/// An arrow that goes on while it is held.
private struct RepeatingKey: View {
    let symbol: String
    let width: CGFloat
    let height: CGFloat
    let press: () -> Void

    var body: some View {
        Button(action: press) {
            Image(systemName: symbol)
                .font(.callout.weight(.medium))
                .dynamicTypeSize(...DynamicTypeSize.accessibility1)
                .frame(minWidth: width, minHeight: height - 8)
        }
        .buttonRepeatBehavior(.enabled)
        .buttonStyle(KeyStyle())
        .frame(minHeight: height)
    }
}
