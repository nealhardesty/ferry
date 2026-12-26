import SwiftUI

/// The share sheet's screen: what was given, where it is to go, Save.
struct ShareView: View {
    @Bindable var model: ShareModel

    var body: some View {
        NavigationStack {
            Group {
                switch model.stage {
                case .choosing:
                    choosing
                case .saving(let done, let total):
                    VStack(spacing: 14) {
                        ProgressView(value: Double(done), total: Double(max(total, 1)))
                            .frame(maxWidth: 240)
                        Text("Saving \(done) of \(total)…")
                            .foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .accessibilityElement(children: .combine)
                case .saved(let count):
                    outcome(
                        symbol: "checkmark.circle.fill", tint: .green,
                        title: "^[\(count) item](inflect: true) saved",
                        text: model.chosen == nil
                            ? "Open Ferry to choose where it goes."
                            : "Ferry puts it in \(model.chosen?.label ?? "") the next time it is open."
                    )
                    .task {
                        // Long enough to read; then out of the way.
                        try? await Task.sleep(for: .seconds(1.6))
                        model.finish()
                    }
                case .failed(let problem):
                    failed(problem)
                }
            }
            .navigationTitle("Save to Ferry")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    if model.stage == .choosing {
                        Button("Cancel") { model.cancel() }
                            .accessibilityIdentifier("share.cancel")
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    switch model.stage {
                    case .choosing:
                        Button("Save") { Task { await model.save() } }
                            .fontWeight(.semibold)
                            .accessibilityIdentifier("share.save")
                    case .saved, .failed:
                        Button("Done") { model.finish() }
                            .accessibilityIdentifier("share.done")
                    case .saving:
                        EmptyView()
                    }
                }
            }
        }
    }

    // MARK: Choosing

    private var choosing: some View {
        List {
            Section {
                Label {
                    Text(verbatim: ShareWords.summary(model.summary, count: model.count))
                } icon: {
                    Image(systemName: "tray.and.arrow.down")
                }
                .accessibilityIdentifier("share.summary")
            }
            Section {
                row(
                    name: "Decide in Ferry", detail: "Ferry asks where when you next open it.",
                    symbol: "questionmark.folder",
                    destination: nil)
                ForEach(model.places) { place in
                    row(place)
                }
            } header: {
                Text("Where")
            } footer: {
                if model.places.isEmpty {
                    Text(
                        "No places are listed here yet. Ferry lists them after it has been opened once, and never while its app lock is on."
                    )
                } else {
                    Text("Nothing is uploaded from here. Ferry files what you save the next time it is open.")
                }
            }
        }
    }

    private func row(_ place: ShareInbox.Place) -> some View {
        Button {
            model.chosen = place.destination
        } label: {
            HStack {
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: place.name).foregroundStyle(.primary)
                        if let detail = place.detail {
                            Text(verbatim: detail).font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                } icon: {
                    Image(systemName: place.symbol)
                }
                Spacer()
                if model.chosen == place.destination {
                    Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityHidden(true)
                }
            }
            .contentShape(.rect)
        }
        .accessibilityAddTraits(model.chosen == place.destination ? .isSelected : [])
        .accessibilityIdentifier("share.place.\(place.name)")
    }

    private func row(
        name: LocalizedStringKey, detail: LocalizedStringKey, symbol: String, destination: ShareInbox.Destination?
    ) -> some View {
        Button {
            model.chosen = destination
        } label: {
            HStack {
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(name).foregroundStyle(.primary)
                        Text(detail).font(.footnote).foregroundStyle(.secondary)
                    }
                } icon: {
                    Image(systemName: symbol)
                }
                Spacer()
                if model.chosen == destination {
                    Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityHidden(true)
                }
            }
            .contentShape(.rect)
        }
        .accessibilityAddTraits(model.chosen == destination ? .isSelected : [])
        .accessibilityIdentifier("share.place.ask")
    }

    // MARK: Afterwards

    private func outcome(symbol: String, tint: Color, title: LocalizedStringKey, text: LocalizedStringKey)
        -> some View
    {
        VStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.system(size: 54))
                .foregroundStyle(tint)
                .accessibilityHidden(true)
            Text(title).font(.title3.weight(.semibold))
            Text(text)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
        }
        .padding(28)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("share.outcome")
    }

    @ViewBuilder
    private func failed(_ problem: ShareModel.Problem) -> some View {
        switch problem {
        case .noInbox:
            outcome(
                symbol: "exclamationmark.triangle.fill", tint: .orange, title: "Nothing was saved",
                text:
                    "This copy of Ferry has no shared storage to leave things in. Install Ferry again from TestFlight.")
        case .nothingToSave:
            outcome(
                symbol: "exclamationmark.triangle.fill", tint: .orange, title: "Nothing was saved",
                text: "What was shared is not something Ferry can keep as a file.")
        case .partly(let saved, let missed):
            outcome(
                symbol: "exclamationmark.triangle.fill", tint: .orange,
                title: "^[\(saved) item](inflect: true) saved, \(missed) not",
                text:
                    "Some of what was shared could not be copied. What was saved is in Ferry the next time it is open.")
        case .couldNotCopy:
            outcome(
                symbol: "exclamationmark.triangle.fill", tint: .orange, title: "Nothing was saved",
                text: "The copy failed. Check that this device has room, then share it again.")
        }
    }
}

/// What was shared, in a few words.
enum ShareWords {
    static func summary(_ summary: ShareModel.Summary, count: Int) -> String {
        var parts: [String] = []
        if summary.pictures > 0 {
            parts.append(inflected("^[\(summary.pictures) picture or film](inflect: true)"))
        }
        if summary.files > 0 { parts.append(inflected("^[\(summary.files) file](inflect: true)")) }
        if summary.links > 0 { parts.append(inflected("^[\(summary.links) link](inflect: true)")) }
        if summary.texts > 0 { parts.append(inflected("^[\(summary.texts) piece](inflect: true) of text")) }
        if parts.isEmpty { return inflected("^[\(count) item](inflect: true)") }
        return ListFormatter.localizedString(byJoining: parts)
    }

    private static func inflected(_ text: LocalizedStringResource) -> String {
        String(AttributedString(localized: text).characters)
    }
}
