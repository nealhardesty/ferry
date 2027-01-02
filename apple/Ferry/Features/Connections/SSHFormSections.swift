import FerryCore
import SwiftUI
import UniformTypeIdentifiers

/// The form of a computer over SSH (SPEC §16.2): an address, a user name
/// and a password or a key. Everything else has a default that is right
/// for most and is under Options.
struct SSHFormSections<Test: View>: View {
    @Environment(SetupSession.self) private var setup
    let model: ConnectionFormModel
    let finder: ServerFinderModel
    @ViewBuilder let test: Test

    @FocusState private var onAddress: Bool
    @State private var choosesFile = false
    @State private var showsMore = false
    @State private var passphrase = ""

    private var ssh: SSHForm { model.ssh }

    var body: some View {
        @Bindable var ssh = model.ssh
        if !model.isEditing {
            Section {
                FoundServers(model: finder, prefix: "connection.ssh") { model.use($0) }
            } footer: {
                FoundServersFooter(model: finder)
            }
        }
        Section {
            TextField(text: $ssh.address, prompt: Text(verbatim: "mac-mini.local")) { Text("Address") }
                .address()
                .keyboardType(.URL)
                .focused($onAddress)
                .accessibilityIdentifier("connection.ssh.host")
            TextField("User name", text: $ssh.user)
                .address()
                .textContentType(.username)
                .accessibilityIdentifier("connection.ssh.user")
        } header: {
            Text("Computer")
        } footer: {
            Text("An address as you would type it after ssh works too, such as \("sam@mac-mini.local").")
        }
        .onChange(of: onAddress) { _, isOn in if !isOn { ssh.takeApart() } }

        signIn
        test
        more
    }

    // MARK: Signing in

    @ViewBuilder private var signIn: some View {
        @Bindable var model = model
        @Bindable var ssh = model.ssh
        Section {
            Picker("Sign in with", selection: $ssh.signIn) {
                Text("Password").tag(SshSignIn.password)
                Text("Key").tag(SshSignIn.key)
            }
            .accessibilityIdentifier("connection.ssh.sign-in")
            switch ssh.signIn {
            case .password:
                SecretField(
                    title: ssh.hasStoredPassword && model.editing?.hasSecret == true
                        ? "Password (unchanged)" : "Password",
                    text: $model.secret, identifier: "connection.ssh.password")
            case .key:
                if let publicKey = ssh.publicKey {
                    PublicKeyRows(publicKey: publicKey, explains: ssh.madeHere)
                    Button("Use Another Key") { ssh.useAnotherKey() }
                        .accessibilityIdentifier("connection.ssh.key.other")
                } else {
                    chooseKey
                }
                if let problem = ssh.keyProblem {
                    ProblemRow(problem: problem)
                        .accessibilityIdentifier("connection.ssh.key.problem")
                }
            }
        } header: {
            Text("Sign-in")
        } footer: {
            switch ssh.signIn {
            case .password: Text("The password of that user on the computer.")
            case .key:
                if ssh.madeHere {
                    Text(
                        "Copy the line, paste it into a terminal on the computer, and press Return there. Then the key opens it."
                    )
                } else if ssh.publicKey == nil {
                    Text("A key signs in without a password. Its private half stays in this device's Keychain.")
                }
            }
        }
        .alert("This key has a passphrase", isPresented: $ssh.asksPassphrase) {
            SecureField("Passphrase", text: $passphrase)
                .accessibilityIdentifier("connection.ssh.key.passphrase")
            Button("Open Key") {
                let typed = passphrase
                passphrase = ""
                Task { await ssh.read(passphrase: typed, setup.core) }
            }
            Button("Cancel", role: .cancel) {
                passphrase = ""
                ssh.giveUpPassphrase()
            }
        } message: {
            if ssh.passphraseWasWrong {
                Text("That passphrase does not open it. Try again.")
            } else {
                Text("Type it once. Ferry keeps the opened key in the Keychain and not the passphrase.")
            }
        }
    }

    @ViewBuilder private var chooseKey: some View {
        Button {
            Task {
                await ssh.makeKey(
                    setup.core, device: setup.settings.value(.deviceName) ?? UIDevice.current.name)
            }
        } label: {
            Label("Make a New Key", systemImage: "key")
        }
        .accessibilityIdentifier("connection.ssh.key.make")
        Button {
            choosesFile = true
        } label: {
            HStack {
                Label("Choose a Key File…", systemImage: "folder")
                if ssh.isReading {
                    Spacer()
                    ProgressView()
                }
            }
        }
        .disabled(ssh.isReading)
        .accessibilityIdentifier("connection.ssh.key.file")
        .fileImporter(isPresented: $choosesFile, allowedContentTypes: [.item]) { result in
            guard case .success(let url) = result else { return }
            Task { await read(url) }
        }
        LabeledContent("Copied a key?") {
            // The system's own button: it asks nothing and reads the
            // clipboard only when it is tapped.
            PasteButton(payloadType: String.self) { texts in
                guard let text = texts.first else { return }
                Task { @MainActor in await ssh.read(text, setup.core) }
            }
            .labelStyle(.titleAndIcon)
            .buttonBorderShape(.capsule)
            .accessibilityIdentifier("connection.ssh.key.paste")
        }
    }

    private func read(_ url: URL) async {
        // No private key is larger than this; a film is.
        let text = await Task.detached { () -> String? in
            let opened = url.startAccessingSecurityScopedResource()
            defer { if opened { url.stopAccessingSecurityScopedResource() } }
            guard let file = try? FileHandle(forReadingFrom: url) else { return nil }
            defer { try? file.close() }
            guard let data = try? file.read(upToCount: 65_537), data.count <= 65_536 else { return nil }
            return String(data: data, encoding: .utf8)
        }.value
        guard let text else {
            ssh.keyProblem = Problem(
                "That file is not a key.",
                advice: "Choose the private key, often called id_ed25519 or id_rsa, in the folder .ssh.")
            return
        }
        await ssh.read(text, setup.core)
    }

    // MARK: More options

    @ViewBuilder private var more: some View {
        @Bindable var ssh = model.ssh
        Section {
            DisclosureGroup("Options", isExpanded: $showsMore) {
                LabeledContent("Port") {
                    TextField(text: $ssh.port, prompt: Text(verbatim: "22")) { Text("Port") }
                        .keyboardType(.numberPad)
                        .multilineTextAlignment(.trailing)
                        .accessibilityIdentifier("connection.ssh.port")
                }
                TextField(text: $ssh.away, prompt: Text(verbatim: "mac-mini.example.ts.net")) {
                    Text("Away address")
                }
                .address()
                .accessibilityIdentifier("connection.ssh.away")
                Picker("Begin at", selection: $ssh.start) {
                    Text("The home folder").tag(SSHForm.Start.home)
                    Text("The whole computer").tag(SSHForm.Start.computer)
                    Text("Another folder").tag(SSHForm.Start.folder)
                }
                .disabled(!model.canChangeShares)
                .accessibilityIdentifier("connection.ssh.start")
                if ssh.start == .folder {
                    TextField(text: $ssh.folder, prompt: Text(verbatim: "/srv/files")) { Text("Folder") }
                        .address()
                        .disabled(!model.canChangeShares)
                        .accessibilityIdentifier("connection.ssh.folder")
                }
                Picker("Terminal uses", selection: $ssh.terminal) {
                    Text("Automatic").tag(SshTerminal.automatic)
                    Text(verbatim: "mosh").tag(SshTerminal.mosh)
                    Text(verbatim: "tmux").tag(SshTerminal.tmux)
                    Text("A plain shell").tag(SshTerminal.plain)
                }
                .accessibilityIdentifier("connection.ssh.terminal")
            }
            .accessibilityIdentifier("connection.ssh.more")
        } footer: {
            if showsMore {
                VStack(alignment: .leading, spacing: 6) {
                    if model.sharesUse != nil {
                        Text(
                            "A sync or a vault uses this connection, so where it begins stays as it is. To begin elsewhere, add another connection."
                        )
                        .accessibilityIdentifier("connection.ssh.start.in-use")
                    }
                    Text(
                        "The away address is tried when the first does not answer: a Tailscale name works from anywhere."
                    )
                    Text(ssh.terminal.explanation)
                        .accessibilityIdentifier("connection.ssh.terminal.about")
                }
            }
        }
    }
}

/// The public half of a key: seen, copied and shared whenever it is wanted
/// (SPEC §8.12). The private half is never shown.
struct PublicKeyRows: View {
    let publicKey: String
    /// The key is new: the computer has to be told about it first.
    var explains = false
    @State private var copied: Copied?

    private enum Copied { case key, line }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Public Key")
                .font(.subheadline)
            Text(verbatim: publicKey)
                .font(.footnote.monospaced())
                .foregroundStyle(.secondary)
                .lineLimit(2)
                .truncationMode(.middle)
                .textSelection(.enabled)
                .accessibilityIdentifier("ssh.public-key")
        }
        Button {
            copy(PublicKeyLine.command(publicKey), .line)
        } label: {
            Label(
                copied == .line ? "Copied" : "Copy the Line That Adds It",
                systemImage: copied == .line ? "checkmark" : "terminal")
        }
        .fontWeight(explains ? .semibold : nil)
        .accessibilityHint(Text("Paste it into a terminal on the computer."))
        .accessibilityIdentifier("ssh.public-key.line")
        Button {
            copy(publicKey, .key)
        } label: {
            Label(
                copied == .key ? "Copied" : "Copy Public Key",
                systemImage: copied == .key ? "checkmark" : "doc.on.doc")
        }
        .accessibilityIdentifier("ssh.public-key.copy")
        ShareLink(item: publicKey) { Label("Share Public Key", systemImage: "square.and.arrow.up") }
            .accessibilityIdentifier("ssh.public-key.share")
    }

    private func copy(_ text: String, _ what: Copied) {
        UIPasteboard.general.string = text
        copied = what
        AccessibilityNotification.Announcement(String(localized: "Copied")).post()
        Task {
            try? await Task.sleep(for: .seconds(2))
            if copied == what { copied = nil }
        }
    }
}

/// Which computer is this? (SPEC §8.12.) Shown once before anything of the
/// person's is sent, and again, as a warning, when the computer shows
/// another key than the one that was accepted.
struct HostKeySheet: View {
    let question: SSHForm.Question
    /// Called with `true` to connect, `false` not to.
    let decide: (Bool) -> Void
    @Environment(\.dismiss) private var dismiss
    /// For a changed key: a tap by habit is not enough.
    @State private var compared = false

    private var changed: Bool { question.known != nil }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    VStack(alignment: .leading, spacing: 8) {
                        Label {
                            Text(
                                changed
                                    ? "This computer is not the one Ferry knows"
                                    : "Is this your computer?"
                            )
                            .font(.headline)
                            .accessibilityIdentifier("host-key.title")
                        } icon: {
                            Image(systemName: changed ? "exclamationmark.shield.fill" : "questionmark.circle.fill")
                                .foregroundStyle(changed ? .red : .blue)
                        }
                        Group {
                            if changed {
                                Text(
                                    "\(question.host) shows another fingerprint than before. That is normal when its system was installed anew, or when the address now belongs to another computer. It is also what it looks like when somebody stands between you and your computer. Ferry sent it nothing."
                                )
                            } else {
                                Text(
                                    "Every computer has a fingerprint of its own. Ferry remembers this one and connects to \(question.host) only while it is the same. Nothing of yours has been sent yet."
                                )
                            }
                        }
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(.vertical, 4)
                }
                Section {
                    if let known = question.known {
                        fingerprint(known, title: "Before", identifier: "host-key.known")
                        fingerprint(question.shown, title: "Now", identifier: "host-key.fingerprint")
                    } else {
                        fingerprint(question.shown, title: "Fingerprint", identifier: "host-key.fingerprint")
                    }
                } footer: {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("To compare, type this on the computer itself. It prints the same letters:")
                        Text(verbatim: Self.command(question.shown.kind))
                            .font(.footnote.monospaced())
                            .textSelection(.enabled)
                            .accessibilityIdentifier("host-key.command")
                    }
                }
                Section {
                    if changed {
                        Toggle("I know why it changed", isOn: $compared)
                            .accessibilityIdentifier("host-key.compared")
                        Button("Connect to It from Now On", role: .destructive) { answer(true) }
                            .disabled(!compared)
                            .accessibilityIdentifier("host-key.trust")
                        Button("Don't Connect") { answer(false) }
                            .fontWeight(.semibold)
                            .accessibilityIdentifier("host-key.decline")
                    } else {
                        Button("Connect") { answer(true) }
                            .fontWeight(.semibold)
                            .accessibilityIdentifier("host-key.trust")
                        Button("Don't Connect", role: .cancel) { answer(false) }
                            .accessibilityIdentifier("host-key.decline")
                    }
                }
            }
            .navigationTitle(changed ? "Another Fingerprint" : "Check the Computer")
            .navigationBarTitleDisplayMode(.inline)
        }
        .interactiveDismissDisabled()
    }

    private func fingerprint(_ key: HostKeyShown, title: LocalizedStringKey, identifier: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(title)
                Spacer()
                Text(verbatim: key.kind)
                    .foregroundStyle(.secondary)
            }
            .font(.subheadline)
            Text(verbatim: key.breakable)
                .font(.callout.monospaced())
                .contextMenu {
                    Button("Copy", systemImage: "doc.on.doc") { UIPasteboard.general.string = key.fingerprint }
                }
                .fixedSize(horizontal: false, vertical: true)
                // Forty-three letters in one breath help nobody.
                .accessibilityLabel(Text(verbatim: key.pieces.joined(separator: ", ")))
                .accessibilityIdentifier(identifier)
        }
        .padding(.vertical, 2)
    }

    /// What prints the fingerprint on a Mac or on Linux.
    static func command(_ kind: String) -> String {
        "ssh-keygen -lf /etc/ssh/ssh_host_\(kind.lowercased())_key.pub"
    }

    private func answer(_ accept: Bool) {
        decide(accept)
        dismiss()
    }
}

#if DEBUG
    #Preview("SSH") {
        SetupPreview { session in
            NavigationStack {
                ConnectionFormView(model: ConnectionFormModel(session: session, kind: .ssh)) { _, _ in }
            }
        }
    }

    #Preview("Changed") {
        HostKeySheet(
            question: SSHForm.Question(
                host: "mac-mini.local", shown: HostKeyShown(PreviewTerminal.newHostKey), line: "",
                known: HostKeyShown(PreviewTerminal.hostKey)), decide: { _ in })
    }
#endif

extension SshTerminal {
    /// What the choice does, in the form.
    var explanation: LocalizedStringResource {
        switch self {
        case .automatic:
            "The terminal uses the first that the computer has: mosh, tmux, a plain shell. mosh stays open when the network changes. With tmux what runs goes on while you are away, and Ferry comes back to it."
        case .mosh:
            "mosh stays open when the network changes or the device sleeps. It sends the screen, not what went before it. Without mosh on the computer the terminal uses tmux or a plain shell."
        case .tmux:
            "What runs in tmux goes on while you are away, and Ferry comes back to it. Without tmux on the computer the terminal is a plain shell."
        case .plain: "Every terminal is a new shell. What runs in it ends with the connection."
        }
    }

    /// The choice, in the connection's details.
    var name: LocalizedStringResource {
        switch self {
        case .automatic: "Automatic"
        case .mosh: "mosh"
        case .tmux: "tmux"
        case .plain: "A plain shell"
        }
    }
}
