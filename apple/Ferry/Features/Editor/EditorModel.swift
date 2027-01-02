import FerryCore
import Observation
import SwiftUI

/// A text file open in the editor (SPEC §22.2): read-only until Edit is
/// tapped, saved back with the check that the file has not changed
/// underneath (SPEC §9.3), and in pages when it is too large to edit.
@MainActor
@Observable
final class EditorModel {
    /// Files up to this size open in the editor; larger ones open
    /// read-only, a page at a time (SPEC §22.2).
    static let editLimit = 5 * 1024 * 1024
    static let pageSize = 256 * 1024

    enum SaveState: Equatable {
        case idle
        case saving
        /// The file changed since it was opened: ask (SPEC §9.3 step 4).
        case changedUnderneath
        case failed(FerryError)
    }

    private let core: any BrowseCore
    private(set) var file: OpenedFile
    private(set) var format = TextFormat()
    private var savedText = ""

    var text = "" {
        didSet { if text != oldValue { textChanged() } }
    }
    var isEditing = false
    private(set) var isDirty = false
    private(set) var saveState = SaveState.idle
    private(set) var loaded = false
    private(set) var loadFailure: FerryError?
    /// Counted up with each save that worked, for the haptic.
    private(set) var saves = 0
    /// The conflict copy a save made, to tell the user its name.
    private(set) var savedAs: String?

    // Large files (SPEC §22.2).
    private(set) var isPaged = false
    private(set) var page = 0
    private(set) var pageCount = 1
    private var whole = Data()

    // Drafts (SPEC §22.2): unsaved text kept against a crash.
    private let drafts: (any DraftKeeping)?
    /// A draft found when the file was opened, waiting for an answer.
    private(set) var offeredDraft: EditorDraft?
    private var draftTask: Task<Void, Never>?
    /// The vault has locked under it.
    private var isCutShort = false
    /// How long typing pauses before the draft is written.
    var draftDelay = Duration.milliseconds(1_200)

    /// `drafts`: where this file's unsaved text may be kept, chosen by
    /// whoever knows what kind of place the file is in (`EditorDrafts`): a
    /// vault's file gets memory, never the disk. `nil`: nowhere.
    init(file: OpenedFile, core: any BrowseCore, drafts: (any DraftKeeping)? = nil) {
        self.file = file
        self.core = core
        self.drafts = drafts
    }

    var item: BrowseItem { file.item }
    var canEdit: Bool { loaded && !isPaged && !file.item.readOnly }
    var language: SyntaxLanguage { SyntaxLanguage(extension: file.item.extension) }

    func load() {
        guard !loaded else { return }
        do {
            let data = try file.data()
            if data.count > Self.editLimit {
                whole = data
                isPaged = true
                pageCount = max(1, (data.count + Self.pageSize - 1) / Self.pageSize)
                show(page: 0)
            } else {
                let decoded = TextCodec.decode(data)
                format = decoded.format
                savedText = decoded.text
                text = decoded.text
                // Text that was never saved, from before a crash or a
                // close: offered, not applied (SPEC §22.2).
                if let draft = drafts?.draft(locationId: file.item.locationId, path: file.item.path) {
                    if draft.text == decoded.text {
                        drafts?.remove(locationId: draft.locationId, path: draft.path)
                    } else {
                        offeredDraft = draft
                    }
                }
            }
            isDirty = false
            loaded = true
            if let draft = offeredDraft, draft.returns == true {
                // Written against the file as it was then: a save finds out
                // whether it has changed since, as any save does.
                restoreDraft()
                file.seen = draft.seen
            }
        } catch {
            loadFailure = .Corrupt(
                detail: ErrorDetail(
                    code: "editor.unreadable", retryable: false, path: file.item.path,
                    message: String(describing: error)))
        }
    }

    /// Shows one page of a large file. Pages are cut at byte offsets, so a
    /// character that straddles a cut is shown as a replacement mark.
    func show(page wanted: Int) {
        guard isPaged else { return }
        page = min(max(0, wanted), pageCount - 1)
        let start = page * Self.pageSize
        let slice = whole.subdata(in: start..<min(start + Self.pageSize, whole.count))
        // Decoding lossily keeps a page readable even when a character
        // straddles its edge.
        // swift-format-ignore: OptionalDataStringConversion
        text = String(decoding: slice, as: UTF8.self).replacingOccurrences(of: "\r\n", with: "\n")
        savedText = text
        isDirty = false
    }

    private func textChanged() {
        isDirty = text != savedText
        guard loaded, !isPaged, drafts != nil else { return }
        draftTask?.cancel()
        if isDirty {
            let delay = draftDelay
            draftTask = Task { [weak self] in
                try? await Task.sleep(for: delay)
                guard !Task.isCancelled else { return }
                self?.keepDraftNow()
            }
        } else {
            // Back to what is saved: there is nothing to keep.
            forgetDraft()
        }
    }

    // MARK: Drafts (SPEC §22.2)

    /// Writes the draft at once: the app is leaving the screen.
    func keepDraftNow() {
        draftTask?.cancel()
        draftTask = nil
        guard let drafts, loaded, !isPaged, isDirty else { return }
        drafts.keep(
            EditorDraft(
                locationId: file.item.locationId, path: file.item.path, text: text,
                keptAtMs: Int64(Date().timeIntervalSince1970 * 1_000), seenSize: file.seen.size,
                seenModifiedMs: file.seen.modifiedMs, seenVersion: file.seen.version, seenPlace: file.seen.place,
                returns: isCutShort ? true : nil))
    }

    /// The vault locks: what is not saved waits in memory for the file to be
    /// opened again (SPEC §10.5).
    func keepThroughLock() {
        isCutShort = true
        keepDraftNow()
    }

    private func forgetDraft() {
        draftTask?.cancel()
        draftTask = nil
        drafts?.remove(locationId: file.item.locationId, path: file.item.path)
    }

    /// Whether the offered draft was written against another version of
    /// the file than the one now open: the file changed since.
    var draftIsFromOlderFile: Bool {
        guard let offeredDraft else { return false }
        return !offeredDraft.seen.matches(file.seen)
    }

    /// Puts the kept text back in the editor, unsaved, as it was.
    func restoreDraft() {
        guard let draft = offeredDraft else { return }
        offeredDraft = nil
        isEditing = true
        if !draft.seen.isSamePlace(as: file.seen) {
            // It was written for a file at another place. The one here has
            // its name and nothing else: a save asks first. The working
            // copy is of the file here, so the text is not saved through it.
            if file.workingCopy != nil, let data = try? file.data() {
                file.workingCopy = nil
                file.content = .memory(data)
            }
            file.seen = draft.seen
        }
        text = draft.text
    }

    /// Throws the kept text away.
    func discardDraft() {
        offeredDraft = nil
        if !isDirty { forgetDraft() }
    }

    // MARK: Saving (SPEC §9.3, §22.2)

    /// Saves. A device file saves in place; a remote one is uploaded with
    /// the check that it has not changed. Returns whether it was saved.
    @discardableResult
    func save(rule: SaveRule = .ifUnchanged) async -> Bool {
        guard canEdit, saveState != .saving else { return false }
        saveState = .saving
        let written = text
        do {
            let before = file.item.path
            file = try await core.saveFile(file, content: TextCodec.encode(written, as: format), rule: rule)
            savedText = written
            saves += 1
            isDirty = text != savedText
            // What was kept against a crash is saved now, under whichever
            // name the draft was kept.
            draftTask?.cancel()
            drafts?.remove(locationId: file.item.locationId, path: before)
            if isDirty { keepDraftNow() }
            savedAs = file.item.path == before ? nil : file.item.name
            saveState = .idle
            return true
        } catch let error as FerryError {
            saveState = error.code == BrowseCode.saveChanged ? .changedUnderneath : .failed(error)
        } catch {
            saveState = .failed(.unexpected(error))
        }
        return false
    }

    /// Throws away the changes and shows what the store holds now: the
    /// "discard" of SPEC §9.3 step 4.
    func discardAndReload() async {
        saveState = .idle
        do {
            let fresh = try await core.openFile(item: file.item) { _ in }
            forgetDraft()
            file = fresh
            loaded = false
            load()
            isEditing = false
        } catch let error as FerryError {
            saveState = .failed(error)
        } catch {
            saveState = .failed(.unexpected(error))
        }
    }

    /// Puts the text back to what was last saved.
    func revert() {
        text = savedText
        isDirty = false
        saveState = .idle
        forgetDraft()
    }

    func dismissSaveProblem() {
        saveState = .idle
        savedAs = nil
    }

    // MARK: Position

    /// The character range of a line, counted from 1 and without its line
    /// ending, for Go to Line.
    func range(ofLine number: Int) -> NSRange? {
        guard number >= 1 else { return nil }
        let whole = text as NSString
        var line = 1
        var location = 0
        while line < number {
            let found = whole.range(of: "\n", range: NSRange(location: location, length: whole.length - location))
            if found.location == NSNotFound { return nil }
            location = found.location + 1
            line += 1
        }
        // The line without its ending, so Go to Line selects what can be read.
        var start = 0
        var end = 0
        whole.getLineStart(&start, end: nil, contentsEnd: &end, for: NSRange(location: location, length: 0))
        return NSRange(location: start, length: end - start)
    }

    var lineCount: Int {
        text.utf8.reduce(1) { $1 == 0x0A ? $0 + 1 : $0 }
    }
}
