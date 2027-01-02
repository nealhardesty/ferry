import FerryCore
import SwiftUI

/// "Choose Folder…", wherever a folder that came from a backup is shown and
/// was not chosen on this device yet (SPEC §13).
struct ChooseFolderButton: View {
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(\.dynamicTypeSize) private var typeSize
    let locationId: Int64
    var identifier = "folder.choose"
    /// What goes on once the folder is there.
    var done: () -> Void = {}
    @State private var problem: Problem?
    @State private var isWorking = false

    var body: some View {
        if let setup, let location = setup.location(locationId), location.waitsToBePicked {
            Button {
                isWorking = true
                Task {
                    do {
                        if try await setup.chooseFolder(for: location) { done() }
                    } catch {
                        problem = Problem(FerryError.from(error), title: "Could not use that folder", in: nil)
                    }
                    isWorking = false
                }
            } label: {
                // Not broken in two beside a long name.
                Label("Choose Folder…", systemImage: "folder.badge.questionmark")
                    .fixedSize(horizontal: !typeSize.isAccessibilitySize, vertical: false)
            }
            .disabled(isWorking)
            .accessibilityLabel(Text("Choose the folder \(location.name)"))
            .accessibilityIdentifier(identifier)
            .problemAlert($problem)
        }
    }
}
