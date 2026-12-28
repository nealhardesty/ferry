import FerryCore
import SwiftUI

extension ConnectionKind {
    var title: LocalizedStringResource {
        switch self {
        case .smb: "Windows or NAS Share (SMB)"
        case .s3: "S3 Bucket"
        case .googleDrive: "Google Drive"
        case .webDav: "WebDAV or Nextcloud"
        }
    }

    /// One line under the title in the kind picker.
    var blurb: LocalizedStringResource {
        switch self {
        case .smb: "A Mac, a Windows PC or a NAS on your network or tailnet."
        case .s3: "Amazon S3, Backblaze B2, Cloudflare R2, Wasabi, MinIO."
        case .googleDrive: "Your Google Drive, signed in with your own client ID."
        case .webDav: "Nextcloud, ownCloud, or any WebDAV server."
        }
    }

    var shortTitle: LocalizedStringResource {
        switch self {
        case .smb: "SMB"
        case .s3: "S3"
        case .googleDrive: "Google Drive"
        case .webDav: "WebDAV"
        }
    }

    var symbol: String {
        switch self {
        case .smb: "server.rack"
        case .s3: "shippingbox"
        case .googleDrive: "triangle"
        case .webDav: "globe"
        }
    }
}

extension ConnectionState {
    /// What is known about reaching a connection. Unreachable is waiting,
    /// not failed (SPEC §16.3).
    var title: LocalizedStringResource {
        switch self {
        case .unknown: "Not checked yet"
        case .ok: "Connected"
        case .unreachable: "Can't reach it"
        case .needsSignIn: "Needs sign-in"
        }
    }

    var symbol: String {
        switch self {
        case .unknown: "circle.dotted"
        case .ok: "checkmark.circle.fill"
        case .unreachable: "wifi.slash"
        case .needsSignIn: "person.crop.circle.badge.exclamationmark"
        }
    }

    var tint: Color {
        switch self {
        case .unknown: .secondary
        case .ok: .green
        case .unreachable: .orange
        case .needsSignIn: .red
        }
    }
}

/// A connection's state as a symbol and words: never colour alone
/// (SPEC §22.7).
struct ConnectionStateLabel: View {
    let state: ConnectionState
    /// The whole record, when there is one: how long ago it answered, and
    /// why it does not (SPEC §8.10).
    var connection: ConnectionRecord?

    /// What is said: "Connected · 5 minutes ago", "Tailscale is off".
    static func words(_ state: ConnectionState, code: String?, lastSuccessMs: Int64?, now: Date = .now) -> String {
        if state == .unreachable, code == "store.unreachable.tailscale_off" {
            return String(localized: "Tailscale is off")
        }
        let title = String(localized: state.title)
        guard state == .ok, let lastSuccessMs else { return title }
        let then = Date(timeIntervalSince1970: TimeInterval(lastSuccessMs) / 1000)
        // The time may be five minutes behind: nothing finer is said.
        guard now.timeIntervalSince(then) >= 60 else { return title }
        return title + " · " + then.formatted(.relative(presentation: .named))
    }

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: state.symbol)
                .foregroundStyle(state.tint)
                .accessibilityHidden(true)
            Text(
                verbatim: Self.words(
                    state, code: connection?.stateCode, lastSuccessMs: connection?.lastSuccessMs))
        }
        .font(.subheadline)
        .foregroundStyle(.secondary)
        .accessibilityElement(children: .combine)
    }
}

extension LocationRecord {
    /// A device folder that is in iCloud Drive: Ferry's own folder there,
    /// or one picked in it. To the core it is a device folder (SPEC §8.2).
    var isInICloud: Bool { kind == .device && ICloudNames.isICloud(path: path) }

    /// The symbol of a folder on the device: iCloud's when it is there,
    /// a folder when it was picked, the device for Ferry's own storage.
    var deviceSymbol: String {
        if isInICloud { return "icloud" }
        return hasBookmark ? "folder" : "iphone"
    }

    /// The symbol for a location in a list.
    func symbol(connection: ConnectionRecord?) -> String {
        switch kind {
        case .device: deviceSymbol
        case .iCloud: "icloud"
        case .remote: connection?.kind.symbol ?? "externaldrive.connected.to.line.below"
        case .vault: "lock.shield"
        }
    }
}

extension ConnectionRecord {
    /// The server or bucket in a few words: `nas.local · home`.
    var summary: String {
        switch settings {
        case .smb(let smb):
            smb.share.isEmpty ? smb.host : "\(smb.host) · \(smb.share)"
        case .s3(let s3):
            if let endpoint = s3.endpoint, let host = URL(string: endpoint)?.host() {
                "\(host) · \(s3.bucket)"
            } else {
                "Amazon S3 · \(s3.bucket)"
            }
        case .webDav(let dav):
            URL(string: dav.url)?.host() ?? dav.url
        case .googleDrive:
            "Google Drive"
        }
    }
}

/// A round, tinted symbol to lead a row or a sheet.
struct SymbolBadge: View {
    let symbol: String
    var tint: Color = .accentColor
    var size: CGFloat = 30

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: size * 0.5, weight: .semibold))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(tint.gradient, in: .rect(cornerRadius: size * 0.24, style: .continuous))
            .accessibilityHidden(true)
    }
}
