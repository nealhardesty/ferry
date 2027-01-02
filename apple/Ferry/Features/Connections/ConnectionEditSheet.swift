import FerryCore
import SwiftUI

/// A saved connection's form, as a sheet over whatever asked for it.
struct ConnectionEditSheet: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    let connectionId: Int64
    /// Open with One Share chosen: the server would not list its shares.
    var oneShare = false
    /// Open by asking the computer for its key: it shows another than the
    /// one that was accepted, or none was yet.
    var checksComputer = false
    var onSaved: () -> Void = {}

    var body: some View {
        NavigationStack {
            Group {
                if let record = setup.connection(connectionId) {
                    ConnectionFormView(
                        model: ConnectionFormModel(session: setup, editing: record, oneShare: oneShare),
                        onSaved: { _, _ in
                            dismiss()
                            onSaved()
                        }, checksComputer: checksComputer)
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
