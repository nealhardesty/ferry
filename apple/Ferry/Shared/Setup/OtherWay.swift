import FerryCore
import SwiftUI

/// A computer over SSH that no longer gives its files the way its connection
/// knows (SPEC §8.12). Another way may show other folders under the same
/// names, so a person says yes first. What that means for syncs stands in
/// the error's own words, above the button.
@MainActor
enum OtherWay {
    /// Takes the way that works now, and keeps it with the connection.
    /// Answers why not, when it cannot.
    static func take(_ connectionId: Int64, in setup: SetupSession) async -> Problem? {
        do {
            _ = try await setup.core.acceptSshFiles(connectionId: connectionId)
            await setup.refresh()
            return nil
        } catch {
            return Problem(FerryError.from(error))
        }
    }
}

/// "Use the Other Way", beside the error it answers.
struct OtherWayButton: View {
    @Environment(SetupSession.self) private var setup: SetupSession?
    let connectionId: Int64
    /// The computer's name, where more than one may be meant.
    var name: String?
    let done: @MainActor () -> Void
    @State private var working = false
    @State private var problem: Problem?

    var body: some View {
        Button {
            guard let setup else { return }
            working = true
            Task {
                problem = await OtherWay.take(connectionId, in: setup)
                working = false
                if problem == nil { done() }
            }
        } label: {
            HStack(spacing: 8) {
                if let name { Text("Use the Other Way for “\(name)”") } else { Text("Use the Other Way") }
                if working { ProgressView() }
            }
        }
        .disabled(working || setup == nil)
        .accessibilityIdentifier("other-way")
        .problemAlert($problem)
    }
}

extension SshFiles {
    /// How the files are reached, in the connection's details.
    var name: LocalizedStringResource {
        switch self {
        case .sftp: "SFTP"
        case .sftpProgram: "SFTP, started by Ferry"
        case .commands: "The computer's own commands"
        case .unknown: "Not known to this version of Ferry"
        }
    }
}
