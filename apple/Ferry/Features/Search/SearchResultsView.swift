import FerryCore
import SwiftUI

/// Search results in place of the folder's rows: each hit with where it
/// is, a progress mark while the store is still being walked, and the
/// plain statement when there are none.
struct SearchResultsView: View {
    @Environment(BrowseServices.self) private var services
    @Environment(BrowsePane.self) private var pane
    @Environment(\.dismissSearch) private var dismissSearch
    @Bindable var search: FolderSearchModel
    let actions: ItemActions

    var body: some View {
        List {
            Section {
                ForEach(search.hits, id: \.path) { item in
                    ItemRow(item: item, subtitle: place(of: item)) {
                        actions.open(item, among: nil)
                    }
                    .contextMenu { ItemMenu(item: item, actions: actions, inFolder: false) }
                    .accessibilityIdentifier("search.hit.\(item.name)")
                }
            } header: {
                HStack(spacing: 8) {
                    if search.isSearching {
                        ProgressView()
                            .controlSize(.small)
                        Text("Searching…")
                    } else {
                        Text(search.hits.count == 1 ? "1 result" : "\(search.hits.count) results")
                    }
                    Spacer()
                    if search.isSearching {
                        Button("Stop") { search.cancel() }
                            .font(.footnote)
                            .accessibilityIdentifier("search.stop")
                    }
                }
                .accessibilityIdentifier("search.status")
            } footer: {
                if let failure = search.failure {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Part of this could not be searched.")
                        Text(failure.headline)
                        ErrorDetails(error: failure)
                    }
                }
            }
        }
        .listStyle(.plain)
        .overlay {
            if search.hits.isEmpty, !search.isSearching, search.failure == nil {
                ContentUnavailableView.search(text: search.query)
            }
        }
        // A hit to be shown in this very folder: the search gives way.
        .onChange(of: pane.showing) { _, place in
            if let place, search.ref.holds(place) { dismissSearch() }
        }
        .accessibilityIdentifier("search.results")
    }

    private func place(of item: BrowseItem) -> String {
        let folder = FileNames.parent(of: item.path)
        return folder.isEmpty ? search.ref.locationName : folder.replacingOccurrences(of: "/", with: " › ")
    }
}
