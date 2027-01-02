import FerryCore
import SwiftUI

/// The terminal's name, and under it in small letters what carries it: SSH,
/// mosh, or tmux and its session.
struct TerminalTitleView: View {
    let title: String
    let carrier: String?

    var body: some View {
        VStack(spacing: 0) {
            Text(verbatim: title)
                .font(.headline)
            if let carrier {
                Text(verbatim: carrier)
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("terminal.carrier")
            }
        }
        .lineLimit(1)
        // A bar has no room for more.
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
    }
}

/// The tmux sessions on the computer: a tap shows one in this terminal.
struct TerminalSessionsSheet: View {
    @Environment(\.dismiss) private var dismiss
    let model: TerminalModel

    @State private var sessions: [TerminalTmuxSession]?
    @State private var failure: Problem?
    @State private var problem: Problem?
    @State private var ending: TerminalTmuxSession?

    var body: some View {
        NavigationStack {
            List {
                if let sessions {
                    Section {
                        ForEach(sessions, id: \.key) { row($0) }
                    } footer: {
                        Text("What runs in a session goes on when you go to another one.")
                    }
                } else if let failure {
                    ProblemRow(problem: failure)
                    Button("Try Again") { Task { await load() } }
                } else {
                    HStack {
                        Spacer()
                        ProgressView()
                        Spacer()
                    }
                }
            }
            .navigationTitle(Text("Sessions"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                        .accessibilityIdentifier("terminal.sessions.done")
                }
                ToolbarItem(placement: .primaryAction) {
                    Button {
                        model.newSession()
                        dismiss()
                    } label: {
                        Label("New Session", systemImage: "plus")
                    }
                    .accessibilityIdentifier("terminal.sessions.new")
                }
            }
            .refreshable { await load() }
            .task { await load() }
            .problemAlert($problem)
            .confirmationDialog(
                "End the session “\(ending?.name ?? "")”?",
                isPresented: Binding {
                    ending != nil
                } set: {
                    if !$0 { ending = nil }
                },
                titleVisibility: .visible, presenting: ending
            ) { session in
                Button("End Session", role: .destructive) { end(session) }
                    .accessibilityIdentifier("terminal.end.confirm")
                Button("Cancel", role: .cancel) {}
            } message: { _ in
                Text("What runs in it on the computer ends.")
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func row(_ session: TerminalTmuxSession) -> some View {
        Button {
            if !session.shownHere { model.switchTo(session.key) }
            dismiss()
        } label: {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: session.name)
                        .foregroundStyle(.primary)
                    about(session)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if session.shownHere {
                    Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityHidden(true)
                }
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(session.shownHere ? .isSelected : [])
        .accessibilityIdentifier("terminal.session.\(session.name)")
        .swipeActions {
            Button("End…") { ending = session }
                .tint(.red)
                .accessibilityIdentifier("terminal.session.end")
        }
        .contextMenu {
            Button("End Session…", systemImage: "xmark", role: .destructive) { ending = session }
        }
    }

    private func about(_ session: TerminalTmuxSession) -> Text {
        let used = Date(timeIntervalSince1970: Double(session.usedMs) / 1000)
            .formatted(.relative(presentation: .named))
        var parts = [String(localized: "Used \(used)")]
        if session.windows > 1 {
            let windows = AttributedString(localized: "^[\(Int(session.windows)) window](inflect: true)")
            parts.append(String(windows.characters))
        }
        if session.openElsewhere { parts.append(String(localized: "Open elsewhere")) }
        return Text(verbatim: parts.joined(separator: " · "))
    }

    private func load() async {
        do {
            sessions = try await model.sessions()
            failure = nil
        } catch {
            sessions = nil
            failure = Problem(FerryError.from(error), title: "Could not read the sessions", in: nil)
        }
    }

    private func end(_ session: TerminalTmuxSession) {
        Task {
            do {
                try await model.endSession(session.key)
                if session.shownHere { dismiss() } else { await load() }
            } catch {
                problem = Problem(FerryError.from(error), title: "Could not end the session", in: nil)
            }
        }
    }
}
