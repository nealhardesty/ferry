import FerryCore
import SwiftUI

/// Welcome (SPEC §22.3): what Ferry is, a name for this device, and a first
/// location, in under a minute. Every step can be skipped.
struct WelcomeView: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var model: WelcomeModel
    @State private var picksFolder = false
    @State private var addsConnection = false
    @State private var restores = false
    @FocusState private var nameFocused: Bool

    init(session: SetupSession) {
        _model = State(initialValue: WelcomeModel(session: session))
    }

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(spacing: 24) {
                    switch model.step {
                    case .hello: hello
                    case .name: name
                    case .location: location
                    case .done: done
                    }
                }
                .frame(maxWidth: 520)
                .padding(.horizontal, 28)
                .padding(.top, 48)
                .padding(.bottom, 24)
                .frame(maxWidth: .infinity)
            }
            .scrollBounceBehavior(.basedOnSize)

            footer
                .frame(maxWidth: 520)
                .padding(.horizontal, 28)
                .padding(.bottom, 20)
        }
        .background(.background)
        .animation(reduceMotion ? nil : .snappy, value: model.step)
        .interactiveDismissDisabled()
        .fileImporter(isPresented: $picksFolder, allowedContentTypes: [.folder]) { result in
            if case .success(let url) = result {
                Task { await model.usePicked(url) }
            }
        }
        .sheet(isPresented: $addsConnection) {
            AddConnectionView { location in model.added(location) }
                .environment(setup)
        }
        .sheet(isPresented: $restores) {
            // Everything is set up then: Welcome has nothing left to ask.
            RestoreView(session: setup) { setup.finishWelcome() }
                .environment(setup)
        }
        .problemAlert($model.problem)
    }

    // MARK: Steps

    @ViewBuilder private var hello: some View {
        Image(.ferryMark)
            .resizable()
            .frame(width: 96, height: 96)
            .clipShape(.rect(cornerRadius: 22, style: .continuous))
            .accessibilityHidden(true)
        heading("Welcome to Ferry", "Your files, wherever they are, kept the same.")
            .accessibilityIdentifier("welcome.hello")
        VStack(alignment: .leading, spacing: 18) {
            point(
                "folder", "Browse everything",
                "This device, a NAS, a bucket, a WebDAV server: one place to open, move and edit files.")
            point(
                "lock.shield", "Keep some of it private",
                "Vaults encrypt files before they leave this device, in the Cryptomator format.")
            point(
                "hand.raised", "Nothing leaves without you",
                "No account, no analytics. Passwords stay in this device's Keychain.")
        }
    }

    @ViewBuilder private var name: some View {
        symbol("iphone")
        heading(
            "Name this device",
            "When two devices change the same file, Ferry keeps both and uses this name to say whose copy is whose.")
        TextField("Device name", text: $model.deviceName)
            .textFieldStyle(.roundedBorder)
            .font(.title3)
            .submitLabel(.continue)
            .focused($nameFocused)
            .onSubmit { Task { await model.saveName() } }
            .accessibilityIdentifier("welcome.name")
    }

    @ViewBuilder private var location: some View {
        symbol("folder")
        heading(
            "Your files",
            "\(model.ownFolderName) is ready to use. Add the rest of your files now, or at any time."
        )
        .accessibilityIdentifier("welcome.files")
        VStack(spacing: 12) {
            // One tap each, and neither is needed (SPEC §22.3).
            ForEach(WholePlace.allCases) { place in
                Button {
                    Task { await model.useAll(of: place) }
                } label: {
                    WholePlaceLabel(model: model.wholePlaces, place: place)
                        .padding(16)
                        .background(.fill.tertiary, in: .rect(cornerRadius: 16, style: .continuous))
                        .contentShape(.rect(cornerRadius: 16, style: .continuous))
                }
                .buttonStyle(.plain)
                .allowsHitTesting(!model.wholePlaces.isAdded(place))
                .disabled(!model.wholePlaces.isOffered(place))
                .accessibilityIdentifier("welcome.wholeplace.\(place.rawValue)")
            }
            choice(
                symbol: "folder.badge.plus", title: "A Folder from Files",
                blurb: "Any folder in Files, such as another app's. It syncs only while Ferry is open.",
                identifier: "welcome.location.folder"
            ) {
                picksFolder = true
            }
            choice(
                symbol: "server.rack", title: "A Server or Account",
                blurb: "A NAS or computer (SMB), an S3 bucket, WebDAV or Nextcloud.",
                identifier: "welcome.location.connection"
            ) {
                addsConnection = true
            }
            choice(
                symbol: "ferry", title: "Only \(model.ownFolderName)",
                blurb:
                    "Ferry's folder on this device. The Files app shows it, and Ferry can sync it while the app is closed.",
                identifier: "welcome.location.own"
            ) {
                Task { await model.useOwnFolder() }
            }
        }
        .disabled(model.isWorking || model.wholePlaces.busy != nil)
        .problemAlert(Bindable(model.wholePlaces).problem)
    }

    @ViewBuilder private var done: some View {
        symbol(model.location == nil ? "checkmark.circle" : "checkmark.circle.fill", tint: .green)
        if let location = model.location {
            heading("\(location.name) is ready", "Open it to look around. Add more locations, or a vault, from Browse.")
                .accessibilityIdentifier("welcome.done")
        } else {
            heading("You're set", "Add a location whenever you like, from Browse or from Settings.")
                .accessibilityIdentifier("welcome.done")
        }
        HandbookTeaser()
    }

    // MARK: Footer

    @ViewBuilder private var footer: some View {
        VStack(spacing: 10) {
            switch model.step {
            case .hello:
                primary("Get Started", identifier: "welcome.start") { model.next() }
                Button("Restore from a Backup") { restores = true }
                    .accessibilityIdentifier("welcome.restore")
            case .name:
                primary("Continue", identifier: "welcome.name.continue") { Task { await model.saveName() } }
            case .location:
                if model.isWorking { ProgressView() }
                if model.location == nil {
                    Button("Skip for Now") { model.skipLocation() }
                        .accessibilityIdentifier("welcome.location.skip")
                } else {
                    primary("Continue", identifier: "welcome.location.continue") { model.skipLocation() }
                }
            case .done:
                primary(model.location == nil ? "Start Using Ferry" : "Open It", identifier: "welcome.finish") {
                    model.finish()
                }
            }
            if model.step == .name || model.step == .location {
                Button("Back") { model.back() }
                    .font(.subheadline)
                    .accessibilityIdentifier("welcome.back")
            }
        }
    }

    // MARK: Pieces

    private func heading(_ title: LocalizedStringResource, _ text: LocalizedStringResource) -> some View {
        VStack(spacing: 8) {
            Text(title)
                .font(.largeTitle.bold())
                .multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader)
            Text(text)
                .font(.body)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private func symbol(_ name: String, tint: Color = .accentColor) -> some View {
        Image(systemName: name)
            .font(.system(size: 56, weight: .regular))
            .foregroundStyle(tint)
            .frame(height: 80)
            .accessibilityHidden(true)
    }

    private func point(
        _ symbol: String, _ title: LocalizedStringResource, _ text: LocalizedStringResource
    ) -> some View {
        HStack(alignment: .top, spacing: 14) {
            Image(systemName: symbol)
                .font(.title2)
                .foregroundStyle(.tint)
                .frame(width: 36)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.headline)
                Text(text)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func choice(
        symbol: String, title: LocalizedStringResource, blurb: LocalizedStringResource, identifier: String,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Image(systemName: symbol)
                    .font(.title2)
                    .foregroundStyle(.tint)
                    .frame(width: 36)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.headline)
                        .foregroundStyle(.primary)
                    Text(blurb)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.forward")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.tertiary)
                    .accessibilityHidden(true)
            }
            .padding(16)
            .background(.fill.tertiary, in: .rect(cornerRadius: 16, style: .continuous))
            .contentShape(.rect(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(identifier)
    }

    private func primary(
        _ title: LocalizedStringResource, identifier: String, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Text(title)
                .font(.headline)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 4)
        }
        .buttonStyle(.borderedProminent)
        .controlSize(.large)
        .accessibilityIdentifier(identifier)
    }
}

/// One line that says the handbook exists, at the end of Welcome.
private struct HandbookTeaser: View {
    var body: some View {
        Label {
            Text("Help, in Settings, explains each part of Ferry in plain words.")
                .font(.subheadline)
                .foregroundStyle(.secondary)
        } icon: {
            Image(systemName: "book")
                .foregroundStyle(.secondary)
        }
        .padding(.top, 8)
    }
}

#if DEBUG
    #Preview("Welcome") {
        SetupPreview(scenario: .fresh) { session in WelcomeView(session: session) }
    }
#endif
