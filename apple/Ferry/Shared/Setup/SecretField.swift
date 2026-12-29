import SwiftUI

/// A field for a password or a secret key, with a button that shows what was
/// typed. What is typed is never offered to the keyboard's learning, never
/// spoken letter by letter unless shown, and never in a preview.
struct SecretField: View {
    let title: LocalizedStringResource
    @Binding var text: String
    /// A new secret is offered to the password manager as one to save; an
    /// existing one as one to fill in.
    var isNew = false
    /// A token of a server: the system does not offer to save it, which it
    /// does the moment the field goes, before the server has accepted it.
    var isToken = false
    var identifier: String?
    /// The screen's own focus, when it moves focus to this field itself.
    var focus: FocusState<Bool>.Binding?

    @State private var revealed = false
    @FocusState private var ownFocus: Bool

    private var focused: FocusState<Bool>.Binding { focus ?? $ownFocus }

    var body: some View {
        HStack(spacing: 8) {
            Group {
                if revealed {
                    TextField(text: $text) { Text(title) }
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                        .fontDesign(.monospaced)
                } else {
                    SecureField(text: $text) { Text(title) }
                }
            }
            .textContentType(isToken ? nil : isNew ? .newPassword : .password)
            .focused(focused)
            .accessibilityIdentifier(identifier ?? "")

            Button {
                revealed.toggle()
                focused.wrappedValue = true
            } label: {
                Image(systemName: revealed ? "eye.slash" : "eye")
                    .foregroundStyle(.secondary)
                    .frame(minWidth: 32, minHeight: 32)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(revealed ? Text("Hide") : Text("Show"))
            .accessibilityValue(Text(title))
        }
    }
}

#if DEBUG
    #Preview {
        @Previewable @State var text = ""
        Form {
            SecretField(title: "Password", text: $text)
        }
    }
#endif
