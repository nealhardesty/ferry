import FerryCore
import Observation
import SwiftUI

/// Looking for file servers on the local network (SPEC §8.3), for the two
/// places that offer it: the top of Add Location, where what is found is
/// offered before anything is typed, and the SMB form.
///
/// Browsing is what makes iOS ask for the Local Network permission, so
/// nothing is looked for until the user has asked once, under one sentence
/// that says what it is for (SPEC §22.3). After that it is remembered, and
/// the next Add Location looks by itself.
@MainActor
@Observable
final class ServerFinderModel {
    enum Phase: Equatable {
        /// Not asked yet: the button and its sentence.
        case idle
        /// Looking, nothing found so far. Also what a refused permission
        /// looks like: iOS does not say that it was refused.
        case looking
        case found([DiscoveredServer])
    }

    private let discovery: any ServerDiscovering
    private let defaults: SetupDefaults
    private var task: Task<Void, Never>?
    private(set) var phase = Phase.idle
    /// The one kind a form is for. None: everything Ferry can connect to.
    private let kind: ConnectionKind?
    /// Looking has gone on a while with nothing found: say what may be why.
    private(set) var quiet = false
    /// How long "looking" lasts before the hint about permission shows.
    var patience = Duration.seconds(6)

    init(discovery: any ServerDiscovering, defaults: SetupDefaults, kind: ConnectionKind? = nil) {
        self.kind = kind
        self.discovery = discovery
        self.defaults = defaults
    }

    var servers: [DiscoveredServer] {
        if case .found(let servers) = phase { return servers }
        return []
    }

    /// Called when the screen appears: looks only if the user has asked
    /// before, so a first visit raises no permission question by itself.
    func appear() {
        if defaults.looksForServers { look() }
    }

    /// The user asked: remember it and look.
    func ask() {
        defaults.looksForServers = true
        look()
    }

    private func look() {
        guard task == nil else { return }
        phase = .looking
        quiet = false
        let stream = discovery.servers()
        let patience = patience
        task = Task { [weak self] in
            let hint = Task { [weak self] in
                try? await Task.sleep(for: patience)
                guard !Task.isCancelled, let self, self.phase == .looking else { return }
                self.quiet = true
            }
            defer { hint.cancel() }
            for await found in stream {
                guard let self, !Task.isCancelled else { return }
                let found = found.filter { self.kind == nil || $0.kind == self.kind }
                // A server that leaves the network leaves the list.
                self.phase = found.isEmpty ? .looking : .found(found)
            }
        }
    }

    /// Stops browsing: the screen has gone.
    func stop() {
        task?.cancel()
        task = nil
    }
}

/// The rows of a form or list that offer what was found. `prefix` names
/// the identifiers: `connection.add` gives `connection.add.discover` and
/// `connection.add.found.<name>`.
///
/// The screen that owns the model calls `appear()` and `stop()`. Not
/// these rows: a modifier on them is applied to each, and the button
/// leaving as the search begins would stop the search it had just begun.
struct FoundServers: View {
    let model: ServerFinderModel
    let prefix: String
    /// Both kinds are in the list, so each row says which it is.
    var saysKind = false
    let choose: (DiscoveredServer) -> Void

    var body: some View {
        Group {
            switch model.phase {
            case .idle:
                Button {
                    model.ask()
                } label: {
                    Label("Look for Servers on This Network", systemImage: "dot.radiowaves.left.and.right")
                }
                .accessibilityIdentifier("\(prefix).discover")
            case .looking:
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Looking for servers…")
                        .foregroundStyle(.secondary)
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("\(prefix).looking")
                if model.quiet {
                    Text(
                        "Nothing has answered yet. Servers that do not announce themselves can still be added by address. If Ferry was not allowed to use the local network, allow it in Settings › Privacy & Security › Local Network."
                    )
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("\(prefix).quiet")
                }
            case .found(let servers):
                ForEach(servers) { server in
                    Button {
                        choose(server)
                    } label: {
                        HStack {
                            Label {
                                VStack(alignment: .leading) {
                                    Text(verbatim: server.name)
                                    if saysKind {
                                        Text(server.kind == .ssh ? "Over SSH" : "Shared folders (SMB)")
                                            .font(.footnote)
                                            .foregroundStyle(.secondary)
                                    }
                                }
                            } icon: {
                                Image(systemName: server.kind.symbol)
                            }
                            Spacer()
                            Text(verbatim: server.host)
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .accessibilityElement(children: .combine)
                    .accessibilityAddTraits(.isButton)
                    .accessibilityIdentifier("\(prefix).found.\(server.id)")
                }
            }
        }
    }
}

/// The sentence under the button, until the user has asked.
struct FoundServersFooter: View {
    let model: ServerFinderModel

    var body: some View {
        if model.phase == .idle {
            Text("Ferry asks to use the local network, to find file servers and computers that announce themselves.")
        }
    }
}
