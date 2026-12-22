import SwiftUI

/// Recents (SPEC §16.2): recently opened files and visited folders.
struct RecentsView: View {
    var body: some View {
        EmptyPlace(
            title: "Nothing recent",
            symbol: "clock",
            message: "Files you open and folders you visit will be listed here."
        )
        .accessibilityIdentifier("recents.empty")
    }
}

#Preview {
    NavigationStack { RecentsView().navigationTitle("Recents") }
}
