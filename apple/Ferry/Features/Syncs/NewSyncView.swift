import FerryCore
import SwiftUI

/// New Sync (SPEC §16.2): three questions (what, where to, how), with the
/// rest behind Advanced and defaults already chosen. Saving copies nothing:
/// it leads to the plan of the first run.
struct NewSyncView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let start: NewSyncStart?

    @State private var holder = Holder()
    @State private var picking: Picking?

    @MainActor
    final class Holder {
        var model: SyncFormModel?
    }

    struct Picking: Identifiable {
        let role: SyncSideRole
        var id: SyncSideRole { role }
    }

    var body: some View {
        let model = holder.model ?? make()
        @Bindable var form = model
        NavigationStack {
            Form {
                Section {
                    sideRow(model.hub, placeholder: "Choose a Folder…", identifier: "newsync.hub") {
                        picking = Picking(role: .hub)
                    }
                } header: {
                    Text("What to sync")
                }

                Section {
                    ForEach(model.targets, id: \.self) { target in
                        HStack {
                            placeLabel(target)
                            Spacer()
                            Button(role: .destructive) {
                                Task { await model.removeTarget(target) }
                            } label: {
                                Label("Remove", systemImage: "minus.circle")
                                    .labelStyle(.iconOnly)
                            }
                            .buttonStyle(.borderless)
                            .accessibilityLabel(Text("Remove \(syncs.name(of: target))"))
                        }
                    }
                    Button {
                        picking = Picking(role: .target)
                    } label: {
                        Label(
                            model.targets.isEmpty ? "Choose a Folder…" : "Add Another Place…",
                            systemImage: model.targets.isEmpty ? "folder" : "plus")
                    }
                    .accessibilityIdentifier("newsync.target")
                    if let overlap = model.overlap {
                        ProblemRow(problem: overlap)
                            .accessibilityIdentifier("newsync.overlap")
                    }
                    ForEach(model.warnings, id: \.self) { warning in
                        OverlapWarningRow(warning: warning)
                    }
                } header: {
                    Text("Where to")
                } footer: {
                    if keepsMirrorInFerry(model) {
                        Text(
                            "A mirror kept in Ferry goes when Ferry is deleted. The first folder still has everything.")
                    }
                }

                Section {
                    ForEach([SyncMode.twoWay, .mirror, .addOnly], id: \.self) { mode in
                        Button {
                            form.mode = mode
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
                    NavigationLink {
                        Form { SyncOptionsSections(model: model) }
                            .navigationTitle("Advanced")
                            .navigationBarTitleDisplayMode(.inline)
                    } label: {
                        Label("Advanced", systemImage: "slider.horizontal.3")
                    }
                    .accessibilityIdentifier("newsync.advanced")
                } header: {
                    Text("Name")
                } footer: {
                    Text(
                        "Nothing is copied yet. Next you see exactly what the first run will do. A first run never deletes anything."
                    )
                }
            }
            .navigationTitle("New Sync")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .accessibilityIdentifier("newsync.cancel")
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Continue") {
                        Task {
                            guard let made = await model.save() else { return }
                            await syncs.refresh()
                            dismiss()
                            syncs.launchRoute = .preview(made.sync.id)
                        }
                    }
                    .disabled(!model.canSave)
                    .accessibilityIdentifier("newsync.save")
                }
            }
            .problemAlert($form.problem)
        }
        .sheet(item: $picking) { picking in
            SyncFolderPicker(
                role: picking.role,
                taken: Set(model.targets + [model.hub].compactMap { $0 }), suggestedName: model.trimmedName
            ) { location in
                Task {
                    if picking.role == .hub {
                        model.suggestName(from: SyncPlaces.suggestedName(for: location))
                        await model.setHub(location.id)
                    } else {
                        await model.addTarget(location.id)
                    }
                }
            }
        }
        .task { await model.check() }
        .accessibilityIdentifier("newsync")
    }

    private func make() -> SyncFormModel {
        let model = SyncFormModel(core: app.core, start: start)
        holder.model = model
        return model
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

    private func sideRow(
        _ id: Int64?, placeholder: LocalizedStringResource, identifier: String, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack {
                if let id {
                    placeLabel(id)
                } else {
                    Label {
                        Text(placeholder)
                    } icon: {
                        Image(systemName: "folder")
                    }
                }
                Spacer()
                if id != nil {
                    Text("Change")
                        .font(.subheadline)
                        .foregroundStyle(.tint)
                }
            }
        }
        .accessibilityIdentifier(identifier)
    }

    private func placeLabel(_ id: Int64) -> some View {
        SyncPlaceLabel(locationId: id)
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
            Image(systemName: symbol(location, vault))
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
                    "That is allowed. A change one sync makes in “\(syncs.name(of: warning.locationId))” is a change the other will carry on."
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
                ? syncs.name(of: model.targets[0]) : String(localized: "the other place"))
        Section {
            Picker("If Both Sides Change a File", selection: $model.conflictRule) {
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
                "Conditions decide when a sync starts by itself. Without its own, it follows the default: Wi-Fi only. Run Now needs only a network. A run that has to wait says what it is waiting for, and starts as soon as that changes."
            )
        }

        Section {
            TextField("Patterns, one per line", text: $model.filterText, axis: .vertical)
                .lineLimit(3...8)
                .font(.body.monospaced())
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .accessibilityIdentifier("syncoptions.filters")
            Toggle("Include .git Folders", isOn: $model.includeGit)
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
                "Patterns work as in a .gitignore file, such as *.tmp or Drafts/. A file that matches is left alone on both sides. It is never deleted."
            )
        }

        Section {
            Stepper(value: $model.guardPercent, in: 5...100, step: 5) {
                Text("Ask Before Removing \(model.guardPercent)% of a Side")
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
                    "A run that would remove or replace more than this share of a side, and more than 10 files, stops and shows its plan. What a run removes or replaces goes to that side's trash first."
                )
            } else {
                Text(
                    "Without trash, a file a run removes or replaces is gone for good. Leave it on unless the other side keeps old versions itself."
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
                Text("After a change to how it syncs, the next run shows its plan before it does anything.")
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
