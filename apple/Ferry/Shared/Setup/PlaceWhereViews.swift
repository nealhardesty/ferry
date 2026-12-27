import FerryCore
import SwiftUI

/// "Show in Files": opens the Files app at a folder that the Files app
/// shows (SPEC §17.1, §19.6). Absent for a folder it does not show: a
/// private one, a vault's, a server's.
struct ShowInFilesButton: View {
    @Environment(\.openURL) private var openURL
    let location: LocationRecord?
    var inside: String = ""

    var body: some View {
        if let location, let url = PlaceWhere.of(location, inside: inside).filesURL {
            Button {
                openURL(url)
            } label: {
                Label("Show in Files", systemImage: "folder.badge.gearshape")
            }
            .accessibilityIdentifier("files.show")
        }
    }
}

/// Where a folder is and who can see it, as a line under its name. A
/// server says nothing: its name already says where it is.
struct PlaceWhereLine: View {
    let location: LocationRecord?
    /// The name the line is found by in the interface tests.
    let name: String

    var body: some View {
        if let location {
            let place = PlaceWhere.of(location)
            if place != .server {
                Label {
                    Text(verbatim: place.sentence)
                        .fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: place.symbol)
                }
                .font(.footnote)
                .foregroundStyle(place == .hidden ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("syncdetail.where.\(name)")
            }
            // The way out of the hidden place, and back (SPEC §19.6).
            FolderVisibilityButton(location: location)
                .font(.footnote)
                .buttonStyle(.bordered)
            // Ferry's own folder, there a second time as a picked folder.
            OwnFolderDuplicateNote(locationId: location.id)
        }
    }
}
