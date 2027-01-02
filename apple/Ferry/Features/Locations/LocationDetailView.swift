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
    /// Where Ferry's own folders are, to say where this one is beside them.
    @State private var folders: CoreConfig?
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
        .task { folders = try? await setup.core.folders() }
        .onAppear { name = record?.name ?? "" }
    }

    private func content(_ record: LocationRecord) -> some View {
        let connection = setup.connection(record.connectionId)
        return Form {
            if record.waitsToBePicked {
                Section {
                    Text("This folder came from a backup and was not chosen on this device yet.")
                        .font(.subheadline)
                    ChooseFolderButton(locationId: record.id, identifier: "location.detail.choose")
                }
            }
            if setup.lostFolders.contains(record.id) {
                Section {
                    ProblemRow(
                        problem: Problem(
                            "Ferry can no longer open this folder.",
                            advice:
                                "iOS withdrew the permission, or the folder moved. Choose it again to continue. Nothing in it was changed."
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

            // Near the top, never below a scroll, and never refused: what
            // uses the location is removed with it, in one question.
            Section {
                if record.kind == .vault, let vault = setup.vaults.first(where: { $0.vault.locationId == record.id }) {
                    RemoveFromFerryButton(subject: .vault(vault.vault.id), title: "Remove Vault from Ferry…") {
                        dismiss()
                    }
                } else {
                    RemoveFromFerryButton(subject: .location(record.id), title: "Remove Location…") { dismiss() }
                }
            } footer: {
                Text("Removing only takes it out of Ferry. No file is touched.")
            }
            Section("Where it is") {
                LabeledContent("Kind") { Text(kind(record)) }
                if let connection {
                    NavigationLink(value: SettingsRoute.connection(connection.id)) {
                        LabeledContent("On") {
                            VStack(alignment: .trailing, spacing: 2) {
                                Text(verbatim: connection.name)
                                ConnectionStateLabel(state: connection.state, connection: connection)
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
                if record.kind == .device || record.kind == .iCloud {
                    // In words: where it is and who else can see it, and
                    // the way to it in the Files app when there is one.
                    let place = PlaceWhere.of(record)
                    Label {
                        Text(verbatim: place.sentence)
                    } icon: {
                        Image(systemName: place.symbol)
                    }
                    .font(.subheadline)
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("location.detail.where")
                    ShowInFilesButton(location: record)
                    FolderVisibilityButton(location: record)
                    if let folders {
                        LabeledContent("On disk") {
                            Text(
                                verbatim: DiskPlace.describe(
                                    path: record.path, documents: folders.documentsDir, support: folders.supportDir)
                                    + ", " + DiskPlace.state(path: record.path)
                            )
                            .font(.footnote)
                            .multilineTextAlignment(.trailing)
                        }
                        .accessibilityIdentifier("location.detail.ondisk")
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

        }
        .safeAreaInset(edge: .top, spacing: 0) {
            // Ferry's own folder, there a second time as a picked folder.
            OwnFolderDuplicateNote(locationId: record.id)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(.bar)
        }
        .fileImporter(isPresented: $picksAgain, allowedContentTypes: [.folder]) { result in
            guard case .success(let url) = result else { return }
            Task {
                do {
                    try await setup.repickFolder(for: record.id, url: url)
                    notice = "The folder is open again."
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
                    Button("Add Existing Vault…") { sheet = .addVault(locationId: record.id) }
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

    private func kind(_ record: LocationRecord) -> LocalizedStringResource {
        switch record.kind {
        case .device:
            if WholePlace.iCloudDrive.isTop(record.path) {
                "All of iCloud Drive"
            } else if record.isInICloud {
                record.hasBookmark ? "A folder chosen in iCloud Drive" : "Ferry's folder in iCloud Drive"
            } else {
                record.hasBookmark ? "A folder from Files" : "Ferry's folder, shown in Files"
            }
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
}

#if DEBUG
    #Preview("In use") {
        SetupPreview { _ in
            NavigationStack { LocationDetailView(locationId: 2) }
        }
    }
#endif

#if DEBUG
    #Preview("A vault not added") {
        SetupPreview { _ in
            NavigationStack { LocationDetailView(locationId: 6) }
        }
    }
#endif
