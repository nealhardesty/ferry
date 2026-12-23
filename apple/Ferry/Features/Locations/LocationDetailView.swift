import FerryCore
import SwiftUI

/// One location: its name, where it is, how much room it has, what depends
/// on it, and Remove with its "in use by" guard (SPEC §2, §6.18).
struct LocationDetailView: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    let locationId: Int64

    @State private var name = ""
    @State private var usage: StorageUsage?
    @State private var use: LocationUse?
    @State private var detection: VaultDetection?
    @State private var problem: Problem?
    @State private var confirmsRemove = false
    @State private var picksAgain = false
    @State private var sheet: SetupSheet?
    @State private var notice: LocalizedStringResource?

    private var record: LocationRecord? { setup.location(locationId) }

    var body: some View {
        Group {
            if let record {
                content(record)
            } else {
                ContentUnavailableView("This location is no longer in Ferry", systemImage: "folder")
            }
        }
        .navigationTitle(Text(verbatim: record?.name ?? ""))
        .navigationBarTitleDisplayMode(.inline)
        .problemAlert($problem)
        .setupSheets($sheet)
        .task(id: setup.vaults.count) { await load() }
        .onAppear { name = record?.name ?? "" }
    }

    private func content(_ record: LocationRecord) -> some View {
        let connection = setup.connection(record.connectionId)
        return Form {
            if setup.lostFolders.contains(record.id) {
                Section {
                    ProblemRow(
                        problem: Problem(
                            "Ferry can no longer open this folder.",
                            advice:
                                "iOS forgot the permission, or the folder moved. Choose it again to carry on. Nothing in it was changed."
                        ))
                    Button("Choose the Folder Again…") { picksAgain = true }
                        .accessibilityIdentifier("location.detail.repick")
                }
            }
            if let notice {
                Section {
                    Label {
                        Text(notice)
                    } icon: {
                        Image(systemName: "info.circle")
                    }
                    .font(.subheadline)
                }
            }

            Section("Name") {
                TextField("Name", text: $name)
                    .submitLabel(.done)
                    .onSubmit { Task { await rename() } }
                    .disabled(record.kind == .vault)
                    .accessibilityIdentifier("location.detail.name")
            }

            Section("Where it is") {
                LabeledContent("Kind") { Text(kind(record)) }
                if let connection {
                    NavigationLink(value: SettingsRoute.connection(connection.id)) {
                        LabeledContent("On") {
                            VStack(alignment: .trailing, spacing: 2) {
                                Text(verbatim: connection.name)
                                ConnectionStateLabel(state: connection.state)
                            }
                        }
                    }
                    .accessibilityIdentifier("location.detail.connection")
                }
                if record.kind != .vault {
                    LabeledContent("Folder") {
                        Text(verbatim: folder(record))
                            .font(.footnote.monospaced())
                            .multilineTextAlignment(.trailing)
                            .textSelection(.enabled)
                    }
                }
                if let abilities = record.abilities, !abilities.isWritable() {
                    Label("Read-only: Ferry cannot write here.", systemImage: "pencil.slash")
                        .font(.subheadline)
                }
            }

            if let usage, let total = usage.total, total > 0 {
                Section("Space") {
                    let used = usage.used ?? total - (usage.available ?? 0)
                    VStack(alignment: .leading, spacing: 6) {
                        ProgressView(value: Double(used), total: Double(total))
                            .accessibilityHidden(true)
                        Text(
                            "\(Int64(clamping: used).formatted(.byteCount(style: .file))) used of \(Int64(clamping: total).formatted(.byteCount(style: .file)))"
                        )
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("location.detail.space")
                }
            }

            if record.kind != .vault {
                vaultSection(record)
            }

            Section {
                Button(role: .destructive) {
                    confirmsRemove = true
                } label: {
                    Label("Remove Location…", systemImage: "minus.circle")
                }
                .disabled(use?.removable == false || record.kind == .vault)
                .accessibilityIdentifier("location.detail.remove")
            } footer: {
                removeFooter(record)
            }
        }
        .confirmationDialog("Remove \(record.name)?", isPresented: $confirmsRemove, titleVisibility: .visible) {
            Button("Remove Location", role: .destructive) {
                Task { await remove() }
            }
            .accessibilityIdentifier("location.detail.remove.confirm")
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Ferry forgets this location, its favourites and its recent items. No file is touched.")
        }
        .fileImporter(isPresented: $picksAgain, allowedContentTypes: [.folder]) { result in
            guard case .success(let url) = result else { return }
            Task {
                do {
                    switch try await setup.repickFolder(for: record.id, url: url) {
                    case .restored:
                        notice = "The folder is open again."
                    case .addedAsNew(let added):
                        notice =
                            "iOS now has that folder somewhere else, so it was added as a new location, \(added.name). This one can be removed once nothing uses it."
                    }
                } catch {
                    problem = Problem(FerryError.from(error))
                }
            }
        }
    }

    @ViewBuilder
    private func vaultSection(_ record: LocationRecord) -> some View {
        Section {
            if let vault = setup.vault(storedIn: record.id) {
                NavigationLink(value: SettingsRoute.vault(vault.vault.id)) {
                    VaultRow(status: vault, storage: nil)
                }
                .accessibilityIdentifier("location.detail.vault")
            } else {
                switch detection {
                case .cryptomator:
                    Label("A Cryptomator vault is in this folder.", systemImage: "lock.shield")
                    Button("Add It to Ferry…") { sheet = .addVault(locationId: record.id) }
                        .accessibilityIdentifier("location.detail.add-vault")
                case .legacy, .uvf:
                    if let refusal = detection?.problem { ProblemRow(problem: refusal, symbol: "lock.slash") }
                case .notAVault, nil:
                    Button("New Vault Here…") { sheet = .createVault(locationId: record.id) }
                        .accessibilityIdentifier("location.detail.new-vault")
                }
            }
        } header: {
            Text("Vault")
        }
    }

    @ViewBuilder
    private func removeFooter(_ record: LocationRecord) -> some View {
        if record.kind == .vault {
            Text("This is the inside of a vault. Remove the vault instead.")
        } else if let use, !use.removable {
            VStack(alignment: .leading, spacing: 2) {
                Text("In use, so it cannot be removed yet:")
                if use.vaults > 0 { Text("^[\(use.vaults) vault](inflect: true) keeps its files here.") }
                if use.syncsAsHub + use.syncTargets > 0 {
                    Text("^[\(use.syncsAsHub + use.syncTargets) sync](inflect: true) uses it.")
                }
            }
            .accessibilityIdentifier("location.detail.in-use")
        } else if let use, use.favourites + use.shares + use.repos > 0 {
            Text(
                "Removing it also removes ^[\(use.favourites) favourite](inflect: true) in it. No file is touched."
            )
        } else {
            Text("Removing a location only makes Ferry forget it. No file is touched.")
        }
    }

    private func kind(_ record: LocationRecord) -> LocalizedStringResource {
        switch record.kind {
        case .device: record.hasBookmark ? "A folder picked on this device" : "Ferry's own folder, shown in Files"
        case .iCloud: "iCloud Drive"
        case .remote: "A folder on a connection"
        case .vault: "The inside of a vault"
        }
    }

    private func folder(_ record: LocationRecord) -> String {
        switch record.kind {
        case .device:
            // The part a person recognises: not the container's long path.
            let parts = record.path.split(separator: "/")
            if let documents = parts.lastIndex(of: "Documents") {
                return parts[documents...].joined(separator: "/")
            }
            return parts.suffix(2).joined(separator: "/")
        default:
            return record.path.isEmpty ? String(localized: "The top") : record.path
        }
    }

    private func load() async {
        guard let record else { return }
        use = try? await setup.core.locationUse(id: record.id)
        usage = try? await setup.core.locationUsage(id: record.id)
        if record.kind != .vault, setup.vault(storedIn: record.id) == nil {
            detection = try? await setup.core.detectVault(locationId: record.id)
        }
    }

    private func rename() async {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let record, !trimmed.isEmpty, trimmed != record.name else { return }
        do {
            _ = try await setup.core.renameLocation(id: record.id, name: trimmed)
            await setup.refresh()
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    private func remove() async {
        do {
            try await setup.removeLocation(locationId)
            dismiss()
        } catch {
            let error = FerryError.from(error)
            problem =
                error.detail().code == "location.in-use"
                ? Problem("Something still uses this location.", advice: "Remove the vault or sync that uses it first.")
                : Problem(error)
            use = try? await setup.core.locationUse(id: locationId)
        }
    }
}

#Preview("In use") {
    SetupPreview { _ in
        NavigationStack { LocationDetailView(locationId: 2) }
    }
}

#Preview("Holds a vault not added") {
    SetupPreview { _ in
        NavigationStack { LocationDetailView(locationId: 6) }
    }
}
