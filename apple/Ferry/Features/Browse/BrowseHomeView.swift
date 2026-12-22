import SwiftUI

/// Browse home (SPEC §16.2): Favourites, Locations and recent folders, and
/// Add Connection. The lists arrive with the storage backends; this is the
/// screen they are built into.
struct BrowseHomeView: View {
    var body: some View {
        EmptyPlace(
            title: "No locations yet",
            symbol: "externaldrive.badge.plus",
            message: "Servers, cloud drives and folders on this device will be listed here."
        )
        .accessibilityIdentifier("browse.empty")
    }
}

#Preview {
    NavigationStack { BrowseHomeView().navigationTitle("Browse") }
}
