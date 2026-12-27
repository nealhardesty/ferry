import SwiftUI

/// Setting, changing and giving up the Ferry PIN (SPEC §14.3), from
/// Settings › Security.
///
/// A first PIN is preceded by one screen that says there is no reset, as
/// the specification requires; a new PIN is always typed twice; and anything
/// that weakens the lock is confirmed by the PIN in force, never by a face,
/// a finger or the phone's passcode.
struct PinSheet: View {
    enum Purpose: Identifiable, Equatable {
        /// A first PIN, in place of the device passcode.
        case adopt
        /// A new PIN in place of the one in force.
        case change
        /// Switching the lock off, or going back to the device passcode.
        case confirm(AppLockModel.GuardedChange)

        var id: String {
            switch self {
            case .adopt: "adopt"
            case .change: "change"
            case .confirm(.switchOff): "off"
            case .confirm: "passcode"
            }
        }
    }

    private enum Stage: Equatable {
        /// What a PIN means, before one is set.
        case warning
        /// The PIN in force.
        case current
        case new
        case again
    }

    let model: AppLockModel
    let purpose: Purpose

    @Environment(\.dismiss) private var dismiss
    @State private var stage: Stage
    @State private var digits = ""
    @State private var current = ""
    @State private var chosen = ""
    @State private var refusals = 0
    @State private var working = false
    @State private var note: LocalizedStringResource?
    @State private var waitEnds: Date?

    init(model: AppLockModel, purpose: Purpose) {
        self.model = model
        self.purpose = purpose
        _stage = State(initialValue: purpose == .adopt ? .warning : .current)
    }

    var body: some View {
        NavigationStack {
            Group {
                if stage == .warning {
                    warning
                } else {
                    entry
                }
            }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .accessibilityIdentifier("pin.cancel")
                }
            }
        }
        .interactiveDismissDisabled(working)
        .task(id: waitEnds) {
            guard let end = waitEnds else { return }
            let left = end.timeIntervalSinceNow
            if left > 0 { try? await Task.sleep(for: .seconds(left)) }
            if !Task.isCancelled {
                model.refreshWait()
                waitEnds = model.pinWaitEnds
            }
        }
        .onAppear {
            model.refreshWait()
            waitEnds = model.pinWaitEnds
        }
        .accessibilityIdentifier("pin.sheet")
    }

    private var title: LocalizedStringResource {
        switch purpose {
        case .adopt: "Ferry PIN"
        case .change: "Change the PIN"
        case .confirm(.switchOff): "Switch Off the App Lock"
        case .confirm: "Use the Device Passcode"
        }
    }

    // MARK: Before a first PIN

    private var warning: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                Image(systemName: "lock.shield")
                    .font(.system(size: 52))
                    .foregroundStyle(.tint)
                    .frame(maxWidth: .infinity)
                    .accessibilityHidden(true)
                Text("A PIN that only Ferry knows")
                    .font(.title2.bold())
                    .frame(maxWidth: .infinity)
                    .multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader)
                point(
                    "lock.iphone",
                    "The device passcode will no longer open Ferry. Someone who knows the phone's passcode still cannot get in."
                )
                if model.biometry.hasBiometrics {
                    point(
                        model.biometry.symbol,
                        "\(model.biometry.name) stays the quick way in. After a face or a finger is added to this device, Ferry asks for the PIN once before it trusts them again."
                    )
                }
                point(
                    "hourglass",
                    "After five wrong tries Ferry makes you wait a minute, and twice as long after each further one, up to an hour."
                )
                VStack(alignment: .leading, spacing: 6) {
                    Label("There is no reset", systemImage: "exclamationmark.triangle.fill")
                        .font(.headline)
                    Text(
                        "If you forget the PIN, the only way back in is to delete Ferry and install it again. That removes Ferry's own storage, its syncs and its saved sign-ins. Folders you picked elsewhere and everything on your servers are left untouched."
                    )
                    .font(.subheadline)
                    .fixedSize(horizontal: false, vertical: true)
                }
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.orange.opacity(0.14), in: .rect(cornerRadius: 12, style: .continuous))
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("pin.no-reset")
                Button {
                    stage = .new
                } label: {
                    Text("Choose a PIN").frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .accessibilityIdentifier("pin.continue")
            }
            .padding(24)
            .frame(maxWidth: 520)
            .frame(maxWidth: .infinity)
        }
    }

    private func point(_ symbol: String, _ text: LocalizedStringResource) -> some View {
        Label {
            Text(text).fixedSize(horizontal: false, vertical: true)
        } icon: {
            Image(systemName: symbol).foregroundStyle(.tint)
        }
    }

    // MARK: Typing

    private var entry: some View {
        ScrollView {
            VStack(spacing: 18) {
                Text(prompt)
                    .font(.title3.weight(.semibold))
                    .multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier("pin.prompt")
                if let waitEnds, stage == .current {
                    PinWaitText(until: waitEnds)
                } else if let note {
                    Text(note)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("pin.note")
                } else if stage == .new {
                    Text("Six digits or more.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                PinDots(count: digits.count, refusals: refusals)
                PinPad(digits: $digits, isDisabled: blocked, submit: advance)
                Button(action: advance) {
                    Text(actionTitle).frame(maxWidth: 240)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .disabled(digits.count < PinRules.minimumDigits || blocked)
                .accessibilityIdentifier("pin.next")
            }
            .padding(24)
            .frame(maxWidth: .infinity)
        }
    }

    private var blocked: Bool { working || (stage == .current && waitEnds != nil) }

    private var prompt: LocalizedStringResource {
        switch stage {
        case .current: "Enter your Ferry PIN"
        case .new: purpose == .change ? "Enter a new PIN" : "Choose a PIN"
        case .again: "Enter it once more"
        case .warning: ""
        }
    }

    private var actionTitle: LocalizedStringResource {
        switch (stage, purpose) {
        case (.current, .change): "Next"
        case (.current, .confirm(.switchOff)): "Switch Off"
        case (.current, _): "Use the Device Passcode"
        case (.new, _): "Next"
        default: "Set the PIN"
        }
    }

    private func advance() {
        guard digits.count >= PinRules.minimumDigits, !blocked else { return }
        let typed = digits
        digits = ""
        note = nil
        switch stage {
        case .warning:
            break
        case .current:
            if purpose == .change {
                // Checked together with the new one, at the end: one try
                // is one count, and a wrong PIN comes back here.
                current = typed
                stage = .new
            } else if case .confirm(let change) = purpose {
                finish { await model.apply(change, confirmedBy: typed) }
            }
        case .new:
            chosen = typed
            stage = .again
        case .again:
            guard typed == chosen else {
                refusals += 1
                chosen = ""
                stage = .new
                note = "Those two were not the same. Choose a PIN again."
                return
            }
            if purpose == .change {
                let old = current
                finish { await model.apply(.newPin(typed), confirmedBy: old) }
            } else {
                working = true
                Task {
                    let result = await model.adoptPin(typed)
                    working = false
                    switch result {
                    case .success:
                        dismiss()
                    case .cancelled:
                        stage = .new
                        note = "Nothing was changed."
                    case .unavailable, .failed:
                        stage = .new
                        refusals += 1
                        note = "The device did not confirm it was you, so no PIN was set."
                    }
                }
            }
        }
    }

    private func finish(_ change: @escaping @MainActor () async -> PinOutcome) {
        working = true
        Task {
            let outcome = await change()
            working = false
            switch outcome {
            case .accepted:
                dismiss()
            case .wrong(let triesLeft):
                refusals += 1
                current = ""
                chosen = ""
                stage = .current
                if let triesLeft {
                    note =
                        "That is not the PIN. ^[\(triesLeft) more try](inflect: true) before Ferry makes you wait."
                } else {
                    note = "That is not the PIN."
                }
            case .waiting(let until):
                refusals += 1
                current = ""
                chosen = ""
                stage = .current
                waitEnds = until
            case .noPin:
                stage = .current
                note = "Nothing was changed."
            }
        }
    }
}
