import FerryCore
import SwiftUI
import UniformTypeIdentifiers

/// Set Up Google Drive (SPEC §8.5, D-10): a wizard.
///
/// Ferry signs in with a Google client ID of the user's own, so there is
/// nothing shared to revoke. Making one is Google's business and happens
/// on Google's pages; this screen makes it a list of numbered steps, each
/// with one button that opens the exact page, with whatever must be
/// entered there ready to copy, and ticked when the person comes back.
/// Then it takes the ID without typing (pasted, from the file Google
/// offers, from a QR code or a link), signs in, and lists the Drive, so it
/// ends at "Drive connected" or at what exactly is wrong.
///
/// Someone who already has a client ID types or pastes it under "Give
/// Ferry the client ID" and signs in: that path is as short as it was.
struct DriveSetupView: View {
    @State private var model: DriveWizardModel
    /// Called when Drive has been added as a location and the person is
    /// done with this screen.
    var onAdded: (LocationRecord) -> Void

    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var scenePhase
    @State private var picksFile = false
    @State private var scans = false
    @State private var copied: String?
    @State private var scanProblem: Problem?

    init(session: SetupSession, onAdded: @escaping (LocationRecord) -> Void = { _ in }) {
        _model = State(initialValue: DriveWizardModel(session: session))
        self.onAdded = onAdded
    }

    private var signIn: DriveSignInModel { model.signIn }

    var body: some View {
        Form {
            if !signIn.accounts.isEmpty {
                Section {
                    ForEach(signIn.accounts, id: \.id) { account in
                        DriveAccountRow(model: signIn, account: account)
                    }
                } header: {
                    Text("Signed-in accounts")
                }
            }

            intro
            if model.clientID == nil || !model.done.isEmpty {
                ForEach(model.steps) { step in
                    stepSection(step)
                }
            }
            handOver
            test

            if signIn.closedWithoutAnswer {
                browserRefusals
            }

            Section {
                HandbookLink(.connections, title: "Google Drive in the handbook")
            }
        }
        .navigationTitle("Set Up Google Drive")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            await signIn.load()
            model.takePending()
        }
        .onDisappear { signIn.keepClientID() }
        // Back from Google's page: its step is ticked.
        .onChange(of: scenePhase) { _, phase in
            if phase == .active {
                model.cameBack()
                model.takePending()
            }
        }
        .onChange(of: DriveClientInbox.shared.pending) { _, _ in model.takePending() }
        .onChange(of: signIn.stage) { _, stage in
            if case .connected = stage { model.finished() }
        }
        .fileImporter(isPresented: $picksFile, allowedContentTypes: [.propertyList, .json, .text, .data]) { result in
            if case .success(let url) = result { model.take(fileAt: url) }
        }
        .sheet(isPresented: $scans) {
            ClientIDScannerSheet { text in
                model.take(scanned: text)
                scans = false
            }
        }
        .problemAlert($scanProblem)
        .accessibilityIdentifier("drive.wizard")
    }

    // MARK: The beginning

    private var intro: some View {
        Section {
            VStack(alignment: .leading, spacing: 8) {
                Text("Ferry signs in to Google Drive with a client ID that is yours.")
                    .font(.headline)
                    .fixedSize(horizontal: false, vertical: true)
                Text("Making one takes about three minutes on Google's pages, costs nothing, and is done once.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.vertical, 2)
            .accessibilityElement(children: .combine)
            DisclosureGroup {
                Text(
                    "Reading and writing a Drive that already exists needs a permission Google calls restricted. An app that asks for it on everybody's behalf must pass a security assessment every year, and can have Google Drive withdrawn from all its users at once. A client of your own has neither trouble: nobody can switch it off for you, and nothing is shared with anyone else who uses Ferry."
                )
                .font(.subheadline)
                .fixedSize(horizontal: false, vertical: true)
                Text(
                    "Ferry cannot make the client for you: Google offers no way to create one from an app, and does not allow its sign-in inside another app's own pages. So each step below opens Google's page in your browser, and what you would have to type there is ready to copy."
                )
                .font(.subheadline)
                .fixedSize(horizontal: false, vertical: true)
            } label: {
                Text("Why Ferry asks for this")
            }
            .accessibilityIdentifier("drive.why")
            Picker(
                "Whose Drive", selection: Binding(get: { model.route }, set: { model.choose($0) })
            ) {
                Text("Only my own").tag(DriveWizardRoute.justMe)
                Text("More than one account").tag(DriveWizardRoute.several)
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("drive.route")
        } footer: {
            switch model.route {
            case .justMe:
                Text(
                    "The shortest way: two steps at Google. The client works for the Google account that makes it and for no other. Nothing has to be published and the sign-in does not expire."
                )
            case .several:
                Text(
                    "For a second Google account, or if Google does not offer you the shorter way: six steps at Google. One of them, publishing, is what keeps the sign-in from ending every week."
                )
            }
        }
    }

    // MARK: A step at Google

    private func stepSection(_ step: DriveWizardStep) -> some View {
        let ticked = model.done.contains(step.kind)
        let open = model.current == step.kind
        let number = model.number(of: step.kind)
        return Section {
            Button {
                withAnimation { model.open(step.kind) }
            } label: {
                HStack(spacing: 12) {
                    Image(systemName: ticked ? "checkmark.circle.fill" : "\(number).circle")
                        .font(.title2)
                        .foregroundStyle(ticked ? AnyShapeStyle(.green) : AnyShapeStyle(.tint))
                        .accessibilityHidden(true)
                    Text(step.title)
                        .font(.body.weight(open ? .semibold : .regular))
                        .foregroundStyle(.primary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 4)
                    Image(systemName: "chevron.forward")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(.tertiary)
                        .rotationEffect(.degrees(open ? 90 : 0))
                        .accessibilityHidden(true)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(
                Text("Step \(number) of \(model.stepCount): \(Text(step.title))")
            )
            .accessibilityValue(ticked ? Text("Done") : Text("Not done"))
            .accessibilityHint(open ? Text("Closes the step") : Text("Opens the step"))
            .accessibilityIdentifier("drive.step.\(step.kind.rawValue)")

            if open {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(Array(step.lines.enumerated()), id: \.offset) { _, line in
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Text(verbatim: "•").foregroundStyle(.secondary).accessibilityHidden(true)
                            Text(line).fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                .font(.subheadline)
                if let caution = step.caution {
                    Label {
                        Text(caution)
                            .font(.subheadline.weight(.medium))
                            .fixedSize(horizontal: false, vertical: true)
                    } icon: {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                    }
                    .accessibilityIdentifier("drive.step.\(step.kind.rawValue).caution")
                }
                ForEach(step.copies) { copy in
                    copyRow(copy)
                }
                Button {
                    model.leaving(for: step.kind)
                    openURL(step.page.url)
                } label: {
                    Label("Open Google's Page", systemImage: "safari")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .accessibilityHint(Text("Opens your browser. Come back to Ferry when the step is done."))
                .accessibilityIdentifier("drive.step.\(step.kind.rawValue).open")
                Button {
                    withAnimation { model.setDone(step.kind, !ticked) }
                } label: {
                    if ticked {
                        Label("Not Done Yet", systemImage: "arrow.uturn.backward")
                    } else {
                        Label("I Have Done This", systemImage: "checkmark")
                    }
                }
                .accessibilityIdentifier("drive.step.\(step.kind.rawValue).done")
            }
        } header: {
            if number == 1 { Text("At Google") }
        }
    }

    /// Something to paste into Google's form: one tap copies it.
    private func copyRow(_ copy: DriveWizardCopy) -> some View {
        Button {
            UIPasteboard.general.string = copy.value
            withAnimation { copied = copy.value }
        } label: {
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(copy.label)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    Text(verbatim: copy.value)
                        .font(.subheadline.monospaced())
                        .foregroundStyle(.primary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 4)
                if copied == copy.value {
                    Label("Copied", systemImage: "checkmark")
                        .font(.subheadline)
                        .foregroundStyle(.green)
                } else {
                    Label("Copy", systemImage: "doc.on.doc")
                        .font(.subheadline)
                }
            }
            .contentShape(.rect)
        }
        .accessibilityLabel(Text("Copy \(Text(copy.label)): \(copy.value)"))
        .accessibilityValue(copied == copy.value ? Text("Copied") : Text(verbatim: ""))
        .accessibilityIdentifier("drive.copy.\(copy.value)")
    }

    // MARK: Handing the ID over

    /// Whether the ID is shown masked: it came from somewhere other than
    /// this screen's keyboard, or was here already.
    private var showsMasked: Bool {
        guard model.clientID != nil else { return false }
        if case .taken(.typed)? = model.intake { return false }
        return model.intake != nil || !typing
    }

    @State private var typing = false

    private var handOver: some View {
        Section {
            if showsMasked, let id = model.clientID {
                VStack(alignment: .leading, spacing: 4) {
                    Label {
                        Text("Ferry has your client ID")
                            .font(.body.weight(.semibold))
                    } icon: {
                        Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
                    }
                    Text(verbatim: id.masked)
                        .font(.footnote.monospaced())
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                        // Read out as what it is, not letter by letter.
                        .accessibilityLabel(Text("Client ID of project number \(id.projectNumber), hidden"))
                    Text("Project number \(id.projectNumber). It should match the one Google's page shows.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.vertical, 2)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("drive.client-id.taken")
                Button("Use Another Client ID") {
                    typing = false
                    model.forgetClientID()
                }
                .accessibilityIdentifier("drive.client-id.change")
            } else {
                LabeledContent {
                    PasteButton(payloadType: String.self) { strings in
                        let text = strings.joined(separator: "\n")
                        Task { @MainActor in model.take(text: text) }
                    }
                    .buttonBorderShape(.capsule)
                    .accessibilityIdentifier("drive.client-id.paste")
                } label: {
                    Text("Copied it at Google?")
                }
                Button {
                    picksFile = true
                } label: {
                    Label("Choose the File Google Gave You…", systemImage: "doc.badge.arrow.up")
                }
                .accessibilityIdentifier("drive.client-id.file")
                if ClientIDScannerSheet.isSupported {
                    Button {
                        Task { await scan() }
                    } label: {
                        Label("Scan a QR Code…", systemImage: "qrcode.viewfinder")
                    }
                    .accessibilityIdentifier("drive.client-id.scan")
                }
                TextField(
                    text: Binding(
                        get: { signIn.clientID },
                        set: {
                            // Return ends the typing: the field grows
                            // downwards, so it would otherwise start a line.
                            let done = $0.contains("\n")
                            signIn.clientID = $0.replacingOccurrences(of: "\n", with: "")
                            typing = !(done && signIn.looksValid)
                        }),
                    prompt: Text(verbatim: "1234567890-abc….apps.googleusercontent.com"),
                    axis: .vertical
                ) { Text("Client ID") }
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .font(.footnote.monospaced())
                .accessibilityIdentifier("drive.client-id")
                if !signIn.clientID.isEmpty, !signIn.looksValid {
                    Text("A Google client ID ends in .apps.googleusercontent.com.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("drive.client-id.hint")
                }
                if case .nothing(let source)? = model.intake {
                    Label {
                        Text(Self.nothingFound(source))
                            .font(.subheadline)
                            .fixedSize(horizontal: false, vertical: true)
                    } icon: {
                        Image(systemName: "questionmark.circle").foregroundStyle(.orange)
                    }
                    .accessibilityIdentifier("drive.client-id.nothing")
                }
            }
        } header: {
            Text("Step \(model.steps.count + 1) of \(model.stepCount): give Ferry the client ID")
        } footer: {
            if !showsMasked {
                Text(
                    "Paste takes the ID out of whatever you copied, the whole line if need be. The file is the one Google offers as “Download plist”. On a computer, the guide in Ferry's repository makes a QR code or a link from the ID. Or type it. The client ID is kept in this device's Keychain and nowhere else."
                )
            }
        }
    }

    private static func nothingFound(_ source: DriveWizardModel.Source) -> LocalizedStringResource {
        switch source {
        case .pasted:
            "What you copied holds no Google client ID. Copy the line that ends in .apps.googleusercontent.com."
        case .file: "That file holds no Google client ID. Choose the one Google offered for the iOS client."
        case .scanned: "That code holds no Google client ID."
        case .link, .typed: "No Google client ID was found there."
        }
    }

    /// Asks for the camera at the moment it is first needed (SPEC §22.3),
    /// then scans.
    private func scan() async {
        if await ClientIDScannerSheet.allowed() {
            scans = true
        } else {
            scanProblem = Problem(
                "Ferry may not use the camera.",
                advice: "Allow it for Ferry in the Settings app, under Camera, or give the client ID another way.")
        }
    }

    // MARK: Signing in and testing

    private var test: some View {
        Section {
            switch signIn.stage {
            case .connected(let items):
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Drive connected")
                            .font(.body.weight(.semibold))
                        Text("Ferry listed the top of your Drive: ^[\(items) item](inflect: true).")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                } icon: {
                    Image(systemName: "checkmark.seal.fill").foregroundStyle(.green)
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("drive.connected")
                if model.route == .several, !model.done.contains(.publish) {
                    Label {
                        Text(
                            "If the sign-in screen is still in “Testing”, Google ends this sign-in in 7 days. Publishing it (step \(model.number(of: .publish))) stops that."
                        )
                        .font(.subheadline)
                        .fixedSize(horizontal: false, vertical: true)
                    } icon: {
                        Image(systemName: "calendar.badge.exclamationmark").foregroundStyle(.orange)
                    }
                    .accessibilityIdentifier("drive.connected.expiry")
                }
                Button {
                    if let location = signIn.location { onAdded(location) }
                } label: {
                    Text("Done").frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("drive.done")
            default:
                if signIn.location != nil {
                    // Signed in and added; only the listing is in doubt.
                    Button {
                        Task { await signIn.testListing() }
                    } label: {
                        working("Test Again", "arrow.clockwise")
                    }
                    .disabled(signIn.isWorking || signIn.stage == .listing)
                    .accessibilityIdentifier("drive.test-again")
                    Button("Finish Without Testing") {
                        if let location = signIn.location { onAdded(location) }
                    }
                    .accessibilityIdentifier("drive.done.untested")
                } else {
                    Button {
                        Task { await signIn.signIn() }
                    } label: {
                        working("Sign In to Google and Test", "person.crop.circle.badge.checkmark")
                    }
                    .disabled(!signIn.canSignIn)
                    .accessibilityIdentifier("drive.sign-in")
                }
                if let words = Self.words(signIn.stage) {
                    Text(words)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("drive.stage")
                }
            }
            if let problem = signIn.problem {
                ProblemRow(problem: problem)
                    .accessibilityIdentifier("drive.problem")
                if let kind = signIn.fault?.step, let step = step(for: kind) {
                    Button {
                        withAnimation { model.revisit(step.kind) }
                    } label: {
                        Label("Go Back to “\(Text(step.title))”", systemImage: "arrow.uturn.up")
                    }
                    .accessibilityIdentifier("drive.problem.revisit")
                }
            }
        } header: {
            Text("Step \(model.stepCount) of \(model.stepCount): sign in and test")
        } footer: {
            if signIn.stage == .idle, signIn.location == nil {
                Text(
                    "Google's own page opens for the sign-in; Ferry never sees your Google password. For a client of your own Google may say it “hasn’t verified this app”: the app is yours, so choose Advanced and continue. If Google shows a tick box beside the Drive permission, tick it. Ferry then lists your Drive once, to prove that everything works."
                )
            }
        }
    }

    private func working(_ title: LocalizedStringResource, _ symbol: String) -> some View {
        HStack {
            Label {
                Text(title)
            } icon: {
                Image(systemName: symbol)
            }
            if signIn.isWorking || signIn.stage == .listing {
                Spacer()
                ProgressView()
            }
        }
    }

    private static func words(_ stage: DriveSignInModel.Stage) -> LocalizedStringResource? {
        switch stage {
        case .idle, .connected: nil
        case .signingIn: "Waiting for Google's sign-in…"
        case .adding: "Signed in. Adding your Drive as a location…"
        case .listing: "Listing your Drive, as a test…"
        }
    }

    /// The step of this way through that a fault points at.
    private func step(for kind: DriveWizardStep.Kind) -> DriveWizardStep? {
        model.steps.first { $0.kind == kind }
            ?? (kind == .client ? model.steps.first { $0.kind == .personalClient } : nil)
    }

    // MARK: What only the person saw

    private var browserRefusals: some View {
        Section {
            ForEach(DriveBrowserRefusal.all) { refusal in
                VStack(alignment: .leading, spacing: 4) {
                    Text(refusal.says)
                        .font(.subheadline.weight(.semibold))
                        .fixedSize(horizontal: false, vertical: true)
                    Text(refusal.means)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    if let kind = refusal.step, let step = step(for: kind) {
                        Button {
                            withAnimation { model.revisit(step.kind) }
                        } label: {
                            Text("Go Back to “\(Text(step.title))”")
                                .font(.subheadline)
                        }
                        .buttonStyle(.borderless)
                        .accessibilityIdentifier("drive.refusal.\(refusal.id).revisit")
                    }
                }
                .padding(.vertical, 2)
                .accessibilityIdentifier("drive.refusal.\(refusal.id)")
            }
        } header: {
            Text("Did Google show an error instead?")
        } footer: {
            Text(
                "The sign-in page was closed before Google answered. If you closed it yourself, nothing is wrong: sign in again when you are ready. If Google showed one of these, Ferry was not told; this is what each means."
            )
        }
        .accessibilityIdentifier("drive.refusals")
    }
}

/// One Google account: who it is, whether its sign-in still works, and what
/// can be done about it.
struct DriveAccountRow: View {
    let model: DriveSignInModel
    let account: AccountRecord

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                Image(systemName: "person.crop.circle")
                    .font(.title2)
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: account.login ?? account.displayName)
                    HStack(spacing: 4) {
                        Image(
                            systemName: account.state == .ok
                                ? "checkmark.circle.fill" : "person.crop.circle.badge.exclamationmark"
                        )
                        .accessibilityHidden(true)
                        Text(account.state == .ok ? "Signed in" : "Needs sign-in")
                    }
                    .font(.subheadline)
                    .foregroundStyle(account.state == .ok ? .green : .red)
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("drive.account.\(account.id)")

            if account.state != .ok {
                Button("Sign In Again") {
                    Task { await model.signInAgain(account) }
                }
                .accessibilityIdentifier("drive.account.sign-in-again")
            } else if model.connection(for: account) == nil {
                Button("Add Its Drive as a Location") {
                    Task { await model.use(account) }
                }
                .accessibilityIdentifier("drive.account.use")
            }
        }
        .buttonStyle(.borderless)
        .disabled(model.isWorking)
        .padding(.vertical, 2)
    }
}

#if DEBUG
    #Preview {
        SetupPreview { session in
            NavigationStack { DriveSetupView(session: session) }
        }
    }
#endif
