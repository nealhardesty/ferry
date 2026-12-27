import SwiftUI

/// Shown when the app lock applies (SPEC §16.2, "Lock"), and as the app's
/// picture in the app switcher while the lock is on. It shows nothing of the
/// user's: no names, no counts.
struct LockScreenView: View {
    let model: AppLockModel

    @State private var digits = ""
    @State private var refusals = 0

    var body: some View {
        ZStack {
            Rectangle().fill(.background).ignoresSafeArea()
            if !model.isLocked {
                // The app switcher's picture, and the moment before the
                // lock is decided at launch: the mark and nothing else.
                mark(side: 88)
            } else if model.asksForPin {
                // Upright, or side by side where the screen is short.
                ViewThatFits(in: .vertical) {
                    VStack(spacing: 18) {
                        heading(markSide: 64)
                        pinEntry
                    }
                    HStack(spacing: 40) {
                        VStack(spacing: 14) { heading(markSide: 56) }
                            .frame(maxWidth: 280)
                        pinEntry
                    }
                    ScrollView {
                        VStack(spacing: 18) {
                            heading(markSide: 48)
                            pinEntry
                        }
                    }
                }
                .padding(24)
            } else {
                VStack(spacing: 20) {
                    Spacer()
                    heading(markSide: 88)
                    Spacer()
                    unlockButton
                    if model.problem == .noPasscode {
                        Button("Open Ferry and Switch Off the App Lock") {
                            Task { await model.giveUpWithoutPasscode() }
                        }
                        .accessibilityIdentifier("lock.give-up")
                    }
                }
                .padding(32)
            }
        }
        .task(id: model.pinWaitEnds) {
            // The keypad comes back by itself when the wait is over.
            guard let end = model.pinWaitEnds else { return }
            let left = end.timeIntervalSinceNow
            if left > 0 { try? await Task.sleep(for: .seconds(left)) }
            if !Task.isCancelled { model.refreshWait() }
        }
        .onChange(of: model.isLocked) { _, _ in digits = "" }
    }

    private func mark(side: CGFloat) -> some View {
        Image(.ferryMark)
            .resizable()
            .frame(width: side, height: side)
            .clipShape(.rect(cornerRadius: side * 0.23, style: .continuous))
            .accessibilityHidden(true)
    }

    @ViewBuilder
    private func heading(markSide: CGFloat) -> some View {
        mark(side: markSide)
        Text("Ferry is locked")
            .font(.title2.bold())
            .accessibilityAddTraits(.isHeader)
            // On the words, not on the whole screen: an identifier on a
            // container replaces those of everything inside it.
            .accessibilityIdentifier("lock.screen")
        problemText
    }

    private var unlockButton: some View {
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
    }

    // MARK: The PIN

    @ViewBuilder private var pinEntry: some View {
        VStack(spacing: 16) {
            PinDots(count: digits.count, refusals: refusals)
            PinPad(digits: $digits, isDisabled: model.pinWaitEnds != nil || model.isAuthenticating, submit: submit) {
                if model.offersBiometrics {
                    Button {
                        Task { await model.unlock() }
                    } label: {
                        Image(systemName: model.biometry.symbol)
                            .font(.title)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                            .contentShape(.circle)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text("Unlock with \(Text(model.biometry.name))"))
                    .accessibilityIdentifier("lock.biometrics")
                } else {
                    Color.clear
                }
            }
            Button(action: submit) {
                Text("Unlock").frame(maxWidth: 240)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)
            .disabled(digits.count < PinRules.minimumDigits || model.pinWaitEnds != nil || model.isAuthenticating)
            .accessibilityIdentifier("lock.pin.unlock")
        }
    }

    private func submit() {
        guard digits.count >= PinRules.minimumDigits else { return }
        let typed = digits
        digits = ""
        Task {
            let outcome = await model.submit(pin: typed)
            if outcome != .accepted, outcome != .noPin { refusals += 1 }
        }
    }

    @ViewBuilder private var problemText: some View {
        if model.asksForPin, let until = model.pinWaitEnds {
            PinWaitText(until: until)
        } else {
            switch model.problem {
            case .refused:
                note("That was not accepted. Try again.")
            case .noPasscode:
                note(
                    "This device no longer has a passcode, so there is nothing for the app lock to ask for. Set a passcode in the Settings app, then switch the app lock on again."
                )
            case .wrongPin(let triesLeft):
                if let triesLeft {
                    note("That is not the PIN. ^[\(triesLeft) more try](inflect: true) before Ferry makes you wait.")
                } else {
                    note("That is not the PIN.")
                }
            case .pinMissing:
                note(
                    "Ferry's PIN is kept on the device it was set on and did not come here with the backup. The device passcode opens Ferry instead; set a new PIN in Settings."
                )
            case nil:
                if model.asksForPin {
                    if !model.offersBiometrics, model.biometry.hasBiometrics {
                        Text(
                            "\(Text(model.biometry.name)) has changed on this device since the PIN was last entered. Enter your Ferry PIN."
                        )
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .accessibilityIdentifier("lock.biometrics-changed")
                    } else {
                        Text("Enter your Ferry PIN.")
                            .foregroundStyle(.secondary)
                            .multilineTextAlignment(.center)
                    }
                } else {
                    Text("Your vaults were locked too.")
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
            }
        }
    }

    private func note(_ text: LocalizedStringResource) -> some View {
        Text(text)
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("lock.problem")
    }
}

#if DEBUG
    #Preview("Locked") {
        let core = PreviewCore()
        let settings = SettingsStore(core: core)
        let model = AppLockModel(
            core: core, settings: settings, authenticator: PreviewAuthenticator(result: .failed),
            verifier: StoredPinVerifier(vault: MemoryPinVault(), cost: .test))
        return LockScreenView(model: model)
            .task {
                await settings.set(.appLock, to: true)
                await model.lock()
                await model.unlock()
            }
    }

    #Preview("Locked, with a PIN") {
        let core = PreviewCore()
        let settings = SettingsStore(core: core)
        let verifier = StoredPinVerifier(vault: MemoryPinVault(), cost: .test)
        let model = AppLockModel(
            core: core, settings: settings, authenticator: PreviewAuthenticator(biometric: .fallback),
            verifier: verifier)
        return LockScreenView(model: model)
            .task {
                await settings.load()
                await settings.set(.appLock, to: true)
                _ = await model.adoptPin("246810")
                await model.lock()
            }
    }
#endif
