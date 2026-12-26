import SwiftUI

/// The digits typed so far, as dots: how many, never which.
struct PinDots: View {
    let count: Int
    /// Shakes once each time it changes: a wrong PIN.
    var refusals = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 12) {
            // Six places are drawn from the start, since no PIN is shorter;
            // a longer one grows the row.
            ForEach(0..<max(PinRules.minimumDigits, count), id: \.self) { place in
                Circle()
                    .strokeBorder(.tint, lineWidth: 1.5)
                    .background(Circle().fill(place < count ? AnyShapeStyle(.tint) : AnyShapeStyle(.clear)))
                    .frame(width: 13, height: 13)
            }
        }
        .frame(minHeight: 20)
        .modifier(Shake(times: reduceMotion ? 0 : CGFloat(refusals)))
        .animation(reduceMotion ? nil : .default, value: refusals)
        .accessibilityElement()
        .accessibilityLabel(Text("PIN"))
        .accessibilityValue(Text("^[\(count) digit](inflect: true) entered"))
        .accessibilityIdentifier("pin.dots")
    }
}

/// A sideways shake, the way a refused passcode moves.
private struct Shake: GeometryEffect {
    var times: CGFloat
    var animatableData: CGFloat {
        get { times }
        set { times = newValue }
    }

    func effectValue(size: CGSize) -> ProjectionTransform {
        ProjectionTransform(CGAffineTransform(translationX: 9 * sin(times * .pi * 4), y: 0))
    }
}

/// Ferry's own keypad: ten digits, delete, and room for one more key.
///
/// A keypad of buttons and not the system keyboard, because the lock screen
/// lives in a window of its own above everything (`Curtain`), where a text
/// field would have to fight for the keyboard, and because a keypad never
/// offers to paste, predict or remember. A hardware keyboard types into it
/// all the same.
struct PinPad<Extra: View>: View {
    @Binding var digits: String
    var isDisabled = false
    /// Return on a hardware keyboard.
    var submit: () -> Void = {}
    /// The key at the bottom left: Face ID on the lock screen.
    @ViewBuilder var extra: () -> Extra

    @FocusState private var focused: Bool
    @ScaledMetric(relativeTo: .title) private var side: CGFloat = 72

    private var keySide: CGFloat { min(side, 92) }

    var body: some View {
        Grid(horizontalSpacing: 20, verticalSpacing: 12) {
            ForEach(0..<3, id: \.self) { row in
                GridRow {
                    ForEach(1..<4, id: \.self) { column in
                        key(row * 3 + column)
                    }
                }
            }
            GridRow {
                extra().frame(width: keySide, height: keySide)
                key(0)
                Button {
                    if !digits.isEmpty { digits.removeLast() }
                } label: {
                    Image(systemName: "delete.left")
                        .font(.title2)
                        .frame(width: keySide, height: keySide)
                        .contentShape(.circle)
                }
                .buttonStyle(.plain)
                .disabled(digits.isEmpty)
                .accessibilityLabel(Text("Delete"))
                .accessibilityIdentifier("pin.key.delete")
            }
        }
        .disabled(isDisabled)
        .opacity(isDisabled ? 0.4 : 1)
        // Numbers do not grow past what the keys can hold; the keys grow
        // with the text up to a size that still fits a phone.
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
        .focusable()
        .focusEffectDisabled()
        .focused($focused)
        .onAppear { focused = true }
        .onKeyPress { press in
            guard !isDisabled else { return .ignored }
            if press.key == .return {
                submit()
                return .handled
            }
            if press.key == .delete || press.key == .deleteForward {
                if !digits.isEmpty { digits.removeLast() }
                return .handled
            }
            guard let character = press.characters.first, press.characters.count == 1, character.isASCII,
                character.isNumber
            else { return .ignored }
            type(String(character))
            return .handled
        }
    }

    private func key(_ digit: Int) -> some View {
        Button {
            type("\(digit)")
        } label: {
            Text(verbatim: "\(digit)")
                .font(.title.weight(.medium))
                .monospacedDigit()
                .frame(width: keySide, height: keySide)
                .background(.quaternary, in: .circle)
                .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("pin.key.\(digit)")
    }

    private func type(_ digit: String) {
        guard digits.count < PinRules.maximumDigits else { return }
        digits += digit
    }
}

extension PinPad where Extra == Color {
    init(digits: Binding<String>, isDisabled: Bool = false, submit: @escaping () -> Void = {}) {
        self.init(digits: digits, isDisabled: isDisabled, submit: submit) { Color.clear }
    }
}

/// "Try again in 0:42", counting by itself.
struct PinWaitText: View {
    let until: Date

    var body: some View {
        Text("Too many wrong tries. Try again in \(Text(until, style: .timer)).")
            .monospacedDigit()
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            .accessibilityIdentifier("pin.waiting")
    }
}
