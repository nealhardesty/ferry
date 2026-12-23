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

    @State private var looksForServers = false

    var body: some View {
        @Bindable var model = model
        Form {
            switch model.kind {
            case .smb: smb
            case .s3: s3
            case .webDav: webDav
            case .googleDrive: EmptyView()
            }

            Section {
                TextField(text: $model.name, prompt: Text(verbatim: model.suggestedName)) {
                    Text("Name")
                }
                .accessibilityIdentifier("connection.form.name")
                if !model.isEditing {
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
                if !model.isEditing {
                    Text("The folder is where this location starts. Leave it empty for everything.")
                }
            }

            testSection

            if let problem = model.problem {
                Section {
                    ProblemRow(problem: problem)
                        .accessibilityIdentifier("connection.form.problem")
                }
            }
        }
        .navigationTitle(model.isEditing ? Text("Edit Connection") : Text(model.kind.shortTitle))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button(model.isEditing ? "Save" : "Add") {
                    Task { await model.save() }
                }
                .disabled(!model.canSave)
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
                if looksForServers {
                    DiscoveredServers(discovery: model.discovery) { server in
                        model.use(server)
                    }
                } else {
                    Button {
                        looksForServers = true
                    } label: {
                        Label("Look for Servers on This Network", systemImage: "dot.radiowaves.left.and.right")
                    }
                    .accessibilityIdentifier("connection.smb.discover")
                }
            } footer: {
                if !looksForServers {
                    Text("Ferry asks to use the local network, to find file servers that announce themselves.")
                }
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
        Section {
            TextField(text: $model.share, prompt: Text("Chosen after testing")) { Text("Share") }
                .address()
                .accessibilityIdentifier("connection.smb.share")
            if !model.shares.isEmpty {
                ForEach(model.shares, id: \.name) { share in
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
                            if share.name == model.share {
                                Image(systemName: "checkmark")
                                    .accessibilityLabel(Text("Chosen"))
                            }
                        }
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("connection.smb.share.\(share.name)")
                }
            }
        } header: {
            Text("Share")
        } footer: {
            Text("Leave it empty and test: Ferry lists the shares the server offers.")
        }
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
        if let pinned = model.pinnedCertificate {
            Section {
                LabeledContent("Trusted certificate") {
                    Text(verbatim: String(pinned.prefix(16)).uppercased() + "…")
                        .font(.footnote.monospaced())
                }
                .accessibilityIdentifier("connection.webdav.pinned")
                Button("Forget This Certificate", role: .destructive) { model.forgetCertificate() }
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
            }
            if model.canSaveForLater {
                Button("Save It Anyway, for Later") {
                    Task { await model.save(forLater: true) }
                }
                .accessibilityIdentifier("connection.form.save-later")
            }
        } footer: {
            if let missing = model.missing {
                Text(missing)
                    .accessibilityIdentifier("connection.form.missing")
            } else if model.report?.ok == true, model.needsShare {
                Text("Choose a share above to finish.")
            } else if !model.isEditing, !model.testedAndUnchanged {
                Text("A connection is added once its test passes.")
            }
        }
    }
}

extension View {
    /// A field for something typed exactly: an address, a name, a key.
    fileprivate func address() -> some View {
        autocorrectionDisabled().textInputAutocapitalization(.never)
    }
}

/// The servers found on the network, as rows that fill the form.
private struct DiscoveredServers: View {
    let discovery: any ServerDiscovering
    let choose: (DiscoveredServer) -> Void
    @State private var servers: [DiscoveredServer] = []

    var body: some View {
        Group {
            if servers.isEmpty {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Looking for servers…")
                        .foregroundStyle(.secondary)
                }
            } else {
                ForEach(servers) { server in
                    Button {
                        choose(server)
                    } label: {
                        HStack {
                            Label {
                                Text(verbatim: server.name)
                            } icon: {
                                Image(systemName: "server.rack")
                            }
                            Spacer()
                            Text(verbatim: server.host)
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("connection.smb.found.\(server.name)")
                }
            }
        }
        .task {
            for await found in discovery.servers() {
                servers = found
            }
        }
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
