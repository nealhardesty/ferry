import SwiftUI

/// Shown when the app lock applies (SPEC §16.2, "Lock"), and as the app's
/// picture in the app switcher while the lock is on. It shows nothing of the
/// user's: no names, no counts.
struct LockScreenView: View {
    let model: AppLockModel

    var body: some View {
        ZStack {
            Rectangle().fill(.background).ignoresSafeArea()
            VStack(spacing: 20) {
                Spacer()
                Image(.ferryMark)
                    .resizable()
                    .frame(width: 88, height: 88)
                    .clipShape(.rect(cornerRadius: 20, style: .continuous))
                    .accessibilityHidden(true)
                if model.isLocked {
                    Text("Ferry is locked")
                        .font(.title2.bold())
                        .accessibilityAddTraits(.isHeader)
                    problemText
                    Spacer()
                    Button {
                        Task { await model.unlock() }
                    } label: {
                        Label {
                            Text("Unlock")
                        } icon: {
                            Image(systemName: model.biometry.symbol)
                        }
                        .frame(maxWidth: 320)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
                    .disabled(model.isAuthenticating)
                    .accessibilityIdentifier("lock.unlock")
                    if model.problem == .noPasscode {
                        Button("Open Ferry and Switch Off the App Lock") {
                            Task { await model.giveUpWithoutPasscode() }
                        }
                        .accessibilityIdentifier("lock.give-up")
                    }
                } else {
                    Spacer()
                }
            }
            .padding(32)
        }
        .accessibilityIdentifier("lock.screen")
    }

    @ViewBuilder private var problemText: some View {
        switch model.problem {
        case .refused:
            Text("That was not accepted. Try again.")
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .accessibilityIdentifier("lock.problem")
        case .noPasscode:
            Text(
                "This device no longer has a passcode, so there is nothing for the app lock to ask for. Set a passcode in the Settings app, then switch the app lock on again."
            )
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            .accessibilityIdentifier("lock.problem")
        case nil:
            Text("Your vaults were locked too.")
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
        }
    }
}

#if DEBUG
    #Preview("Locked") {
        let core = PreviewCore()
        let settings = SettingsStore(core: core)
        let model = AppLockModel(core: core, settings: settings, authenticator: PreviewAuthenticator(result: .failed))
        return LockScreenView(model: model)
            .task {
                await settings.set(.appLock, to: true)
                await model.lock()
                await model.unlock()
            }
    }
#endif
