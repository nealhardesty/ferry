import FerryCore
import SwiftUI

/// A saved connection's form, as a sheet over whatever asked for it.
struct ConnectionEditSheet: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    let connectionId: Int64
    /// Open with One Share chosen: the server would not list its shares.
    var oneShare = false

    var body: some View {
        NavigationStack {
            Group {
                if let record = setup.connection(connectionId) {
                    ConnectionFormView(
                        model: ConnectionFormModel(session: setup, editing: record, oneShare: oneShare)
                    ) { _, _ in dismiss() }
                } else {
                    ContentUnavailableView("This connection is no longer in Ferry", systemImage: "bolt.horizontal")
                }
            }
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
        }
    }
}
