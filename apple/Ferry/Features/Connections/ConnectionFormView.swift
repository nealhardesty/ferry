import FerryCore
import SwiftUI

/// One connection's form (SPEC §8.3, §8.4, §8.6): the settings of its kind,
/// Test, and Save. Pushed inside Add Connection, or a connection's own
/// screen for editing.
struct ConnectionFormView: View {
    @State var model: ConnectionFormModel
    /// Called once the connection is saved, with the location made on it
    /// when it is new.
    var onSaved: (ConnectionRecord, LocationRecord?) -> Void
    /// Opened because a computer shows another key than before.
    var checksComputer = false

    @FocusState private var namesShare: Bool
    @State private var finderHolder = FinderHolder()

    @MainActor
    private final class FinderHolder {
        var finder: ServerFinderModel?
    }

    private var finder: ServerFinderModel {
        if let finder = finderHolder.finder { return finder }
        let made = ServerFinderModel(discovery: model.discovery, defaults: model.defaults, kind: model.kind)
        finderHolder.finder = made
        return made
    }

    var body: some View {
        @Bindable var model = model
        Form {
            switch model.kind {
            case .smb: smb
            case .s3: s3
            case .webDav: webDav
            case .googleDrive: EmptyView()
            case .ssh:
                SSHFormSections(model: model, finder: finder) { testSection }
            }

            Section {
                TextField(text: $model.name, prompt: Text(verbatim: model.suggestedName)) {
                    Text("Name")
                }
                .accessibilityIdentifier("connection.form.name")
                if !model.isEditing, model.kind != .ssh {
                    TextField(text: $model.folder, prompt: Text("The top")) {
                        Text("Folder")
                    }
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .accessibilityIdentifier("connection.form.folder")
                }
            } header: {
                Text("In Ferry")
            } footer: {
                if !model.isEditing, model.kind != .ssh {
                    Text("The folder is where this location starts. Leave it empty for everything.")
                }
            }

            // The servers have it directly under their sign-in fields.
            if model.kind == .googleDrive { testSection }

            if let problem = model.problem {
                Section {
                    ProblemRow(problem: problem)
                        .accessibilityIdentifier("connection.form.problem")
                }
            }
        }
        .navigationTitle(model.isEditing ? Text("Edit Connection") : Text(model.kind.shortTitle))
        .navigationBarTitleDisplayMode(.inline)
        // As New Vault: a swipe never throws away what was typed.
        .interactiveDismissDisabled(model.hasTyped)
        .task {
            await model.learnSharesUse()
            if checksComputer { await model.checkComputer() }
        }
        // The server search lives as long as the form does (FoundServers).
        .onAppear { if model.kind == .smb || model.kind == .ssh, !model.isEditing { finder.appear() } }
        .onDisappear { finderHolder.finder?.stop() }
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button(model.isEditing ? "Save" : "Add") {
                    Task { await model.add() }
                }
                .disabled(!model.canAdd)
                .accessibilityIdentifier("connection.form.save")
            }
        }
        .onChange(of: model.saved) { _, saved in
            if let saved { onSaved(saved, model.location) }
        }
        .sheet(item: $model.certificateToTrust) { certificate in
            CertificateSheet(certificate: certificate) { accept in
                Task {
                    if accept { await model.trustCertificate() } else { model.declineCertificate() }
                }
            }
        }
        .sheet(item: Bindable(model.ssh).question) { question in
            HostKeySheet(question: question) { accept in
                Task { if accept { await model.trustComputer(question) } else { model.declineComputer() } }
            }
        }
        .confirmationDialog(
            "This password would travel unencrypted", isPresented: $model.asksAboutPlainHTTP, titleVisibility: .visible
        ) {
            Button("Save Anyway", role: .destructive) {
                Task { await model.acceptPlainHTTP() }
            }
            .accessibilityIdentifier("connection.form.http.accept")
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(
                "The address starts with http://, so anyone on the network between here and the server can read the name and password. Use https:// if the server offers it."
            )
        }
    }

    // MARK: SMB

    @ViewBuilder private var smb: some View {
        @Bindable var model = model
        if !model.isEditing {
            Section {
                FoundServers(model: finder, prefix: "connection.smb") { server in
                    model.use(server)
                }
            } footer: {
                FoundServersFooter(model: finder)
            }
        }
        Section {
            TextField(text: $model.host, prompt: Text(verbatim: "nas.local")) { Text("Address") }
                .address()
                .accessibilityIdentifier("connection.smb.host")
            TextField(text: $model.awayHost, prompt: Text(verbatim: "nas.example.ts.net")) { Text("Away address") }
                .address()
                .accessibilityIdentifier("connection.smb.away")
            LabeledContent("Port") {
                TextField(text: $model.port, prompt: Text(verbatim: "445")) { Text("Port") }
                    .keyboardType(.numberPad)
                    .multilineTextAlignment(.trailing)
                    .accessibilityIdentifier("connection.smb.port")
            }
        } header: {
            Text("Server")
        } footer: {
            Text(
                "The away address is tried when the first does not answer: a Tailscale name works from anywhere. Ferry speaks SMB 2 and 3."
            )
        }
        Section("Sign-in") {
            Picker("Sign in as", selection: $model.signIn) {
                Text("A named account").tag(SmbSignIn.account)
                Text("Guest").tag(SmbSignIn.guest)
                Text("Nobody (anonymous)").tag(SmbSignIn.anonymous)
            }
            .accessibilityIdentifier("connection.smb.sign-in")
            if model.signIn == .account {
                TextField("User name", text: $model.user)
                    .address()
                    .textContentType(.username)
                    .accessibilityIdentifier("connection.smb.user")
                SecretField(
                    title: model.editing?.hasSecret == true ? "Password (unchanged)" : "Password", text: $model.secret,
                    identifier: "connection.smb.password")
                TextField(text: $model.domain, prompt: Text("None")) { Text("Domain") }
                    .address()
                    .accessibilityIdentifier("connection.smb.domain")
            }
        }
        // Directly under the sign-in, where it is looked for (the owner's,
        // 2026-12-28). What it finds, the shares, is the section below.
        testSection
        shares
    }

    /// All Shares or One Share (SPEC §8.11), and for one, which.
    @ViewBuilder private var shares: some View {
        @Bindable var model = model
        Section {
            Picker("Shares", selection: $model.sharesChoice) {
                Text("All Shares").tag(ConnectionFormModel.SharesChoice.all)
                Text("One Share").tag(ConnectionFormModel.SharesChoice.one)
            }
            .disabled(!model.canChangeShares)
            .accessibilityIdentifier("connection.smb.shares")
            if model.sharesChoice == .one {
                TextField(text: $model.share, prompt: Text("Its name on the server")) { Text("Share") }
                    .address()
                    .focused($namesShare)
                    .disabled(!model.canChangeShares)
                    .foregroundStyle(model.canChangeShares ? .primary : .secondary)
                    .accessibilityIdentifier("connection.smb.share")
                if model.canChangeShares {
                    ForEach(model.shares, id: \.name) { offered($0) }
                }
            }
        } header: {
            Text("Shares")
        } footer: {
            if let use = model.sharesUse {
                Text(use.words)
                    .accessibilityIdentifier("connection.smb.shares.in-use")
            } else if model.sharesChoice == .all {
                Text("Every share you can open on this server appears as a folder.")
            } else {
                Text("Use this for a single share, or when the server does not list its shares.")
            }
        }
    }

    /// A share the server offered in the last test.
    private func offered(_ share: ShareInfo) -> some View {
        Button {
            Task { await model.choose(share: share) }
        } label: {
            HStack {
                VStack(alignment: .leading) {
                    Text(verbatim: share.name)
                    if !share.comment.isEmpty {
                        Text(verbatim: share.comment)
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }
                }
                Spacer()
                if share.name.lowercased() == model.share.lowercased() {
                    Image(systemName: "checkmark")
                        .accessibilityLabel(Text("Chosen"))
                }
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("connection.smb.share.\(share.name)")
    }

    // MARK: S3

    @ViewBuilder private var s3: some View {
        @Bindable var model = model
        Section {
            TextField(text: $model.endpoint, prompt: Text("Amazon S3")) { Text("Endpoint") }
                .address()
                .keyboardType(.URL)
                .accessibilityIdentifier("connection.s3.endpoint")
            TextField(text: $model.region, prompt: Text(verbatim: "us-east-1")) { Text("Region") }
                .address()
                .accessibilityIdentifier("connection.s3.region")
            Toggle("Bucket name in the host name", isOn: $model.virtualHostStyle)
                .accessibilityIdentifier("connection.s3.virtual-host")
        } header: {
            Text("Service")
        } footer: {
            Text(
                "Leave the endpoint empty for Amazon. For Backblaze B2, Cloudflare R2, Wasabi or MinIO, enter the address the service gives you. Most services want the bucket in the path, which is the default."
            )
        }
        Section("Bucket") {
            TextField("Bucket", text: $model.bucket)
                .address()
                .accessibilityIdentifier("connection.s3.bucket")
            TextField(text: $model.prefix, prompt: Text("None")) { Text("Prefix") }
                .address()
                .accessibilityIdentifier("connection.s3.prefix")
        }
        Section {
            TextField("Access key ID", text: $model.accessKey)
                .address()
                .fontDesign(.monospaced)
                .accessibilityIdentifier("connection.s3.access-key")
            SecretField(
                title: model.editing?.hasSecret == true ? "Secret access key (unchanged)" : "Secret access key",
                text: $model.secret, identifier: "connection.s3.secret")
        } header: {
            Text("Key")
        } footer: {
            Text("A key that can only reach this one bucket is safest.")
        }
        testSection
    }

    // MARK: WebDAV

    @ViewBuilder private var webDav: some View {
        @Bindable var model = model
        Section {
            TextField(
                text: $model.url, prompt: Text(verbatim: "https://cloud.example/remote.php/dav/files/me")
            ) { Text("Address") }
            .address()
            .keyboardType(.URL)
            .accessibilityIdentifier("connection.webdav.url")
        } header: {
            Text("Server")
        } footer: {
            Text(
                "The address of the folder that becomes this location. For Nextcloud it ends in /remote.php/dav/files/ and your user name."
            )
        }
        Section {
            TextField(text: $model.user, prompt: Text("None")) { Text("User name") }
                .address()
                .textContentType(.username)
                .accessibilityIdentifier("connection.webdav.user")
            SecretField(
                title: model.editing?.hasSecret == true ? "Password (unchanged)" : "Password", text: $model.secret,
                identifier: "connection.webdav.password")
            if model.sendsPasswordInTheClear {
                Label {
                    Text("This address is not encrypted: the password would be readable on the network.")
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(.orange)
                }
                .font(.subheadline)
                .accessibilityIdentifier("connection.webdav.http-warning")
            }
        } header: {
            Text("Sign-in")
        } footer: {
            Text("With Nextcloud, use an app password made under Settings, Security.")
        }
        testSection
        if let pinned = model.pinnedCertificate {
            Section {
                LabeledContent("Trusted certificate") {
                    Text(verbatim: String(pinned.prefix(16)).uppercased() + "…")
                        .font(.footnote.monospaced())
                }
                .accessibilityIdentifier("connection.webdav.pinned")
                Button("Remove Saved Certificate", role: .destructive) { model.forgetCertificate() }
            } footer: {
                Text("Ferry connects to this server only while it presents exactly this certificate.")
            }
        }
    }

    // MARK: Test

    private var testSection: some View {
        Section {
            if model.isTesting {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Testing…")
                    Spacer()
                    Button("Stop") { model.cancelTest() }
                        .accessibilityIdentifier("connection.form.test.stop")
                }
            } else {
                Button {
                    Task { await model.runTest() }
                } label: {
                    Label("Test Connection", systemImage: "bolt.horizontal")
                }
                .disabled(!model.canTest)
                .accessibilityIdentifier("connection.form.test")
            }
            if let report = model.report {
                ConnectionReportView(report: report)
                if model.offersOneShare {
                    Button("Choose One Share") {
                        model.chooseOneShare()
                        namesShare = true
                    }
                    .accessibilityIdentifier("connection.choose-one-share")
                }
            }
            if model.canSaveForLater {
                Button(model.hasTerminalOnly ? "Add It for the Terminal" : "Save It Anyway, for Later") {
                    Task { await model.save(forLater: true) }
                }
                .accessibilityIdentifier("connection.form.save-later")
            }
        } footer: {
            if let missing = model.missing {
                Text(missing)
                    .accessibilityIdentifier("connection.form.missing")
            } else if model.needsShare {
                if model.report?.ok == true {
                    Text("Choose a share below to finish.")
                } else {
                    Text("Type the share's name below, or test to see the shares the server offers.")
                }
            } else if !model.isEditing, !model.testedAndUnchanged, !model.hasTerminalOnly {
                Text("A connection is added once its test passes.")
            }
        }
    }
}

extension View {
    /// A field for something typed exactly: an address, a name, a key.
    func address() -> some View {
        autocorrectionDisabled().textInputAutocapitalization(.never)
    }
}

#if DEBUG
    #Preview("SMB") {
        SetupPreview { session in
            NavigationStack {
                ConnectionFormView(model: ConnectionFormModel(session: session, kind: .smb)) { _, _ in }
            }
        }
    }
#endif

#if DEBUG
    #Preview("WebDAV") {
        SetupPreview { session in
            NavigationStack {
                ConnectionFormView(model: ConnectionFormModel(session: session, kind: .webDav)) { _, _ in }
            }
        }
    }
#endif
