import FerryCore
import SwiftUI

/// Restore from a Backup (SPEC §13): on Welcome, in Settings › Backup, and
/// for a backup opened in Ferry.
struct RestoreView: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    @State private var model: RestoreModel
    @State private var started = false
    private let file: URL?
    /// Told when something was brought back, as the screen closes.
    private let finished: () -> Void

    init(session: SetupSession, file: URL? = nil, finished: @escaping () -> Void = {}) {
        _model = State(initialValue: RestoreModel(session: session))
        self.file = file
        self.finished = finished
    }

    var body: some View {
        NavigationStack {
            Group {
                switch model.step {
                case .choose: choose
                case .reading: LoadingState(title: "Opening the backup")
                case .passphrase: passphrase
                case .contents, .restoring: contents
                case .done: done
                }
            }
            .navigationTitle(model.step == .done ? "Restored" : "Restore from a Backup")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: model.step == .done ? .confirmationAction : .cancellationAction) {
                    Button(model.step == .done ? "Done" : "Cancel") { dismiss() }
                        .disabled(model.step == .restoring)
                        .accessibilityIdentifier(model.step == .done ? "restore.done" : "restore.cancel")
                }
            }
            .setupDestinations()
        }
        .interactiveDismissDisabled(model.step == .restoring || !model.passphrase.isEmpty)
        .task {
            guard !started else { return }
            started = true
            // Straight to the file: that is what the button said.
            if let file { await model.open(file, fetched: true) } else { await model.pick() }
        }
        .onDisappear {
            let restored = model.step == .done
            model.letGo()
            if restored { finished() }
        }
    }

    // MARK: Steps

    private var choose: some View {
        Form {
            if let problem = model.problem {
                Section { ProblemRow(problem: problem).accessibilityIdentifier("restore.problem") }
            }
            Section {
                Button {
                    Task { await model.pick() }
                } label: {
                    Label("Choose the Backup…", systemImage: "doc.badge.clock")
                }
                .accessibilityIdentifier("restore.choose")
            } footer: {
                Text(
                    "Its name begins with ferry-backup. Ferry puts its own in iCloud Drive › Ferry › Backups, or in the folder that was chosen. For one on a server, add the server first, then touch and hold the file in Browse and choose Restore from This Backup."
                )
            }
        }
    }

    private var passphrase: some View {
        Form {
            Section {
                SecretField(title: "Passphrase", text: $model.passphrase, identifier: "restore.passphrase")
                    .submitLabel(.go)
                    .onSubmit { Task { await model.openWithPassphrase() } }
                if let problem = model.problem {
                    ProblemRow(problem: problem).accessibilityIdentifier("restore.problem")
                }
            } footer: {
                if model.problem == nil {
                    Text("The one that was set when the backup was made.")
                }
            }
            Section {
                Button("Open") { Task { await model.openWithPassphrase() } }
                    .disabled(model.passphrase.isEmpty)
                    .accessibilityIdentifier("restore.open")
            }
        }
    }

    private var contents: some View {
        Form {
            if let contents = model.contents {
                Section {
                    LabeledContent("Made on") {
                        Text(verbatim: contents.madeOn ?? String(localized: "A device with no name"))
                    }
                    LabeledContent("Made") {
                        Text(
                            Date(timeIntervalSince1970: Double(contents.madeMs) / 1000),
                            format: .dateTime.day().month().year().hour().minute())
                    }
                } footer: {
                    Text(
                        contents.withSecrets
                            ? "What is here already stays as it is. Syncs come back switched off."
                            : "What is here already stays as it is. Syncs come back switched off. Passwords are not in this file and are asked for afterwards."
                    )
                }
            }
            if let problem = model.problem {
                Section { ProblemRow(problem: problem).accessibilityIdentifier("restore.problem") }
            }
            if model.hasNothingNew {
                Section {
                    Label("Everything in this backup is here already.", systemImage: "checkmark.circle")
                        .accessibilityIdentifier("restore.nothing-new")
                }
            }
            ForEach(BackupGroup.allCases) { group in
                let items = model.items.filter { group.kinds.contains($0.kind) && RestoreModel.canChoose($0) }
                if !items.isEmpty {
                    Section {
                        ForEach(items, id: \.key) { item in RestoreItemRow(item: item, model: model) }
                    } header: {
                        Text(group.title)
                    }
                }
            }
            settings
            rest
        }
        .disabled(model.step == .restoring)
        .safeAreaInset(edge: .bottom) {
            if !model.hasNothingNew {
                Button {
                    Task { await model.restore() }
                } label: {
                    HStack {
                        if model.step == .restoring { ProgressView().padding(.trailing, 4) }
                        Text("Restore")
                    }
                    .font(.headline)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 4)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .disabled(model.chosen.isEmpty || model.step == .restoring)
                .accessibilityIdentifier("restore.go")
                .frame(maxWidth: 520)
                .padding(.horizontal, 20)
                .padding(.vertical, 10)
                .frame(maxWidth: .infinity)
                .background(.bar)
            }
        }
    }

    @ViewBuilder private var settings: some View {
        let new = model.settings(.new)
        let other = model.settings(.different)
        if !new.isEmpty || !other.isEmpty {
            Section("Settings") {
                if !new.isEmpty {
                    toggle("Settings not changed here yet", new, "restore.settings.new")
                }
                if !other.isEmpty {
                    toggle("Settings that are different here", other, "restore.settings.different")
                }
            }
        }
    }

    private func toggle(_ title: LocalizedStringResource, _ group: [BackupItem], _ identifier: String) -> some View {
        Toggle(isOn: Binding(get: { group.allSatisfy(model.isChosen) }, set: { model.set(group, $0) })) {
            Text(title)
            Text(verbatim: "\(group.count)")
        }
        .accessibilityIdentifier(identifier)
    }

    /// What there is nothing to choose about.
    @ViewBuilder private var rest: some View {
        let here = model.items.filter { $0.standing == .here }.count
        let unusable = model.items.filter {
            if case .unusable = $0.standing { $0.kind != .setting } else { false }
        }
        if here > 0, !model.hasNothingNew {
            Section {
                LabeledContent("Here already") { Text(verbatim: "\(here)") }
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("restore.here")
            }
        }
        if !unusable.isEmpty {
            Section("Cannot Be Brought Back") {
                ForEach(unusable, id: \.key) { item in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: item.name)
                        Text(RestoreItemRow.why(item))
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    private var done: some View {
        RestoreLeftList {
            Section {
                Label {
                    Text("Everything you chose is here.")
                } icon: {
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
                }
                .accessibilityIdentifier("restore.finished")
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    if !setup.restoreTasks.isEmpty {
                        Text("What is left can wait. This list is in Settings, under Backup.")
                    }
                    if model.keptPassphrase {
                        Text("This device's own backups use the same passphrase.")
                            .accessibilityIdentifier("restore.kept-passphrase")
                    }
                }
            }
        }
    }
}

/// The groups the contents are shown in: what belongs together, in the
/// order it is needed.
private enum BackupGroup: String, CaseIterable, Identifiable {
    case places, locations, vaults, syncs, favourites, shares, repositories

    var id: String { rawValue }

    var kinds: Set<BackupItemKind> {
        switch self {
        case .places: [.googleClientId, .account, .connection]
        case .locations: [.location]
        case .vaults: [.vault]
        case .syncs: [.sync]
        case .favourites: [.favorite]
        case .shares: [.share]
        case .repositories: [.repository]
        }
    }

    var title: LocalizedStringResource {
        switch self {
        case .places: "Servers and Accounts"
        case .locations: "Locations"
        case .vaults: "Vaults"
        case .syncs: "Syncs"
        case .favourites: "Favorites"
        case .shares: "Web Shares"
        case .repositories: "Repositories"
        }
    }
}

private struct RestoreItemRow: View {
    let item: BackupItem
    let model: RestoreModel

    var body: some View {
        Toggle(isOn: Binding(get: { model.isChosen(item) }, set: { model.set(item, $0) })) {
            Text(verbatim: Self.name(item))
            if let note { Text(verbatim: note) }
        }
        .accessibilityIdentifier("restore.item.\(item.name)")
    }

    static func name(_ item: BackupItem) -> String {
        item.kind == .googleClientId ? String(localized: "Google client ID") : item.newName ?? item.name
    }

    private var note: String? {
        var lines: [String] = []
        if item.newName != nil { lines.append(String(localized: "Another one here is called \(item.name).")) }
        if item.standing == .different { lines.append(String(localized: "Replaces the one that is here.")) }
        if item.mustBePicked, RestoredFolder.isOwn(was: item.detail) {
            lines.append(String(localized: "In Ferry's own folder, and found again by itself."))
        } else if item.mustBePicked {
            lines.append(String(localized: "You choose its folder afterwards."))
        } else if let detail = item.detail, !detail.isEmpty {
            lines.append(detail)
        }
        if item.asks != nil { lines.append(String(localized: "Its password is asked for afterwards.")) }
        return lines.isEmpty ? nil : lines.joined(separator: "\n")
    }

    static func why(_ item: BackupItem) -> LocalizedStringResource {
        guard case .unusable(let code) = item.standing else { return "" }
        return FerryError.Unsupported(
            detail: ErrorDetail(code: code, retryable: false, path: nil, message: code)
        ).backupWords?.headline ?? "The file says something about it that Ferry cannot use."
    }
}

#if DEBUG
    #Preview {
        SetupPreview { session in RestoreView(session: session) }
    }
#endif
