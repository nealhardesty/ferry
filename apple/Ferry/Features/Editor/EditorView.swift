import FerryCore
import SwiftUI

/// What the viewer's Done button must ask before it closes: an editor with
/// unsaved changes holds it back.
@MainActor
@Observable
final class ViewerChrome {
    /// Something on screen has changes that closing would lose.
    var holdsClose = false
    /// Done was tapped while held: whoever holds it should ask.
    var closeRequested = false
    /// A player that is not to be heard, while another plays beside it.
    var isSilent = false
    /// The animations among the open files, and whether each is moving. The
    /// button for the one on screen stands at the viewer's own foot: one
    /// inside a page would share that place with what the viewer has there.
    var animations: [BrowseItem: Bool] = [:]
    /// The PDFs among the open files: their buttons are in the viewer's bar,
    /// which a page of its own could not put them in just once.
    var readers: [BrowseItem: PDFReader] = [:]
    /// Puts unsaved text away, for a vault that locks closes the viewer
    /// without a question. Set while there is some.
    @ObservationIgnored var keepText: (() -> Void)?
    /// What was on its way when unsaved text was asked about.
    @ObservationIgnored var afterClose: (() -> Void)?
    /// The person does something in the file: a vault it is in stays open.
    @ObservationIgnored var used: () -> Void = {}
    /// Closes the viewer.
    var close: () -> Void = {}
}

/// The editor (SPEC §22.2): text with colouring and line numbers,
/// read-only until Edit is tapped; find and replace, go to line, soft wrap
/// that can be switched off, undo; unsaved text kept against a crash;
/// and saving back with the check that the file has not changed
/// underneath (SPEC §9.3).
struct EditorView<Preview: View>: View {
    @Environment(ViewerChrome.self) private var chrome
    @Environment(\.scenePhase) private var scenePhase
    @Bindable var model: EditorModel
    /// A rendered view of the text, for Markdown and HTML. Shown first;
    /// the source is one tap away.
    var hasPreview = false
    @ViewBuilder var preview: (String) -> Preview

    @State private var controller = CodeTextController()
    @State private var showsPreview = true
    @AppStorage("editor.lineNumbers") private var showsLineNumbers = true
    @AppStorage("editor.wrapsLines") private var wrapsLines = true
    @State private var askingLine = false
    @State private var lineText = ""
    @State private var askingClose = false

    var body: some View {
        Group {
            if let failure = model.loadFailure {
                ErrorState(title: "Could not read “\(model.item.name)”", error: failure)
            } else if !model.loaded {
                ProgressView()
            } else if hasPreview, showsPreview, !model.isEditing {
                preview(model.text)
            } else {
                CodeTextView(
                    text: $model.text, isEditable: model.isEditing, language: model.language,
                    showsLineNumbers: showsLineNumbers, wrapsLines: wrapsLines, controller: controller
                )
                .ignoresSafeArea(.container, edges: .bottom)
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) { banners }
        .toolbar { toolbar }
        .task { model.load() }
        .onChange(of: model.text) { chrome.used() }
        .onChange(of: model.isDirty, initial: true) { _, dirty in
            chrome.holdsClose = dirty
            chrome.keepText = dirty ? { model.keepThroughLock() } : nil
        }
        .onChange(of: chrome.closeRequested) { _, requested in
            if requested {
                chrome.closeRequested = false
                askingClose = true
            }
        }
        .onDisappear {
            chrome.holdsClose = false
            chrome.keepText = nil
        }
        .sensoryFeedback(.success, trigger: model.saves)
        // Leaving the app is when a draft matters: written at once.
        .onChange(of: scenePhase) { _, phase in
            if phase != .active { model.keepDraftNow() }
        }
        .confirmationDialog(
            "Save changes to “\(model.item.name)”?", isPresented: $askingClose, titleVisibility: .visible
        ) {
            Button("Save") {
                Task { if await model.save() { chrome.close() } }
            }
            .accessibilityIdentifier("editor.close.save")
            Button("Discard Changes", role: .destructive) {
                model.revert()
                chrome.close()
            }
            .accessibilityIdentifier("editor.close.discard")
            Button("Keep Editing", role: .cancel) { chrome.afterClose = nil }
        }
        .confirmationDialog(
            "“\(model.item.name)” changed while you were editing", isPresented: changedBinding,
            titleVisibility: .visible
        ) {
            Button("Keep Both") { Task { await model.save(rule: .keepBoth) } }
                .accessibilityIdentifier("editor.conflict.keep-both")
            Button("Replace Their Version", role: .destructive) { Task { await model.save(rule: .overwrite) } }
                .accessibilityIdentifier("editor.conflict.overwrite")
            Button("Discard My Changes", role: .destructive) { Task { await model.discardAndReload() } }
                .accessibilityIdentifier("editor.conflict.discard")
            Button("Cancel", role: .cancel) { model.dismissSaveProblem() }
        } message: {
            Text("Keep Both saves your version beside theirs as a conflict copy. Nothing is lost.")
        }
        .alert("Go to Line", isPresented: $askingLine) {
            TextField("Line", text: $lineText)
                .keyboardType(.numberPad)
            Button("Go") {
                if let number = Int(lineText), let range = model.range(ofLine: number) {
                    showsPreview = false
                    controller.select(range)
                }
                lineText = ""
            }
            Button("Cancel", role: .cancel) { lineText = "" }
        } message: {
            Text("1 to \(model.lineCount)")
        }
    }

    private var changedBinding: Binding<Bool> {
        Binding(get: { model.saveState == .changedUnderneath }, set: { if !$0 { model.dismissSaveProblem() } })
    }

    @ViewBuilder private var banners: some View {
        VStack(spacing: 6) {
            if model.isPaged {
                HStack {
                    Button {
                        model.show(page: model.page - 1)
                    } label: {
                        Label("Previous Page", systemImage: "chevron.backward")
                    }
                    .disabled(model.page == 0)
                    Spacer()
                    Text("Too large to edit · Page \(model.page + 1) of \(model.pageCount)")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button {
                        model.show(page: model.page + 1)
                    } label: {
                        Label("Next Page", systemImage: "chevron.forward")
                    }
                    .disabled(model.page >= model.pageCount - 1)
                }
                .labelStyle(.iconOnly)
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .background(.bar)
                .accessibilityIdentifier("editor.paged")
            }
            if let draft = model.offeredDraft {
                ListBanner(
                    symbol: "arrow.uturn.backward.circle",
                    text: "Unsaved changes from \(FileFormat.day(draft.keptAtMs)) were kept.",
                    detail: model.draftIsFromOlderFile
                        ? "The file has changed since then. Restoring puts your text back; nothing is saved until you save."
                        : "Restoring puts your text back; nothing is saved until you save.",
                    actionTitle: "Restore", action: { model.restoreDraft() }
                )
                .padding(.horizontal, 12)
                .accessibilityIdentifier("editor.draft")
                Button("Discard the Kept Changes", role: .destructive) { model.discardDraft() }
                    .font(.footnote)
                    .accessibilityIdentifier("editor.draft.discard")
            }
            if case .failed(let error) = model.saveState {
                ListBanner(
                    symbol: "exclamationmark.triangle", text: "Not saved. Your changes are still here.",
                    detail: error.headline, actionTitle: "Try Again", action: { Task { await model.save() } }
                )
                .padding(.horizontal, 12)
                .accessibilityIdentifier("editor.save-failed")
            }
            if let name = model.savedAs {
                ListBanner(
                    symbol: "doc.on.doc", text: "Saved beside the original as “\(name)”.", actionTitle: "OK",
                    action: { model.dismissSaveProblem() }
                )
                .padding(.horizontal, 12)
                .accessibilityIdentifier("editor.saved-as")
            }
        }
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            if model.isEditing {
                if model.saveState == .saving {
                    ProgressView()
                } else {
                    Button("Save") {
                        Task { await model.save() }
                    }
                    .fontWeight(.semibold)
                    .disabled(!model.isDirty)
                    .keyboardShortcut("s", modifiers: .command)
                    .accessibilityIdentifier("editor.save")
                }
            } else if model.canEdit {
                Button("Edit") {
                    showsPreview = false
                    model.isEditing = true
                }
                .keyboardShortcut("e", modifiers: .command)
                .accessibilityIdentifier("editor.edit")
            }
        }
        ToolbarItemGroup(placement: .bottomBar) {
            if hasPreview, !model.isEditing {
                Picker("Show", selection: $showsPreview) {
                    Text("Preview").tag(true)
                    Text("Source").tag(false)
                }
                .pickerStyle(.segmented)
                .frame(maxWidth: 240)
                .accessibilityIdentifier("editor.preview-toggle")
            }
            if model.isEditing {
                Button {
                    controller.undo()
                } label: {
                    Label("Undo", systemImage: "arrow.uturn.backward")
                }
                .accessibilityIdentifier("editor.undo")
                Button {
                    controller.redo()
                } label: {
                    Label("Redo", systemImage: "arrow.uturn.forward")
                }
            }
            Spacer()
            if !(hasPreview && showsPreview && !model.isEditing) {
                Menu {
                    Button {
                        controller.find(replacing: false)
                    } label: {
                        Label("Find", systemImage: "magnifyingglass")
                    }
                    .keyboardShortcut("f", modifiers: .command)
                    if model.isEditing {
                        Button {
                            controller.find(replacing: true)
                        } label: {
                            Label("Find and Replace", systemImage: "arrow.left.arrow.right")
                        }
                    }
                    Button {
                        askingLine = true
                    } label: {
                        Label("Go to Line…", systemImage: "number")
                    }
                    .keyboardShortcut("l", modifiers: .command)
                    Toggle(isOn: $showsLineNumbers) {
                        Label("Line Numbers", systemImage: "list.number")
                    }
                    Toggle(isOn: $wrapsLines) {
                        Label("Wrap Lines", systemImage: "arrow.turn.down.left")
                    }
                    .accessibilityIdentifier("editor.wrap")
                    if model.isEditing, model.isDirty {
                        Button(role: .destructive) {
                            model.revert()
                        } label: {
                            Label("Revert to Saved", systemImage: "arrow.counterclockwise")
                        }
                    }
                } label: {
                    Label("Editor Actions", systemImage: "ellipsis.circle")
                }
                .accessibilityIdentifier("editor.menu")
            }
            if model.isEditing, !model.isDirty {
                Button("Stop Editing") {
                    controller.endEditing()
                    model.isEditing = false
                }
                .accessibilityIdentifier("editor.stop")
            }
        }
    }
}

extension EditorView where Preview == EmptyView {
    init(model: EditorModel) {
        self.init(model: model, hasPreview: false) { _ in EmptyView() }
    }
}

/// Holds an editor model for the life of a viewer page.
struct EditorHost<Content: View>: View {
    @Environment(BrowseServices.self) private var services
    let context: ViewerContext
    @ViewBuilder var content: (EditorModel) -> Content

    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var model: EditorModel?
    }

    var body: some View {
        if let file = context.file {
            content(holder.model ?? make(file))
        }
    }

    private func make(_ file: OpenedFile) -> EditorModel {
        // A read-only file (an entry of a zip) is never edited, so it has
        // no draft. A vault's file has one in memory only (EditorDrafts).
        // In a scripted launch drafts stay in memory, so that one test's
        // unsaved typing is not offered to the next.
        let drafts: (any DraftKeeping)? =
            if file.item.readOnly {
                nil
            } else if LaunchArguments.keepsAcrossLaunches(.drafts) {
                EditorDrafts.keeper(locationId: file.item.locationId, among: services.locations)
            } else {
                EditorDrafts.memory
            }
        let model = EditorModel(file: file, core: services.core, drafts: drafts)
        model.isEditing = context.editing
        holder.model = model
        return model
    }
}

/// Text and source code (SPEC §22.1): the editor, read-only until Edit.
struct TextViewer: View {
    let context: ViewerContext

    var body: some View {
        EditorHost(context: context) { model in
            EditorView(model: model)
        }
    }
}
