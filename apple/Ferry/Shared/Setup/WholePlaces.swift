import FerryCore
import Observation
import SwiftUI

/// "Use All of iCloud Drive" and "Use All of On My iPhone" (SPEC §8.1),
/// wherever they are offered: what is being asked for, and what came of it.
@MainActor
@Observable
final class WholePlacesModel {
    private let session: SetupSession
    private(set) var busy: WholePlace?
    /// What to say under a place that did not become a location. Quiet
    /// when it did: the row itself says so.
    private(set) var notes: [WholePlace: LocalizedStringResource] = [:]
    var problem: Problem?

    init(session: SetupSession) {
        self.session = session
    }

    /// Whether a place can be chosen at all: iCloud Drive needs an account.
    func isOffered(_ place: WholePlace) -> Bool {
        place != .iCloudDrive || session.iCloudAvailable
    }

    func isAdded(_ place: WholePlace) -> Bool { session.location(whole: place) != nil }

    /// Opens the picker at the place. The new location, or `nil`.
    @discardableResult
    func use(_ place: WholePlace) async -> LocationRecord? {
        guard busy == nil else { return nil }
        busy = place
        notes[place] = nil
        defer { busy = nil }
        do {
            switch try await session.useAll(of: place) {
            case .added(let record):
                return record
            case .folder(let record):
                notes[place] = "Added the folder “\(record.name)”, not all of \(place.name())."
                return record
            case .ownFolder:
                notes[place] =
                    "That was Ferry's folder, which is already in Locations. Go back to \(place.name()) first, then tap Open."
            case .closed:
                notes[place] =
                    "Nothing was added. If Open was dimmed at the top of \(place.name()), iOS does not let Ferry have all of it: open a folder inside it instead."
            }
        } catch {
            problem = Problem(
                "Ferry could not open \(place.name()).", advice: "Try again, or choose a folder inside it.",
                error: FerryError.from(error))
        }
        return nil
    }

    /// What taking all of a place gives, before it is taken.
    func blurb(_ place: WholePlace) -> LocalizedStringResource {
        if !isOffered(place) { return "Sign in to iCloud in Settings to use this." }
        if isAdded(place) { return "In Locations" }
        return switch place {
        case .iCloudDrive: "Everything in iCloud Drive. Tap Open when it appears."
        case .onDevice: "Files kept at the top of \(place.name()), not in a folder of an app. Tap Open at the top."
        }
    }
}

/// The two offers as rows of a list.
struct WholePlaceRows: View {
    @Environment(SetupSession.self) private var setup
    @State private var holder = Holder()
    var onAdded: (LocationRecord) -> Void = { _ in }

    @MainActor
    final class Holder {
        private var model: WholePlacesModel?
        func model(_ session: SetupSession) -> WholePlacesModel {
            if let model { return model }
            let made = WholePlacesModel(session: session)
            model = made
            return made
        }
    }

    var body: some View {
        @Bindable var model = holder.model(setup)
        ForEach(WholePlace.allCases) { place in
            let added = model.isAdded(place)
            Button {
                Task { if let record = await model.use(place) { onAdded(record) } }
            } label: {
                WholePlaceLabel(model: model, place: place)
            }
            .buttonStyle(.plain)
            // Done is not dimmed: it is said, and a tap does nothing more.
            .allowsHitTesting(!added)
            .disabled(!model.isOffered(place) || model.busy != nil)
            .accessibilityIdentifier("wholeplace.\(place.rawValue)")
            .problemAlert(place == .iCloudDrive ? $model.problem : .constant(nil))
        }
    }
}

/// One offer: its name, what it gives, and what came of the last try.
struct WholePlaceLabel: View {
    let model: WholePlacesModel
    let place: WholePlace

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: place.symbol)
                .font(.title2)
                .foregroundStyle(.tint)
                .frame(width: 36)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(model.isAdded(place) ? "All of \(place.name())" : "Use All of \(place.name())")
                    .font(.headline)
                    .foregroundStyle(.primary)
                Text(model.notes[place] ?? model.blurb(place))
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            .multilineTextAlignment(.leading)
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            if model.busy == place {
                ProgressView()
            } else if model.isAdded(place) {
                Image(systemName: "checkmark.circle.fill")
                    .foregroundStyle(.green)
                    .accessibilityHidden(true)
            }
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// The same two offers in Browse, for an install that finished Welcome
/// before Welcome made them. Shown until it is closed; never again after.
struct WholePlacesCard: View {
    @Environment(SetupSession.self) private var setup: SetupSession?

    var body: some View {
        if let setup, setup.offersWholePlaces {
            Section {
                HStack(alignment: .firstTextBaseline) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Your files").font(.headline)
                        Text("Ferry can open everything you keep here, not only its folder.")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .accessibilityElement(children: .combine)
                    Spacer(minLength: 8)
                    Button {
                        withAnimation { setup.dismissWholePlaces() }
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.title3)
                            .foregroundStyle(.tertiary)
                            .frame(minWidth: 44, minHeight: 44, alignment: .topTrailing)
                            .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Close")
                    .accessibilityIdentifier("wholeplaces.close")
                }
                WholePlaceRows { _ in
                    if WholePlace.allCases.allSatisfy({ setup.location(whole: $0) != nil }) {
                        withAnimation { setup.dismissWholePlaces() }
                    }
                }
                .environment(setup)
            }
        }
    }
}

extension LocationRecord {
    /// What a folder on this device is, in a few words under its name:
    /// only Ferry's own folder, or all of a place. `nil` for the rest.
    var deviceCaption: String? {
        guard kind == .device else { return nil }
        // From a backup: it is nowhere on this device yet.
        if waitsToBePicked { return String(localized: "Folder not chosen yet") }
        if hasBookmark {
            if WholePlace.iCloudDrive.isTop(path) { return String(localized: "All of iCloud Drive") }
            return nil
        }
        if case .iCloud(let crumbs, _) = PlaceWhere.of(self) {
            return crumbs.count == 2 ? String(localized: "Only Ferry's folder") : nil
        }
        if case .files(let crumbs, _) = PlaceWhere.of(self) {
            return crumbs.count == 2 ? String(localized: "Only Ferry's folder") : nil
        }
        return nil
    }
}

#if DEBUG
    #Preview("Card") {
        SetupPreview { session in
            List { WholePlaceRows() }.environment(session)
        }
    }
#endif
