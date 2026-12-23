import FerryCore
import SwiftUI

/// The kinds of file New File offers (SPEC §17.1).
enum NewFileKind: String, CaseIterable, Identifiable, Sendable {
    case text
    case markdown
    case html

    var id: String { rawValue }

    var title: LocalizedStringResource {
        switch self {
        case .text: "Text"
        case .markdown: "Markdown"
        case .html: "HTML"
        }
    }

    var symbol: String {
        switch self {
        case .text: "doc.plaintext"
        case .markdown: "doc.text"
        case .html: "globe"
        }
    }

    var fileExtension: String {
        switch self {
        case .text: "txt"
        case .markdown: "md"
        case .html: "html"
        }
    }
}

/// A name being asked for.
struct NameRequest: Identifiable {
    enum Purpose {
        case rename(BrowseItem)
        case newFolder
        case newFile(NewFileKind)
    }

    let id = UUID()
    var purpose: Purpose

    var title: LocalizedStringResource {
        switch purpose {
        case .rename: "Rename"
        case .newFolder: "New Folder"
        case .newFile: "New File"
        }
    }

    var confirm: LocalizedStringResource {
        switch purpose {
        case .rename: "Rename"
        case .newFolder, .newFile: "Create"
        }
    }

    /// What the field starts with.
    var suggestion: String {
        switch purpose {
        case .rename(let item): item.name
        case .newFolder: String(localized: "New Folder")
        case .newFile(let kind): String(localized: "Untitled") + "." + kind.fileExtension
        }
    }

    var renaming: String? {
        if case .rename(let item) = purpose { return item.name }
        return nil
    }

    /// The first free name like the suggestion: `New Folder`, `New Folder 2`.
    func firstFree(among taken: Set<String>) -> String {
        if renaming != nil { return suggestion }
        var attempt = 1
        while taken.contains(FileNames.numbered(suggestion, attempt)) { attempt += 1 }
        return FileNames.numbered(suggestion, attempt)
    }
}

/// Asks for a name, and says at once why one cannot be used: a name that
/// is taken is refused, never replaced (SPEC §9.1).
struct NameSheet: View {
    @Environment(\.dismiss) private var dismiss
    let request: NameRequest
    let taken: Set<String>
    /// Does the work. False keeps the sheet open: the folder shows why.
    let commit: (String) async -> Bool

    @State private var name = ""
    @State private var selection: TextSelection?
    @State private var working = false
    @FocusState private var focused: Bool

    private var problem: FileNames.Problem? {
        FileNames.problem(with: name, taken: taken, renaming: request.renaming)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Name", text: $name, selection: $selection)
                        .focused($focused)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                        .submitLabel(.done)
                        .onSubmit { submit() }
                        .accessibilityIdentifier("name.field")
                } footer: {
                    if let problem, !name.isEmpty {
                        Label {
                            Text(Self.words(problem))
                        } icon: {
                            Image(systemName: "exclamationmark.circle")
                        }
                        .foregroundStyle(.red)
                        .accessibilityIdentifier("name.problem")
                    }
                }
            }
            .navigationTitle(Text(request.title))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .accessibilityIdentifier("name.cancel")
                }
                ToolbarItem(placement: .confirmationAction) {
                    if working {
                        ProgressView()
                    } else {
                        Button {
                            submit()
                        } label: {
                            Text(request.confirm)
                        }
                        .disabled(problem != nil)
                        .accessibilityIdentifier("name.confirm")
                    }
                }
            }
            .onAppear {
                name = request.firstFree(among: taken)
                focused = true
            }
            .onChange(of: focused) { _, isFocused in
                guard isFocused else { return }
                // Select the name without its extension, as renaming usually
                // keeps the extension. The field takes a selection only once
                // it is editing, so this waits a turn for the focus to land.
                Task {
                    try? await Task.sleep(for: .milliseconds(80))
                    let stem = FileNames.split(name).stem
                    let end = name.index(name.startIndex, offsetBy: min(stem.count, name.count))
                    selection = TextSelection(range: name.startIndex..<end)
                }
            }
        }
        .presentationDetents([.height(220)])
        .interactiveDismissDisabled(working)
    }

    private func submit() {
        guard problem == nil, !working else { return }
        working = true
        let chosen = name.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            let done = await commit(chosen)
            working = false
            if done { dismiss() }
        }
    }

    static func words(_ problem: FileNames.Problem) -> LocalizedStringResource {
        switch problem {
        case .empty: "A name is needed."
        case .slash: "A name cannot contain a slash."
        case .dots: "That name is reserved."
        case .taken: "That name is already taken here."
        }
    }
}
