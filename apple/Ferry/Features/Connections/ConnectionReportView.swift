import FerryCore
import SwiftUI

/// What a connection test found, as the core reports it (SPEC §16.2): one
/// sentence, then each finding with a mark that is a symbol and a word.
struct ConnectionReportView: View {
    let report: ConnectionReport

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Image(systemName: symbol)
                    .foregroundStyle(tint)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.body.weight(.semibold))
                    // The title says it all; the core's sentence for it
                    // speaks of a build that lacks something.
                    if !isTerminalOnly {
                        Text(verbatim: report.summary)
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("connection.report.summary")

            if let failure = report.failure {
                Text(advice(for: failure))
                    .font(.subheadline)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("connection.report.advice")
            }

            DisclosureGroup {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(Array(report.lines.enumerated()), id: \.offset) { _, line in
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Image(systemName: line.ok ? "checkmark" : "xmark")
                                .font(.footnote.weight(.bold))
                                .foregroundStyle(line.ok ? .green : .red)
                                .accessibilityLabel(line.ok ? Text("Passed") : Text("Failed"))
                            Text(verbatim: line.label)
                                .font(.footnote.weight(.semibold))
                            Text(verbatim: line.value)
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .accessibilityElement(children: .combine)
                    }
                    if let failure = report.failure {
                        ForEach(failure.detailLines, id: \.self) { line in
                            Text(verbatim: line)
                                .font(.footnote.monospaced())
                                .foregroundStyle(.secondary)
                                .textSelection(.enabled)
                        }
                    }
                    Text(
                        "Took \(Duration.milliseconds(Int64(report.millis)).formatted(.units(allowed: [.seconds, .milliseconds], width: .abbreviated)))"
                    )
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 4)
            } label: {
                Text("Details")
                    .font(.footnote)
            }
        }
        .padding(.vertical, 2)
        .accessibilityIdentifier(report.ok ? "connection.report.ok" : "connection.report.failed")
    }

    private var title: LocalizedStringResource {
        if report.ok { return "It works" }
        if let failure = report.failure, failure.detail().code.hasPrefix("store.ssh.") { return failure.headline }
        if report.failure?.wantsOneShare == true { return "The server does not list its shares" }
        switch report.state {
        case .needsSignIn: return "The sign-in was not accepted"
        case .unreachable: return "The server is not answering"
        case .ok, .unknown: return "It did not work"
        }
    }

    private var isTerminalOnly: Bool { report.failure?.detail().code == SshCode.noFiles }

    private var symbol: String {
        if isTerminalOnly { return "terminal" }
        return report.ok ? "checkmark.circle.fill" : report.state.symbol
    }

    private var tint: Color {
        report.ok ? .green : report.state.tint
    }

    private func advice(for failure: FerryError) -> LocalizedStringResource {
        if failure.wantsOneShare { return failure.advice }
        if failure.isNotBuilt { return "This kind of connection is not available yet." }
        // What a computer over SSH refuses for has words of its own.
        if failure.detail().code.hasPrefix("store.ssh.") { return failure.advice }
        switch failure.kind() {
        case .auth: return "Check the name and the password or key, then test again."
        case .unreachable:
            return "Check the address, and that this device is on the same network or tailnet as the server."
        case .permission:
            if (failure.detail().message ?? "").contains("certificate") {
                return
                    "The server's certificate is not the one Ferry trusts for it. If the server's certificate was renewed, remove the saved one and test again."
            }
            return "The server refused this account. Check what the account may reach."
        default: return failure.advice
        }
    }
}

/// A server's own certificate, shown before it is trusted (SPEC §8.7): who
/// it says it is, and the fingerprint to compare.
struct CertificateSheet: View {
    let certificate: PresentedCertificate
    /// Called with `true` for Trust, `false` for Don't Trust.
    let decide: (Bool) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    VStack(alignment: .leading, spacing: 8) {
                        Label {
                            Text("This server vouches for itself")
                                .font(.headline)
                        } icon: {
                            Image(systemName: "exclamationmark.shield.fill")
                                .foregroundStyle(.orange)
                        }
                        Text(
                            "No certificate authority has signed the certificate of \(certificate.host). That is normal for a server at home. It is also what an impostor on the network would look like."
                        )
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(.vertical, 4)
                }
                Section {
                    LabeledContent("Issued to") { Text(verbatim: certificate.subject) }
                    VStack(alignment: .leading, spacing: 6) {
                        Text("SHA-256 fingerprint")
                        VStack(alignment: .leading, spacing: 2) {
                            ForEach(certificate.fingerprintLines, id: \.self) { line in
                                Text(verbatim: line)
                            }
                        }
                        .font(.footnote.monospaced())
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                        .accessibilityIdentifier("certificate.fingerprint")
                    }
                } footer: {
                    Text(
                        "Compare the fingerprint with the one the server itself shows. If they match, trust it: Ferry will then connect only while the server presents exactly this certificate."
                    )
                }
                Section {
                    Button("Trust This Certificate") {
                        decide(true)
                        dismiss()
                    }
                    .accessibilityIdentifier("certificate.trust")
                    Button("Don't Trust", role: .cancel) {
                        decide(false)
                        dismiss()
                    }
                    .accessibilityIdentifier("certificate.decline")
                }
            }
            .navigationTitle("Check the Certificate")
            .navigationBarTitleDisplayMode(.inline)
        }
        .interactiveDismissDisabled()
    }
}

#if DEBUG
    #Preview("Report") {
        Form {
            ConnectionReportView(
                report: PreviewCore.examine(
                    ConnectionDraft(
                        name: "NAS",
                        settings: .smb(
                            smb: SmbSettings(
                                host: "nas.local", awayHost: nil, port: 445, share: "home", user: "sam", domain: nil,
                                signIn: .account)), secret: "x", accountId: nil)))
            ConnectionReportView(
                report: PreviewCore.examine(
                    ConnectionDraft(
                        name: "NAS",
                        settings: .smb(
                            smb: SmbSettings(
                                host: "nas.local", awayHost: nil, port: 445, share: "home", user: "sam", domain: nil,
                                signIn: .account)), secret: PreviewSetup.refusedPassword, accountId: nil)))
        }
    }
#endif

#if DEBUG
    #Preview("Certificate") {
        CertificateSheet(
            certificate: PresentedCertificate(
                host: "home.example", fingerprint: PreviewSetup.selfSignedFingerprint,
                fingerprintShown:
                    "5F:2A:9C:04:D1:B8:7E:63:A0:C4:F1:9D:27:B6:E8:35:1C:9A:40:FD:6E:2B:73:81:D0:5C:4A:9F:E1:B3:D7:26",
                subject: "home.example"), decide: { _ in })
    }
#endif
