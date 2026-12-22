import SwiftUI

/// Syncs (SPEC §16.2): each sync with its last result, next run and Run
/// Now; conflicts and issues at the top when there are any.
struct SyncsView: View {
    var body: some View {
        EmptyPlace(
            title: "No crossings scheduled",
            symbol: "ferry",
            message: "A sync keeps a folder here and a folder somewhere else the same. Yours will be listed here."
        )
        .accessibilityIdentifier("syncs.empty")
    }
}

#Preview {
    NavigationStack { SyncsView().navigationTitle("Syncs") }
}
