import FerryCore
import SwiftUI

/// PDF documents (SPEC §22.10): read as a book is. Its buttons and its menu
/// are in the viewer's bar, which finds the reader through `ViewerChrome`.
struct PDFViewer: View {
    @Environment(ViewerChrome.self) private var chrome
    @Environment(BrowseServices.self) private var services
    let context: ViewerContext
    @State private var reader: PDFReader?
    @State private var newer: OpenedFile?
    /// What lies under the pages at the foot, where they do not go.
    @State private var below: CGFloat = 0
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        Group {
            switch reader?.state {
            case nil, .opening:
                ProgressView()
            case .ready:
                // Over what stands at the foot of the viewer.
                if let reader, reader.isAsText {
                    PDFTextView(reader: reader)
                } else if let reader {
                    // The foot is measured down to the edge of the screen,
                    // and the pages may end above that by themselves.
                    PDFCanvasView(canvas: reader.canvas)
                        .padding(.bottom, max(reader.footRoom - below, 0))
                        .onGeometryChange(for: CGFloat.self) {
                            $0.safeAreaInsets.bottom
                        } action: {
                            below = $0
                        }
                }
            case .locked(let wrong):
                if let reader { PDFPasswordView(reader: reader, wrong: wrong) }
            case .unreadable:
                ContentUnavailableView {
                    Label("This PDF cannot be opened", systemImage: "doc.richtext")
                } description: {
                    Text("It may be damaged, or only a part of it arrived.")
                }
                .accessibilityIdentifier("viewer.pdf.unreadable")
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(uiColor: (reader?.paper ?? .white).ground), ignoresSafeAreaEdges: .all)
        .task {
            guard let file = context.file, reader == nil else { return }
            let made = PDFReader(
                item: context.item, core: context.isEntry ? nil : services.core,
                keepsBookmarks: !services.isVault(context.item.locationId))
            made.systemIsDark = colorScheme == .dark
            reader = made
            chrome.readers[context.item] = made
            await made.open(file.content, seen: file.seen)
        }
        .onChange(of: colorScheme) { _, now in reader?.systemIsDark = now == .dark }
        .task { await watchFile() }
        .safeAreaInset(edge: .top, spacing: 0) {
            if let reader, reader.isReplaced { replaced(reader) }
        }
        .onAppear { if let reader { chrome.readers[context.item] = reader } }
        .onDisappear {
            // Here too: this view goes before the viewer round it does, which
            // then finds no reader to end.
            reader?.endReading()
            if chrome.readers[context.item] === reader { chrome.readers[context.item] = nil }
            if let newer {
                let core = services.core
                Task { await core.closeFile(newer) }
            }
        }
    }

    // MARK: Another version while it is open

    /// The version on screen stays until the person asks for the other.
    private func watchFile() async {
        guard let file = context.file, !context.isEntry else { return }
        let folder = FileNames.parent(of: context.item.path)
        for await event in services.core.events() {
            switch event {
            case .vaultLocked(let vault, _):
                if services.insides[context.item.locationId] == vault { reader?.forgetWords() }
                continue
            case .settingChanged("security.app_lock"):
                reader?.speech.tellLockScreen()
                continue
            // Also of a folder above, which may have been moved with it.
            case .folderChanged(let id, let path)
            where id == context.item.locationId && (path == folder || path.isEmpty || folder.hasPrefix(path + "/")):
                break
            case .definitionsChanged:
                // Its location may have been removed: then even this fails.
                let place = try? await services.core.readingPlace(
                    locationId: context.item.locationId, path: context.item.path)
                if place == nil, !Task.isCancelled { lose() }
                continue
            case .missed: break
            default: continue
            }
            let now: FileEntry
            do {
                now = try await services.core.stat(locationId: context.item.locationId, path: context.item.path)
            } catch {
                if FerryError.from(error).kind() == .notFound { lose() }
                continue
            }
            reader?.found()
            reader?.isReplaced = FileStamp(now) != (newer?.seen ?? file.seen)
        }
    }

    /// To its end, also if the file is closed meanwhile.
    private func lose() {
        guard let reader else { return }
        Task { await reader.lost() }
    }

    private func replaced(_ reader: PDFReader) -> some View {
        HStack {
            Text("There is a newer version of this file.").font(.footnote)
            Spacer(minLength: 8)
            Button("Show") {
                Task {
                    guard let opened = try? await services.core.openFile(item: context.item, progress: { _ in })
                    else { return }
                    if let newer { await services.core.closeFile(newer) }
                    newer = opened
                    await reader.replace(with: opened.content, seen: opened.seen)
                }
            }
            .buttonStyle(.bordered)
            .accessibilityIdentifier("viewer.pdf.newer")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(.bar)
    }
}

/// Asks for the document's password, each time it is opened. The question
/// is the system's, over the viewer: a field among its pages must not have
/// the keyboard while they change (SPEC §27, 2026-12-30).
private struct PDFPasswordView: View {
    let reader: PDFReader
    let wrong: Bool
    @State private var password = ""
    @State private var isAsking = false

    var body: some View {
        ContentUnavailableView {
            Label("This PDF asks for a password", systemImage: "lock.doc")
        } description: {
            if wrong {
                Text("That is not its password.").accessibilityIdentifier("viewer.pdf.password.wrong")
            } else {
                Text("Ferry does not keep the password, and asks each time.")
            }
        } actions: {
            Button("Enter Password") { isAsking = true }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("viewer.pdf.password")
        }
        .alert("This PDF asks for a password", isPresented: $isAsking) {
            SecureField("Password", text: $password)
            Button("Cancel", role: .cancel) { password = "" }
            Button("Open") {
                let given = password
                password = ""
                Task { await reader.unlock(given) }
            }
        }
    }
}

/// What the viewer's menu has for a PDF.
struct PDFMenuItems: View {
    @Environment(BrowseServices.self) private var services
    @Environment(PaneDeck.self) private var deck
    let reader: PDFReader
    let pane: BrowsePane
    private var canNote: Bool { reader.canRemember && !deck.readOnly.contains(reader.item.locationId) }

    var body: some View {
        Section {
            Button {
                reader.isFinding = true
            } label: {
                Label("Find in Document", systemImage: "magnifyingglass")
            }
            Button {
                reader.speech.start(at: reader.page)
            } label: {
                Label("Read Aloud", systemImage: "speaker.wave.2")
            }
            .disabled(reader.speech.state != .off)
            Button {
                reader.isTaking = true
            } label: {
                Label("Save or Print Pages…", systemImage: "doc.on.doc")
            }
            .disabled(!reader.may(.save) && !reader.may(.print) && !reader.may(.copy))
            if canNote {
                Button {
                    Task {
                        do { try await PDFOtherPane(services: services, pane: pane).notes(on: reader) } catch {
                            reader.notesFailed = (error as? FerryError) ?? .unexpected(error)
                        }
                    }
                } label: {
                    Label("Notes Beside It", systemImage: "square.and.pencil")
                }
            }
            if reader.canBookmark {
                Button {
                    let here = reader.bookmarkHere
                    reader.setBookmark(here == nil, on: here ?? reader.page)
                } label: {
                    if reader.bookmarkHere == nil {
                        Label("Add Bookmark", systemImage: "bookmark")
                    } else {
                        Label("Remove Bookmark", systemImage: "bookmark.slash")
                    }
                }
            }
        }
    }
}

extension ReadingLayout {
    static let offered: [ReadingLayout] = [.continuous, .single, .double, .doubleTitle]

    var words: LocalizedStringKey {
        switch self {
        case .continuous: "Continuous Scroll"
        case .single: "One Page"
        case .double: "Two Pages"
        case .doubleTitle: "Two Pages, Title Page Alone"
        }
    }

    /// For tests.
    var name: String {
        switch self {
        case .continuous: "continuous"
        case .single: "single"
        case .double: "double"
        case .doubleTitle: "double-title"
        }
    }

    var symbol: String {
        switch self {
        case .continuous: "scroll"
        case .single: "doc"
        case .double: "book"
        case .doubleTitle: "book.closed"
        }
    }
}
