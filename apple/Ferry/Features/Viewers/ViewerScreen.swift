import FerryCore
import SwiftUI

/// The viewer (SPEC §16.2): one file, by type, over the whole of its pane.
/// Swipe to the next file; a slideshow for pictures.
struct ViewerScreen: View {
    @Environment(BrowseServices.self) private var services
    @Environment(BrowsePane.self) private var pane
    @Environment(PaneDeck.self) private var deck
    @Environment(SetupSession.self) private var setup
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.horizontalSizeClass) private var sizeClass
    /// What the viewer puts over itself, by the names a pane has for it.
    static let contentsSheet = "pdf-contents"
    static let takeSheet = "pdf-take"
    static let looksSheet = "pdf-looks"
    static let sheets = Set([contentsSheet, takeSheet, looksSheet].map(AnyHashable.init))
    let request: ViewerRequest
    /// What the window's bar lies over at the foot of the pane it is in.
    let foot: CGFloat
    let close: () -> Void

    @State private var index: Int
    @State private var info: BrowseItem?
    @State private var sharing: ShareRequest?
    @State private var slideshow = false
    /// A PDF alone on the screen, after a tap on it.
    @State private var immersed = false
    @State private var showsContents = false
    @State private var showsLooks = false
    /// A pane, or a phone on its side, with little height for bars.
    @State private var isLow = false

    init(request: ViewerRequest, foot: CGFloat = 0, close: @escaping () -> Void) {
        self.request = request
        self.foot = foot
        self.close = close
        _index = State(initialValue: request.index)
    }

    private var chrome: ViewerChrome { pane.chrome }
    /// The PDF on screen, once its page has made its reader.
    private var reader: PDFReader? { chrome.readers[item] }
    private var hasSound: Bool { [.video, .audio].contains(FileKind(item)) }
    private var isPDF: Bool { FileKind(item) == .pdf }
    private var item: BrowseItem { request.items[min(index, request.items.count - 1)] }

    var body: some View {
        NavigationStack {
            Group {
                if request.items.count > 1 {
                    ViewerPager(
                        count: request.items.count, index: $index, animated: !reduceMotion, isHeld: chrome.holdsClose
                    ) { offset in
                        ViewerPage(item: request.items[offset], editing: false, archive: request.archive)
                            .environment(services).environment(pane).environment(deck).environment(chrome)
                            .environment(\.scenePhase, scenePhase)
                            .environment(\.horizontalSizeClass, sizeClass)
                            .tint(setup.settings.accent)
                    }
                    .ignoresSafeArea(edges: .bottom)
                } else {
                    ViewerPage(item: item, editing: request.editing, archive: request.archive)
                }
            }
            .navigationTitle(Text(verbatim: item.name))
            .background {
                // Beside the pages of a PDF too, past the safe area.
                if let reader, reader.state == .ready {
                    Color(uiColor: reader.paper.ground).ignoresSafeArea()
                }
            }
            .navigationSubtitle(subtitle)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") {
                        // An editor with unsaved changes asks first.
                        if chrome.holdsClose { chrome.closeRequested = true } else { close() }
                    }
                    .keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier("viewer.done")
                }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    if request.items.count > 1, FileKind(item) == .image {
                        Button {
                            slideshow.toggle()
                        } label: {
                            Label(slideshow ? "Stop Slideshow" : "Slideshow", systemImage: slideshow ? "pause" : "play")
                        }
                        .accessibilityIdentifier("viewer.slideshow")
                    }
                    // Two can play at once: each has a way to be silent.
                    if hasSound, deck.hasTwo || chrome.isSilent {
                        Button {
                            chrome.isSilent.toggle()
                        } label: {
                            Label(
                                chrome.isSilent ? "Sound On" : "Sound Off",
                                systemImage: chrome.isSilent ? "speaker.slash.fill" : "speaker.wave.2.fill")
                        }
                        .accessibilityIdentifier("viewer.sound")
                    }
                    if let reader, reader.state == .ready {
                        Button {
                            showsContents = true
                        } label: {
                            Label("Contents", systemImage: "list.bullet")
                        }
                        .accessibilityIdentifier("viewer.pdf.contents")
                        Button {
                            showsLooks = true
                        } label: {
                            Label("Reading Options", systemImage: "textformat.size")
                        }
                        .accessibilityIdentifier("viewer.pdf.looks")
                    }
                    // An entry of a zip has no place of its own to share or
                    // describe until it is extracted.
                    if request.archive == nil || isPDF {
                        Menu {
                            if let reader, reader.state == .ready { PDFMenuItems(reader: reader, pane: pane) }
                            if isPDF, request.items.count > 1 { otherFiles }
                            if request.archive == nil {
                                Button {
                                    sharing = ShareRequest(items: [item])
                                } label: {
                                    Label("Share…", systemImage: "square.and.arrow.up")
                                }
                                Button {
                                    info = item
                                } label: {
                                    Label("Get Info", systemImage: "info.circle")
                                }
                                Section { PaneMenuItems(pane: pane) }
                            }
                        } label: {
                            Label("More", systemImage: "ellipsis.circle")
                        }
                        .accessibilityIdentifier("viewer.more")
                    }
                }
            }
            .overlay(alignment: .bottom) {
                if let reader, let peek = reader.peek {
                    PDFPeekCard(reader: reader, peek: peek, pane: pane)
                        .modifier(PDFOnPaper(reader: reader))
                        .padding(.bottom, reader.footRoom)
                        .transition(reduceMotion ? .opacity : .scale(scale: 0.92).combined(with: .opacity))
                }
            }
            .animation(.easeOut(duration: 0.18), value: reader?.peek)
            .toolbar(immersed ? .hidden : .automatic, for: .navigationBar)
            // The bar lies on the ground of the pages.
            .toolbarColorScheme(
                reader?.state == .ready ? reader?.paper.scheme : nil, for: .navigationBar
            )
            .statusBarHidden(immersed)
            .safeAreaInset(edge: .top, spacing: 0) {
                if let reader, reader.isFinding { PDFFindBar(reader: reader).modifier(PDFOnPaper(reader: reader)) }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) { atTheFoot }
            .onGeometryChange(for: Bool.self) {
                $0.size.height < 480
            } action: {
                // Not for the keyboard of a question.
                if reader?.isAskingPage != true { isLow = $0 }
            }
            .keepsClear(foot: foot, unseen: pane.sheet != nil)
        }
        .environment(chrome)
        // Only the file on screen is being read, not the ones beside it that
        // a swipe would bring.
        .onChange(of: reader?.state == .ready ? reader.map(ObjectIdentifier.init) : nil, initial: true) { old, new in
            guard old != new || new != nil else { return }
            for other in chrome.readers.values where other !== reader { other.endReading() }
            guard new != nil, let reader else { return }
            hear(reader, for: chrome)
            reader.beginReading()
            reader.canvas.tapped = {
                if reader.peek != nil { return reader.peek = nil }
                // With VoiceOver a bar that is away cannot be found again.
                guard !UIAccessibility.isVoiceOverRunning, !reader.isFinding else { return }
                immerse(!immersed)
            }
        }
        .onChange(of: index) {
            immerse(false)
            chrome.used()
        }
        .onChange(of: reader?.isFinding == true) { _, finding in if finding { immerse(false) } }
        .onDisappear {
            for reader in chrome.readers.values { reader.endReading() }
            immerse(false)
        }
        .paneSheet(Self.contentsSheet, isPresented: $showsContents) {
            if let reader {
                PDFContentsView(pane: pane, reader: reader) { showsContents = false }
                    .modifier(PDFSheetOnPaper(reader: reader, pane: pane))
            }
        }
        .paneSheet(
            Self.takeSheet,
            isPresented: Binding(get: { reader?.isTaking ?? false }, set: { reader?.isTaking = $0 })
        ) {
            if let reader {
                PDFTakePagesView(reader: reader, pane: pane) { reader.isTaking = false }
                    .modifier(PDFSheetOnPaper(reader: reader, pane: pane))
            }
        }
        .errorAlert(
            "Could Not Open the Notes",
            error: Binding(get: { reader?.notesFailed }, set: { reader?.notesFailed = $0 })
        )
        .paneSheet(Self.looksSheet, isPresented: $showsLooks) {
            if let reader {
                PDFLooksView(reader: reader) { showsLooks = false }
                    .modifier(PDFSheetOnPaper(reader: reader, pane: pane))
            }
        }
        .onAppear {
            chrome.used = use(services)
            chrome.isSilent = false
            chrome.animations = [:]
            chrome.readers = [:]
            chrome.close = {
                // Something else was asked for in its place.
                if let next = chrome.afterClose {
                    chrome.afterClose = nil
                    next()
                } else {
                    close()
                }
            }
        }
        .sheet(item: $info) { InfoSheet(item: $0) }
        .sheet(item: $sharing) { ShareSheet(request: $0) }
        .task(id: slideshow) {
            guard slideshow else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(4))
                guard !Task.isCancelled else { return }
                guard let next = nextPicture else { return slideshow = false }
                index = next
            }
        }
        .accessibilityIdentifier("viewer.screen")
    }

    /// Tells that the file is in use. The pane keeps it, and so may the
    /// next file's screen: it holds nothing itself.
    private func use(_ services: BrowseServices) -> () -> Void {
        let request = request
        return { [weak services] in services?.used(request) }
    }

    /// A page turned by a key or by VoiceOver is use too, where there is no
    /// touch. The pane has the reader, which does not hold the pane.
    private func hear(_ reader: PDFReader, for chrome: ViewerChrome) {
        reader.used = { [weak chrome] in chrome?.used() }
    }

    private func immerse(_ on: Bool) {
        guard on != immersed else { return }
        withAnimation(reduceMotion ? nil : .default) { immersed = on }
        pane.hidesBar = on
    }

    /// A swipe turns the pages of a PDF in some of its layouts: the files
    /// beside it are always reached from here too (SPEC §22.10).
    private var otherFiles: some View {
        Section {
            Button {
                index += 1
            } label: {
                Label("Next File", systemImage: "chevron.right.2")
            }
            .disabled(index + 1 >= request.items.count)
            Button {
                index -= 1
            } label: {
                Label("Previous File", systemImage: "chevron.left.2")
            }
            .disabled(index == 0)
        }
    }

    /// The slideshow goes from picture to picture, past what is none.
    private var nextPicture: Int? {
        let count = request.items.count
        return (1...count).map { (index + $0) % count }.first { FileKind(request.items[$0]) == .image }
    }

    /// A PDF counts its pages as well: there the number says that it is of
    /// the files.
    private var subtitle: Text {
        guard request.items.count > 1 else { return Text(verbatim: "") }
        if isPDF { return Text("File \(index + 1) of \(request.items.count)") }
        return hasSound ? position : Text(verbatim: "")
    }

    /// Which file of how many this is.
    private var position: Text { Text("\(index + 1) of \(request.items.count)") }

    /// All that stands at the viewer's foot: the button of an animation,
    /// and which file of how many this is. A player has the bar that moves
    /// through it there, and the number stands under its name instead.
    @ViewBuilder
    private var atTheFoot: some View {
        let moving = chrome.animations[item]
        if let reader, reader.state == .ready {
            PDFFoot(reader: reader, isAlone: immersed, isLow: isLow)
                .modifier(PDFOnPaper(reader: reader))
        } else if moving != nil || (request.items.count > 1 && !hasSound && !isPDF) {
            VStack(spacing: 8) {
                if let moving {
                    Button {
                        chrome.animations[item] = !moving
                    } label: {
                        Label(moving ? "Pause" : "Play", systemImage: moving ? "pause.fill" : "play.fill")
                            .labelStyle(.iconOnly)
                            .font(.title3)
                            .frame(width: 48, height: 48)
                            .background(.thinMaterial, in: .circle)
                            .contentShape(.circle)
                    }
                    .accessibilityIdentifier("viewer.gif.play")
                }
                if request.items.count > 1 {
                    position
                        .font(.footnote.weight(.medium))
                        .monospacedDigit()
                        .padding(.horizontal, 12)
                        .padding(.vertical, 6)
                        .background(.thinMaterial, in: .capsule)
                        .accessibilityIdentifier("viewer.position")
                }
            }
            .padding(.bottom, 6)
        }
    }
}

/// One file in the viewer: fetched if its viewer needs it on hand, with
/// how far that has got, then shown; or the reason it could not be.
struct ViewerPage: View {
    @Environment(BrowseServices.self) private var services
    let item: BrowseItem
    let editing: Bool
    /// The zip the item is an entry of, if it is one.
    var archive: ItemPlace?

    @State private var file: OpenedFile?
    @State private var fraction = 0.0
    @State private var failure: FerryError?
    @State private var attempt = 0

    var body: some View {
        let viewer = ViewerRegistry.viewer(for: item, onDisk: archive != nil)
        Group {
            if viewer.streams {
                viewer.make(ViewerContext(item: item, file: nil, editing: editing))
            } else if let file {
                viewer.make(ViewerContext(item: item, file: file, editing: editing, isEntry: archive != nil))
            } else if let failure {
                ErrorState(title: "Could not open “\(item.name)”", error: failure) {
                    self.failure = nil
                    attempt += 1
                }
            } else {
                VStack(spacing: 14) {
                    KindIcon(kind: FileKind(item), side: 64)
                    ProgressView(value: fraction)
                        .frame(maxWidth: 200)
                        .accessibilityLabel(Text("Opening"))
                    Text(verbatim: FileFormat.size(item.size))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .accessibilityIdentifier("viewer.opening")
            }
        }
        .task(id: attempt) {
            guard !viewer.streams, file == nil else { return }
            do {
                if let archive {
                    let url = try await services.core.openArchiveEntry(archive: archive, entry: item.path)
                    file = OpenedFile(item: item, content: .file(url), inPlace: false, seen: FileStamp(item))
                } else {
                    file = try await services.core.openFile(item: item) { part in
                        Task { @MainActor in fraction = part }
                    }
                }
            } catch let error as FerryError {
                failure = error
            } catch is CancellationError {
            } catch {
                failure = .unexpected(error)
            }
        }
        .onDisappear {
            if let file, archive == nil {
                let core = services.core
                Task { await core.closeFile(file) }
            }
        }
        // A container with the viewer's name. Without `.contain` the name
        // would be given to every element inside, over their own.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("viewer.\(viewer.id)")
    }
}
