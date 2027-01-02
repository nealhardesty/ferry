import FerryCore
import SwiftUI

/// One connection (SPEC §16.2, "Connection detail"): its addresses and
/// sign-in, its state as it changes, Test, the shares on the server, the
/// locations on it, Edit and Remove.
struct ConnectionDetailView: View {
    @Environment(SetupSession.self) private var setup
    @Environment(AppModel.self) private var app: AppModel?
    @Environment(\.dismiss) private var dismiss
    let connectionId: Int64

    @State private var report: ConnectionReport?
    @State private var isTesting = false
    @State private var shares: [ShareInfo]?
    @State private var problem: Problem?
    @State private var edits = false
    /// The form opens with One Share chosen.
    @State private var editsToOneShare = false
    /// Why a computer over SSH gives no files, or not as before.
    @State private var filesError: FerryError?

    private var record: ConnectionRecord? { setup.connection(connectionId) }
    private var locations: [LocationRecord] { setup.locations.filter { $0.connectionId == connectionId } }

    var body: some View {
        Group {
            if let record {
                content(record)
            } else {
                ContentUnavailableView("This connection is no longer in Ferry", systemImage: "bolt.horizontal")
            }
        }
        .navigationTitle(Text(verbatim: record?.name ?? ""))
        .navigationBarTitleDisplayMode(.inline)
        .removeInToolbar(.connection(connectionId), title: "Remove Connection…") { dismiss() }
        .problemAlert($problem)
        .task(id: connectionId) { await lookForFiles() }
    }

    private func content(_ record: ConnectionRecord) -> some View {
        Form {
            Section {
                HStack(spacing: 12) {
                    SymbolBadge(symbol: record.kind.symbol, tint: .indigo, size: 40)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(record.kind.title)
                            .font(.headline)
                        ConnectionStateLabel(state: record.state, connection: record)
                            .accessibilityIdentifier("connection.detail.state")
                    }
                }
                // It can need signing in without Test ever being pressed:
                // the way to do it is beside the words (SPEC §8.10).
                if record.state == .needsSignIn, record.accountId == nil {
                    Button(record.needsFingerprint ? "Compare Fingerprints…" : "Sign In…") { edits = true }
                        .accessibilityIdentifier("connection.detail.sign-in")
                }
                if let last = record.lastSuccessMs {
                    LabeledContent("Last answered") {
                        Text(
                            Date(timeIntervalSince1970: TimeInterval(last) / 1000),
                            format: .relative(presentation: .named))
                    }
                }
                if !record.backendBuilt {
                    Label("This build of Ferry cannot open this kind of connection yet.", systemImage: "clock.badge")
                        .font(.subheadline)
                }
            }

            TailscaleSection(use: TailnetUse(record.settings), up: Tailnet.isUp(app?.environment))

            Section("Settings") {
                switch record.settings {
                case .smb(let smb):
                    LabeledContent(smb.awayHost == nil ? "Address" : "Home address") { Text(verbatim: smb.host) }
                    if let away = smb.awayHost { LabeledContent("Away address") { Text(verbatim: away) } }
                    if smb.port != 445 { LabeledContent("Port") { Text(verbatim: String(smb.port)) } }
                    if smbMode(settings: smb) == .allShares {
                        LabeledContent("Shares") { Text("All Shares") }
                            .accessibilityIdentifier("connection.detail.all-shares")
                    } else {
                        LabeledContent("Share") { Text(verbatim: smb.share) }
                    }
                    LabeledContent("Signs in as") {
                        switch smb.signIn {
                        case .account: Text(verbatim: smb.user ?? "")
                        case .guest: Text("Guest")
                        case .anonymous: Text("Nobody (anonymous)")
                        }
                    }
                case .s3(let s3):
                    LabeledContent("Endpoint") { Text(verbatim: s3.endpoint ?? "Amazon S3") }
                    if let region = s3.region { LabeledContent("Region") { Text(verbatim: region) } }
                    LabeledContent("Bucket") { Text(verbatim: s3.bucket) }
                    if let prefix = s3.prefix { LabeledContent("Prefix") { Text(verbatim: prefix) } }
                    LabeledContent("Access key ID") {
                        Text(verbatim: s3.accessKeyId).font(.footnote.monospaced())
                    }
                case .webDav(let dav):
                    LabeledContent("Address") { Text(verbatim: dav.url) }
                    if let user = dav.user { LabeledContent("Signs in as") { Text(verbatim: user) } }
                    if dav.pinnedCertificate != nil {
                        LabeledContent("Certificate") { Text("Pinned") }
                    }
                case .googleDrive(let drive):
                    LabeledContent("Folder") {
                        Text(drive.rootFolderId == nil ? "My Drive" : "A folder in the Drive")
                    }
                case .ssh(let ssh):
                    SSHDetailRows(
                        connectionId: connectionId, ssh: ssh, hasSecret: record.hasSecret, filesError: filesError
                    ) {
                        filesError = nil
                        report = nil
                    }
                }
                if record.kind != .googleDrive, record.kind != .ssh {
                    LabeledContent(record.kind == .s3 ? "Secret key" : "Password") {
                        Text(record.hasSecret ? "In the Keychain" : "None")
                    }
                }
                Button("Edit…") { edits = true }
                    .accessibilityIdentifier("connection.detail.edit")
            }

            if case .ssh(let ssh) = record.settings, ssh.signIn == .key, let publicKey = ssh.publicKey {
                Section {
                    PublicKeyRows(publicKey: publicKey)
                } header: {
                    Text("Key")
                } footer: {
                    Text("The public half is no secret. The private half stays in this device's Keychain.")
                }
            }

            if record.kind == .googleDrive {
                DriveAccountSection(session: setup, accountId: record.accountId)
            }

            Section {
                Button {
                    Task { await test() }
                } label: {
                    HStack {
                        Label("Test Connection", systemImage: "bolt.horizontal")
                        if isTesting {
                            Spacer()
                            ProgressView()
                        }
                    }
                }
                .disabled(isTesting)
                .accessibilityIdentifier("connection.detail.test")
                if let report {
                    ConnectionReportView(report: report)
                    if report.failure?.wantsOneShare == true {
                        Button("Choose One Share") {
                            editsToOneShare = true
                            edits = true
                        }
                        .accessibilityIdentifier("connection.choose-one-share")
                    }
                }
            }

            if record.kind == .smb {
                Section("Shares on the server") {
                    if let shares {
                        if shares.isEmpty {
                            Text("The server offers none to this account.")
                                .foregroundStyle(.secondary)
                        }
                        ForEach(shares, id: \.name) { share in
                            LabeledContent {
                                Text(verbatim: share.comment)
                            } label: {
                                Text(verbatim: share.name)
                            }
                        }
                    } else {
                        Button("List the Shares") {
                            Task { await listShares() }
                        }
                        .accessibilityIdentifier("connection.detail.shares")
                    }
                }
            }

            Section {
                if locations.isEmpty {
                    Text("No location is on this connection.")
                        .foregroundStyle(.secondary)
                }
                ForEach(locations, id: \.id) { location in
                    NavigationLink(value: SettingsRoute.location(location.id)) {
                        Label {
                            Text(verbatim: location.name)
                        } icon: {
                            Image(systemName: location.symbol(connection: record))
                        }
                    }
                }
            } header: {
                Text("Locations on it")
            }

            Section {
                RemoveFromFerryButton(subject: .connection(connectionId), title: "Remove Connection…") { dismiss() }
            } footer: {
                if locations.isEmpty {
                    Text(
                        "Removing a connection deletes its password from the Keychain. Nothing on the server is touched."
                    )
                } else {
                    Text(
                        "Removing it also removes ^[\(locations.count) location](inflect: true) on it from Ferry, and deletes its password from the Keychain. Nothing on the server is touched."
                    )
                    .accessibilityIdentifier("connection.detail.in-use")
                }
            }
        }
        .sheet(isPresented: $edits, onDismiss: { editsToOneShare = false }) {
            ConnectionEditSheet(
                connectionId: connectionId, oneShare: editsToOneShare,
                checksComputer: setup.connection(connectionId)?.needsFingerprint == true)
        }
    }

    /// Asks a computer over SSH for the way to its files. Whatever else
    /// fails is the connection's state, and Test's to say.
    private func lookForFiles() async {
        guard let record, record.kind == .ssh, record.state != .needsSignIn else { return }
        do {
            _ = try await setup.core.sshFiles(connectionId: connectionId)
            filesError = nil
            await setup.refresh()
        } catch {
            keep(FerryError.from(error))
        }
    }

    private func keep(_ failure: FerryError?) {
        let code = failure?.code
        filesError = code == SshCode.noFiles || SshCode.isOtherWay(code) ? failure : nil
    }

    private func test() async {
        isTesting = true
        defer { isTesting = false }
        do {
            let run = try await setup.core.testConnection(id: connectionId)
            report = try await run.wait()
            keep(report?.failure)
            await setup.refresh()
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    private func listShares() async {
        do {
            shares = try await setup.core.connectionShares(id: connectionId)
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }
}

/// The settings of a computer over SSH, in the detail's list.
private struct SSHDetailRows: View {
    let connectionId: Int64
    let ssh: SshSettings
    let hasSecret: Bool
    let filesError: FerryError?
    /// The other way to the files was taken.
    let otherWayTaken: @MainActor () -> Void

    var body: some View {
        LabeledContent(ssh.awayHost == nil ? "Address" : "Home address") { Text(verbatim: ssh.host) }
        if let away = ssh.awayHost { LabeledContent("Away address") { Text(verbatim: away) } }
        if ssh.port != 22 { LabeledContent("Port") { Text(verbatim: String(ssh.port)) } }
        LabeledContent("User name") { Text(verbatim: ssh.user) }
        switch ssh.signIn {
        case .password: LabeledContent("Password") { Text(hasSecret ? "In the Keychain" : "None") }
        case .key: LabeledContent("Private key") { Text(hasSecret ? "In the Keychain" : "None") }
        }
        LabeledContent("Begins at") {
            switch ssh.folder ?? "" {
            case "": Text("The home folder")
            case "/": Text("The whole computer")
            case let folder: Text(verbatim: folder)
            }
        }
        if let filesError {
            VStack(alignment: .leading, spacing: 4) {
                Text("Files")
                Text(filesError.headline).font(.subheadline)
                Text(filesError.advice).font(.footnote).foregroundStyle(.secondary)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("connection.detail.files")
            if SshCode.isOtherWay(filesError.code) {
                OtherWayButton(connectionId: connectionId, done: otherWayTaken)
            }
        } else if let files = ssh.files {
            LabeledContent("Files") { Text(files.name) }
                .accessibilityIdentifier("connection.detail.files")
        }
        LabeledContent("Terminal") { Text(ssh.terminal.name) }
        if let line = ssh.hostKey, let shown = HostKeyShown(line: line) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Fingerprint")
                Text(verbatim: shown.breakable)
                    .font(.footnote.monospaced())
                    .foregroundStyle(.secondary)
                    .contextMenu {
                        Button("Copy", systemImage: "doc.on.doc") { UIPasteboard.general.string = shown.fingerprint }
                    }
                    .accessibilityLabel(Text(verbatim: shown.pieces.joined(separator: ", ")))
            }
            .accessibilityIdentifier("connection.detail.fingerprint")
        }
    }
}

#if DEBUG
    #Preview {
        SetupPreview { _ in
            NavigationStack { ConnectionDetailView(connectionId: 1) }
        }
    }
#endif

/// What a connection has to do with Tailscale (SPEC §8.8): shown only for
/// one that uses it, with "Tailscale is off" in those words and the way to
/// turn it on.
struct TailscaleSection: View {
    let use: TailnetUse
    /// Whether Tailscale is connected; `nil` when nobody has looked yet.
    let up: Bool?

    var body: some View {
        if use != .none {
            Section {
                LabeledContent("Tailscale") {
                    switch up {
                    case true?: Text("Connected")
                    case false?: Text("Off")
                    case nil: Text("Unknown")
                    }
                }
                .accessibilityIdentifier("connection.tailscale")
                if up == false { OpenTailscaleButton() }
            } footer: {
                Text(Self.words(use, up: up)).accessibilityIdentifier("connection.tailscale.words")
            }
        }
    }

    nonisolated static func words(_ use: TailnetUse, up: Bool?) -> String {
        switch (use, up) {
        case (.only, false?):
            String(
                localized:
                    "Tailscale is off. This server is reached only through Tailscale, so nothing of it can be opened or synced until Tailscale is connected."
            )
        case (.only, _):
            String(localized: "This server is reached through Tailscale, from any network.")
        case (.away, false?):
            String(
                localized:
                    "Tailscale is off. The home address still works on your own network; away from it, this server cannot be reached until Tailscale is connected."
            )
        default:
            String(
                localized:
                    "The home address is tried first. When it does not answer, Ferry uses the away address, over Tailscale."
            )
        }
    }
}
