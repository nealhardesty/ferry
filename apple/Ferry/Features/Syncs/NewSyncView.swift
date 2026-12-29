import FerryCore
import SwiftUI

/// New Sync (SPEC §16.2): one screen. Both folders are picked on it, each
/// with one tap from a list that is already open, and Start Syncing
/// starts the sync there and then. The name is made from the folders, the
/// sync is two-way and runs when Ferry opens and when files change, and
/// everything else is behind More Options or on the sync's own screen
/// afterwards.
///
/// Nothing waits for an approval: a first run deletes nothing, and Ferry
/// stops to ask only when a run looks risky (SPEC §6.9, §6.10, D-19).
struct NewSyncView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let start: NewSyncStart?

    @State private var holder = Holder()
    @State private var path: [NewSyncRoute] = []
    /// The side whose list is open although it has an answer: "Change".
    @State private var changing: SyncSideRole?
    @State private var unlocking: Unlocking?
    @State private var addsLocation: SyncSideRole?
    @State private var picksFolder = false
    @State private var showsHiddenChoice = false
    @State private var showsWhy = false
    @State private var working = false

    @MainActor
    final class Holder {
        var model: SyncFormModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        @Bindable var form = model
        NavigationStack(path: $path) {
            Form {
                side(.hub, model)
                side(.target, model)
                if model.hub != nil, !model.targets.isEmpty { summary(model) }
            }
            .navigationTitle("New Sync")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .accessibilityIdentifier("newsync.cancel")
                }
            }
            .safeAreaInset(edge: .bottom) { startBar(model) }
            .navigationDestination(for: NewSyncRoute.self) { route in
                switch route {
                case .folder(let role, let folder):
                    PickerFolderView(folder: folder, role: role, deeper: { NewSyncRoute.folder(role, $0) }) {
                        location in
                        path = []
                        chose(location, as: role, model)
                    }
                case .options:
                    NewSyncOptions(model: model)
                case .skip(let folder):
                    SkipFoldersView(model: model, folder: folder)
                }
            }
            .overlay {
                if working { ProgressView().controlSize(.large) }
            }
            .problemAlert($form.problem)
        }
        .sheet(item: $unlocking) { unlocking in
            VaultGateSheet(location: unlocking.location)
        }
        .sheet(isPresented: $showsWhy) { WhyFoldersView() }
        .fileImporter(isPresented: $picksFolder, allowedContentTypes: [.folder]) { result in
            guard case .success(let url) = result, let setup else { return }
            act(.target, model) { try await setup.addPickedFolder(url) }
        }
        .task {
            await syncs.reloadPlaces()
            model.suggestName(among: syncs.locations)
            await model.check()
        }
        // What was chosen is not lost to a swipe or a tap beside the sheet.
        .interactiveDismissDisabled(model.hasChoices)
        .accessibilityIdentifier("newsync")
    }

    private func make() -> SyncFormModel {
        let model = SyncFormModel(core: app.core, start: start)
        holder.model = model
        return model
    }

    // MARK: A side

    /// One side of the sync: the answer when there is one, with Change;
    /// otherwise every place, each chosen by one tap, with a second
    /// button that goes inside it for a folder further down.
    @ViewBuilder
    private func side(_ role: SyncSideRole, _ model: SyncFormModel) -> some View {
        let chosen = role == .hub ? model.hub.map { [$0] } ?? [] : model.targets
        let open = chosen.isEmpty || changing == role
        let prefix = role == .hub ? "newsync.hub" : "newsync.target"
        Section {
            ForEach(chosen, id: \.self) { id in
                HStack {
                    // The name is on the label: on the row it would take
                    // the place of the Change button's own.
                    SyncPlaceLabel(locationId: id)
                        .accessibilityIdentifier("\(prefix).chosen")
                    Spacer(minLength: 8)
                    if role == .target, model.targets.count > 1 {
                        Button(role: .destructive) {
                            Task {
                                await model.removeTarget(id)
                                model.suggestName(among: syncs.locations)
                            }
                        } label: {
                            Label("Remove", systemImage: "minus.circle").labelStyle(.iconOnly)
                        }
                        .buttonStyle(.borderless)
                        .accessibilityLabel(Text("Remove \(syncs.name(of: id))"))
                    } else if !open {
                        Button("Change") {
                            withAnimation { changing = role }
                        }
                        .buttonStyle(.borderless)
                        .accessibilityIdentifier("\(prefix).change")
                    }
                }
            }
            if open {
                if role == .target { deviceChoices(model) }
                ForEach(places(for: role, model), id: \.id) { location in
                    placeRow(location, role, model, prefix: prefix)
                }
                if role == .target { filesChoice }
                if places(for: role, model).isEmpty, role == .hub {
                    Text("There is no location yet.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                // The server may not be in Ferry yet: add it from here,
                // over New Sync, and come back to it in the list.
                if let setup {
                    Button {
                        addsLocation = role
                    } label: {
                        Label("Add Location…", systemImage: "plus")
                    }
                    .accessibilityIdentifier("\(prefix).add-location")
                    .sheet(
                        isPresented: Binding(
                            get: { addsLocation == role }, set: { if !$0 { addsLocation = nil } })
                    ) {
                        AddConnectionView { _ in
                            addsLocation = nil
                            Task { await syncs.reloadPlaces() }
                        }
                        .environment(setup)
                    }
                }
            }
            if role == .target {
                if let overlap = model.overlap {
                    ProblemRow(problem: overlap)
                        .accessibilityIdentifier("newsync.overlap")
                }
                ForEach(model.warnings, id: \.self) { warning in
                    OverlapWarningRow(warning: warning)
                }
            }
        } header: {
            Text(role == .hub ? "Sync this" : "With this")
        } footer: {
            if role == .target, open {
                Button("Why these choices?") { showsWhy = true }
                    .font(.footnote)
                    .accessibilityIdentifier("syncpicker.why")
            } else if role == .target, keepsMirrorInFerry(model) {
                Text("A mirror kept in Ferry goes when Ferry is deleted. The first folder still has everything.")
            }
        }
    }

    /// The places a side can be: every listed one. A place that is
    /// already a side, whole, stays in the list, because a folder inside
    /// it can be the other side of a different folder inside it.
    private func places(for role: SyncSideRole, _ model: SyncFormModel) -> [LocationRecord] {
        let order: [LocationKind] = [.device, .iCloud, .vault, .remote]
        return syncs.places
            .sorted { (order.firstIndex(of: $0.kind) ?? 9) < (order.firstIndex(of: $1.kind) ?? 9) }
    }

    /// The whole of this place is a side already: tapping it again goes
    /// inside for a folder, where taking all of it would be the sync of a
    /// folder with itself.
    private func isTaken(_ location: LocationRecord, _ model: SyncFormModel) -> Bool {
        model.hub == location.id || model.targets.contains(location.id)
    }

    /// Under a place of which only a folder inside can be chosen.
    private func insideWords(taken: Bool) -> LocalizedStringResource {
        if taken { return "Already in this sync. Choose a folder inside it." }
        return "All of this server's shares. Open one and choose a folder."
    }

    @ViewBuilder
    private func placeRow(_ location: LocationRecord, _ role: SyncSideRole, _ model: SyncFormModel, prefix: String)
        -> some View
    {
        let vault = syncs.vault(inside: location.id)
        if let vault, !vault.unlocked {
            Button {
                unlocking = Unlocking(location: location)
            } label: {
                placeLabel(location, detail: "Locked. Tap to unlock it, then choose it.", symbol: "lock.fill")
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("\(prefix).locked.\(location.name)")
        } else {
            // Only shares are at the top of a server: the whole of it
            // cannot be a side, and one tap opens it (SPEC §8.11).
            let onlyShares = syncs.shareTops.contains(location.id)
            let taken = isTaken(location, model)
            HStack(spacing: 4) {
                Button {
                    if taken || onlyShares {
                        path.append(.folder(role, PickerFolder(location: location, path: "")))
                    } else {
                        chose(location, as: role, model)
                    }
                } label: {
                    placeLabel(
                        location,
                        detail: taken || onlyShares
                            ? insideWords(taken: taken)
                            : SyncPlaceWords.detail(for: location, role: role, vaults: syncs.vaults),
                        symbol: SyncPlaceWords.symbol(for: location, unlockedVault: vault != nil)
                    )
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityHint(
                    taken || onlyShares ? Text("Opens it, to choose a folder inside") : Text("Uses all of it")
                )
                .accessibilityIdentifier("\(prefix).place.\(location.name)")
                Button {
                    path.append(.folder(role, PickerFolder(location: location, path: "")))
                } label: {
                    Label("A Folder Inside", systemImage: "chevron.forward.circle")
                        .labelStyle(.iconOnly)
                        .font(.title3)
                        .frame(width: 44, height: 44)
                        .contentShape(.rect)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(Text("Choose a folder inside \(location.name)"))
                .accessibilityIdentifier("\(prefix).inside.\(location.name)")
            }
        }
    }

    private func placeLabel(_ location: LocationRecord, detail: LocalizedStringResource?, symbol: String) -> some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: location.name).foregroundStyle(.primary)
                if let detail {
                    Text(detail).font(.footnote).foregroundStyle(.secondary)
                }
            }
        } icon: {
            Image(systemName: symbol)
        }
    }

    /// The new folders a target can be on this device (SPEC §19.6). The
    /// one other apps can see comes first: it is what "on this device" is
    /// taken to mean. The private one says, in its own row, that nothing
    /// else can see it.
    @ViewBuilder
    private func deviceChoices(_ model: SyncFormModel) -> some View {
        if let setup {
            Button {
                act(.target, model) {
                    let own = try await setup.addOwnFolder()
                    let hub = model.hub.flatMap { id in syncs.locations.first { $0.id == id } }
                    let name =
                        SyncPlaces.suggestedName(hub: hub, target: nil, among: syncs.locations) ?? model.trimmedName
                    return try await SyncPlaces.visibleLocation(named: name, in: own, core: app.core)
                }
            } label: {
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("A New Folder in Ferry").foregroundStyle(.primary)
                        Text(
                            "In the Files app, under \(SetupSession.ownFolderName) › Ferry. Other apps can open and save there."
                        )
                        .font(.footnote).foregroundStyle(.secondary)
                    }
                } icon: {
                    Image(systemName: "folder.badge.plus")
                }
            }
            .disabled(model.hub == nil)
            .accessibilityIdentifier("syncpicker.visible")
        }
        // The exception, folded away and named so that it cannot be
        // taken for the folder other apps see (SPEC §19.6).
        Button {
            showsHiddenChoice.toggle()
        } label: {
            HStack {
                Text("More Choices on This Device")
                Spacer()
                Image(systemName: showsHiddenChoice ? "chevron.down" : "chevron.right")
                    .font(.footnote.weight(.semibold))
                    .accessibilityHidden(true)
            }
            .font(.subheadline)
            .foregroundStyle(.secondary)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("syncpicker.more-device")
        if showsHiddenChoice {
            Button {
                act(.target, model) {
                    try await SyncPlaces.privateLocation(
                        named: model.trimmedName, among: syncs.locations, core: app.core)
                }
            } label: {
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Hidden from Other Apps").foregroundStyle(.primary)
                        Text("Only Ferry can see these files. They are NOT in the Files app.")
                            .font(.footnote).foregroundStyle(.orange)
                    }
                } icon: {
                    Image(systemName: "eye.slash")
                }
            }
            .accessibilityIdentifier("syncpicker.private")
        }
    }

    /// The system's picker, below the locations Ferry already has: the one
    /// wanted is usually among those.
    @ViewBuilder private var filesChoice: some View {
        if setup != nil {
            Button {
                picksFolder = true
            } label: {
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("A Folder from Files…").foregroundStyle(.primary)
                        Text("A folder in iCloud Drive or in another app. Ferry asks the system for it once.")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                } icon: {
                    Image(systemName: "folder.badge.questionmark")
                }
            }
            .accessibilityIdentifier("syncpicker.other")
        }
    }

    private func chose(_ location: LocationRecord, as role: SyncSideRole, _ model: SyncFormModel) {
        Task {
            await syncs.reloadPlaces()
            if role == .hub {
                await model.setHub(location.id)
            } else if changing == .target, model.targets.count == 1 {
                // Change, with one target: the new one takes its place.
                await model.removeTarget(model.targets[0])
                await model.addTarget(location.id)
            } else {
                await model.addTarget(location.id)
            }
            model.suggestName(among: syncs.locations)
            withAnimation { changing = nil }
        }
    }

    /// Makes a place (a private folder, a picked one) and takes it.
    private func act(_ role: SyncSideRole, _ model: SyncFormModel, _ work: @escaping () async throws -> LocationRecord)
    {
        working = true
        Task {
            defer { working = false }
            do {
                chose(try await work(), as: role, model)
            } catch {
                model.problem = Problem(FerryError.from(error))
            }
        }
    }

    // MARK: What will happen

    private func summary(_ model: SyncFormModel) -> some View {
        Section {
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: model.trimmedName.isEmpty ? String(localized: "New Sync") : model.trimmedName)
                    .font(.headline)
                Text(model.mode.oneLine)
                    .font(.subheadline)
                    .fixedSize(horizontal: false, vertical: true)
                Text(verbatim: SyncPlaceWords.when(model))
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.vertical, 2)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("newsync.summary")
            if model.targets.count == 1, changing != .target {
                Button {
                    withAnimation { changing = .target }
                } label: {
                    Label("Add Another Folder…", systemImage: "plus")
                }
                .accessibilityIdentifier("newsync.target.add")
            }
            if let hub = model.hub.flatMap(syncs.location) {
                NavigationLink(value: NewSyncRoute.skip(PickerFolder(location: hub, path: ""))) {
                    LabeledContent {
                        if !model.skipped.isEmpty { Text(verbatim: "\(model.skipped.count)") }
                    } label: {
                        Label("Skip Folders…", systemImage: "folder.badge.minus")
                    }
                }
                .accessibilityIdentifier("newsync.skip")
            }
            NavigationLink(value: NewSyncRoute.options) {
                Label("Options", systemImage: "slider.horizontal.3")
            }
            .accessibilityIdentifier("newsync.more")
        } header: {
            Text("What happens")
        } footer: {
            Text(
                "It starts at once. A first run never deletes anything: files that are the same are matched and the rest are copied. Ferry asks first only if files are different in the two folders, or a run would remove a great deal."
            )
        }
    }

    private func startBar(_ model: SyncFormModel) -> some View {
        VStack(spacing: 6) {
            // Why the button is grey, where the button is.
            if let why = model.whyNot {
                Text(verbatim: why)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("newsync.why-not")
            }
            startButton(model)
        }
        .padding(.horizontal)
        .padding(.vertical, 10)
        .background(.bar)
    }

    private func startButton(_ model: SyncFormModel) -> some View {
        Button {
            Task {
                guard let made = await model.save() else { return }
                await syncs.reloadPlaces()
                await syncs.refresh()
                // Where this one went is where the next folder goes in one
                // tap (SPEC §16.2).
                if let target = made.targets.first.flatMap({ syncs.location($0.locationId) }),
                    let next = QuickSync.destination(after: target, among: syncs.locations)
                {
                    QuickSyncStore.shared.last = next
                }
                dismiss()
                syncs.showAndRun(made.sync.id, app: app)
            }
        } label: {
            Text("Start Syncing")
                .font(.headline)
                .frame(maxWidth: .infinity)
        }
        .buttonStyle(.borderedProminent)
        .controlSize(.large)
        .disabled(!model.canSave)
        .accessibilityHint(model.canSave ? Text("Saves the sync and runs it now") : Text(verbatim: model.whyNot ?? ""))
        .accessibilityIdentifier("newsync.start")
    }

    private func keepsMirrorInFerry(_ model: SyncFormModel) -> Bool {
        model.mode == .mirror
            && model.targets.contains { id in
                guard let location = syncs.place(of: id) else { return false }
                // A mirror in iCloud Drive outlives the app (SPEC §19.6).
                return location.kind == .device && !location.hasBookmark
                    && !ICloudNames.isICloud(path: location.path)
            }
    }
}

/// Where New Sync's own stack goes.
enum NewSyncRoute: Hashable, Sendable {
    /// Down into a place, for a folder inside it.
    case folder(SyncSideRole, PickerFolder)
    case options
    /// The folders of the first folder, to switch some off.
    case skip(PickerFolder)
}

/// Everything a new sync can be told beyond its two folders: its name,
/// how it syncs, when, and the options. All of it has an answer already,
/// and all of it can be changed later on the sync's own screen.
private struct NewSyncOptions: View {
    @Bindable var model: SyncFormModel

    var body: some View {
        Form {
            Section {
                TextField(
                    "Name",
                    text: Binding(
                        get: { model.name },
                        set: {
                            model.name = $0
                            model.nameIsOwn = true
                        })
                )
                .accessibilityIdentifier("newsync.name")
            } header: {
                Text("Name")
            }
            Section {
                ForEach([SyncMode.twoWay, .mirror, .addOnly], id: \.self) { mode in
                    Button {
                        model.mode = mode
                    } label: {
                        ModeCard(mode: mode, selected: model.mode == mode)
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("newsync.mode.\(mode)")
                }
            } header: {
                Text("How")
            }
            SyncWhenSections(model: model, prefix: "newsync")
            SyncOptionsSections(model: model)
        }
        .navigationTitle("Options")
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("newsync.options")
    }
}

/// Words about a place as a side of a sync, shared by New Sync's lists and
/// the folder picker.
enum SyncPlaceWords {
    static func symbol(for location: LocationRecord, unlockedVault: Bool) -> String {
        if unlockedVault { return "lock.open.fill" }
        switch location.kind {
        case .device: return location.deviceSymbol
        case .iCloud: return "icloud"
        case .remote: return "server.rack"
        case .vault: return "lock.shield"
        }
    }

    static func detail(for location: LocationRecord, role: SyncSideRole, vaults: [VaultStatus])
        -> LocalizedStringResource?
    {
        if location.kind == .vault { return "A vault. Files are encrypted as they arrive." }
        if vaults.contains(where: { $0.vault.storageLocationId == location.id }) {
            return "These are a vault's encrypted files."
        }
        guard role == .target, location.kind == .device else { return nil }
        // Ferry's own iCloud folder is the exception among folders outside
        // Ferry's storage: it can be reached at any time (SPEC §19.6).
        if ICloudNames.isOwnContainer(path: location.path) {
            return "Ferry's folder in iCloud Drive. Syncs in the background, and reaches your other devices."
        }
        if PlaceWhere.of(location) == .hidden { return "Hidden from other apps. Not in the Files app." }
        return location.hasBookmark
            ? "A folder from Files. Syncs while Ferry is open." : "In Ferry. Visible in the Files app."
    }

    /// When a sync runs as its form stands, in a sentence.
    @MainActor
    static func when(_ model: SyncFormModel) -> String {
        var parts: [String] = []
        if model.runsOnOpen { parts.append(String(localized: "when Ferry opens")) }
        if model.runsOnChange { parts.append(String(localized: "when files change")) }
        switch model.schedule {
        case .none: break
        case .every(let minutes):
            parts.append(
                minutes < 60
                    ? String(localized: "every \(minutes) minutes")
                    : SyncFormat.inflected("every ^[\(minutes / 60) hour](inflect: true)"))
        case .daily(let hour, let minute):
            let time = SyncFormModel.time(hour: hour, minute: minute).formatted(date: .omitted, time: .shortened)
            parts.append(String(localized: "every day at \(time)"))
        }
        if model.runsFromShortcuts { parts.append(String(localized: "from Shortcuts")) }
        guard !parts.isEmpty else { return String(localized: "Runs only when you start it.") }
        return String(localized: "Runs \(parts.formatted(.list(type: .and))), and whenever you start it.")
    }
}

extension SyncMode {
    /// What the mode does, in one line, for New Sync's summary.
    var oneLine: LocalizedStringResource {
        switch self {
        case .twoWay: "Two-way: a change in either folder is copied to the other."
        case .mirror: "Mirror: the other folder is made a copy of the first."
        case .addOnly: "Add only: new files are copied from the first folder, and nothing is ever removed."
        }
    }
}

/// A location as a side of a sync: its name and what kind of place it is.
struct SyncPlaceLabel: View {
    @Environment(SyncsSession.self) private var syncs
    let locationId: Int64
    /// A line under the name, beside the icon and not below it: how the
    /// place's last run went.
    var detail: String?

    var body: some View {
        // A folder inside a place is drawn as the place it is in.
        let location = syncs.place(of: locationId)
        let vault = syncs.vault(inside: locationId)
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: syncs.name(of: locationId))
                    .foregroundStyle(.primary)
                if let vault {
                    Text(vault.unlocked ? "A vault, unlocked" : "A vault, locked")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                if let detail {
                    Text(verbatim: detail)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
        } icon: {
            // The words say what the place is; the symbol alone was read
            // out by its own name ("Iphone").
            Image(systemName: symbol(location, vault)).accessibilityHidden(true)
        }
    }

    private func symbol(_ location: LocationRecord?, _ vault: VaultStatus?) -> String {
        switch location?.kind {
        case .device: location?.deviceSymbol ?? "iphone"
        case .iCloud: "icloud"
        case .remote: "server.rack"
        case .vault: vault?.unlocked == true ? "lock.open.fill" : "lock.fill"
        case nil: "questionmark.folder"
        }
    }
}

/// Another sync shares or nests with one of these folders (SPEC §6.12):
/// allowed, and worth saying.
struct OverlapWarningRow: View {
    @Environment(SyncsSession.self) private var syncs
    let warning: SyncWarning

    var body: some View {
        let other = syncs.sync(warning.syncId)?.sync.settings.name ?? String(localized: "Another sync")
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text("“\(other)” uses a folder nested with these.")
                    .font(.subheadline.weight(.medium))
                Text(
                    "That is allowed. A change one sync makes in “\(syncs.name(of: warning.locationId))” is a change the other sync will copy too."
                )
                .font(.footnote)
                .foregroundStyle(.secondary)
            }
        } icon: {
            Image(systemName: "info.circle")
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("newsync.warning")
    }
}

/// Everything behind Advanced, as sections of a form: the conflict rule,
/// conditions, filters and the safety limits (SPEC §16.2).
struct SyncOptionsSections: View {
    @Environment(SyncsSession.self) private var syncs
    @Bindable var model: SyncFormModel

    private enum Condition { case wifi, charging, tailscale, power }

    /// One condition as a switch. The generated record cannot be changed
    /// in place, so a changed copy is stored.
    private func condition(_ which: Condition) -> Binding<Bool> {
        Binding(
            get: {
                let now = model.conditions
                switch which {
                case .wifi: return now.wifiOnly
                case .charging: return now.charging
                case .tailscale: return now.tailscale
                case .power: return now.notLowPower
                }
            },
            set: { on in
                let old = model.conditions
                model.conditions = SyncConditions(
                    wifiOnly: which == .wifi ? on : old.wifiOnly, wifiNames: old.wifiNames,
                    charging: which == .charging ? on : old.charging,
                    tailscale: which == .tailscale ? on : old.tailscale,
                    notLowPower: which == .power ? on : old.notLowPower)
            })
    }

    var body: some View {
        let names = SideNames(
            hub: model.hub.map(syncs.name(of:)) ?? String(localized: "the first folder"),
            target: model.targets.count == 1
                ? syncs.name(of: model.targets[0]) : String(localized: "the other folder"))
        Section {
            Picker("If a File Changes in Both Folders", selection: $model.conflictRule) {
                ForEach([ConflictRule.keepBoth, .newestWins, .hubWins, .targetWins], id: \.self) { rule in
                    Text(verbatim: rule.title(names)).tag(rule)
                }
            }
            .pickerStyle(.inline)
            .accessibilityIdentifier("syncoptions.rule")
        } footer: {
            Text(model.conflictRule.blurb)
        }

        Section {
            Toggle("This Sync Has Its Own Conditions", isOn: $model.ownConditions)
                .accessibilityIdentifier("syncoptions.own-conditions")
            if model.ownConditions {
                Toggle("Only on Wi-Fi", isOn: condition(.wifi))
                    .disabled(!model.conditions.wifiNames.isEmpty)
                NavigationLink {
                    WifiNamesEditor(model: model)
                } label: {
                    LabeledContent("Only on These Networks") {
                        Text(verbatim: WifiNamesEditor.summary(model.conditions.wifiNames))
                    }
                }
                .accessibilityIdentifier("syncoptions.wifi-names")
                Toggle("Only While Charging", isOn: condition(.charging))
                Toggle("Only With Tailscale Connected", isOn: condition(.tailscale))
                Toggle("Not in Low Power Mode", isOn: condition(.power))
            }
        } header: {
            Text("Conditions")
        } footer: {
            Text(
                "Conditions decide when a sync starts by itself. Without its own, it follows the default: Wi-Fi only. Sync Now needs only a network. A run that has to wait says what it is waiting for, and starts as soon as that changes."
            )
        }

        Section {
            TextField("Filters, one per line", text: $model.filterText, axis: .vertical)
                .lineLimit(3...8)
                .font(.body.monospaced())
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .accessibilityIdentifier("syncoptions.filters")
            Toggle("Sync .git Folders", isOn: $model.includeGit)
            Toggle("Skip Large Files", isOn: $model.limitsSize)
            if model.limitsSize {
                Stepper(value: $model.maxSizeMB, in: 1...100_000, step: model.maxSizeMB < 100 ? 10 : 100) {
                    Text("Larger than \(model.maxSizeMB) MB")
                }
            }
        } header: {
            Text("Filters")
        } footer: {
            Text(
                "A filter is a name or a pattern, such as *.tmp or Drafts/. A file that matches is left alone in both folders. It is never deleted."
            )
        }

        Section {
            Toggle("Review the First Run Before It Applies", isOn: $model.reviewFirstRun)
                .accessibilityIdentifier("syncoptions.review-first-run")
        } footer: {
            Text(
                "Off, a first run goes ahead by itself unless files are different in the two folders. It never deletes anything either way. On, it shows what it would do and waits for you."
            )
        }

        Section {
            Stepper(value: $model.guardPercent, in: 5...100, step: 5) {
                Text("Ask Before Removing \(model.guardPercent)% of a Folder")
            }
            .accessibilityIdentifier("syncoptions.guard")
            Toggle("Move Removed Files to Trash", isOn: $model.useTrash)
            if model.useTrash {
                Stepper(value: $model.trashDays, in: 1...365) {
                    Text("Keep Trash for ^[\(model.trashDays) Day](inflect: true)")
                }
            }
        } header: {
            Text("Safety")
        } footer: {
            if model.useTrash {
                Text(
                    "A run that would remove or replace more than this share of a folder, and more than 10 files, stops and needs approval. What a run removes or replaces goes to that folder's trash first."
                )
            } else {
                Text(
                    "Without trash, a file a run removes or replaces is deleted permanently. Leave it on unless the other folder keeps old versions itself."
                )
            }
        }

        if model.hasUnrunTriggers {
            Section {
                Label {
                    Text(
                        "This sync also has a schedule set outside the app, which this screen cannot show. It is kept as it is."
                    )
                    .font(.subheadline)
                } icon: {
                    Image(systemName: "calendar.badge.clock")
                }
            }
        }
    }
}

/// Editing a sync: how it syncs and its options. Its folders are changed
/// on the sync's own screen, one place at a time (SPEC §6.18).
struct SyncEditView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let syncId: Int64

    @State private var holder = NewSyncView.Holder()

    var body: some View {
        NavigationStack {
            if let model = holder.model ?? make() {
                form(model)
            } else {
                ContentUnavailableView("This sync is no longer there", systemImage: "questionmark.folder")
            }
        }
        .accessibilityIdentifier("syncedit")
    }

    private func form(_ model: SyncFormModel) -> some View {
        @Bindable var form = model
        return Form {
            Section {
                TextField("Name", text: $form.name)
                    .accessibilityIdentifier("syncedit.name")
            } header: {
                Text("Name")
            }
            Section {
                ForEach([SyncMode.twoWay, .mirror, .addOnly], id: \.self) { mode in
                    Button {
                        form.mode = mode
                    } label: {
                        ModeCard(mode: mode, selected: model.mode == mode)
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("syncedit.mode.\(mode)")
                }
            } header: {
                Text("How")
            } footer: {
                Text(
                    "After a change to how a sync that has run syncs, its next run shows its changes and waits for approval."
                )
            }
            SyncWhenSections(model: model, prefix: "syncedit")
            SyncOptionsSections(model: model)
        }
        .navigationTitle("Edit Sync")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { dismiss() }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button("Save") {
                    Task {
                        guard await model.save() != nil else { return }
                        await syncs.refresh()
                        dismiss()
                    }
                }
                .disabled(!model.canSave)
                .accessibilityIdentifier("syncedit.save")
            }
        }
        .problemAlert($form.problem)
    }

    private func make() -> SyncFormModel? {
        guard let sync = syncs.sync(syncId) else { return nil }
        let model = SyncFormModel(core: app.core, editing: sync)
        holder.model = model
        return model
    }
}

#if DEBUG
    #Preview {
        Text(verbatim: "")
            .sheet(isPresented: .constant(true)) { NewSyncView(start: nil) }
            .syncPreview()
    }
#endif
