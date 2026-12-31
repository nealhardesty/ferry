import FerryCore
import PDFKit
import SwiftUI
import UniformTypeIdentifiers

/// Some of a document's pages, by their numbers.
enum PDFPageRange {
    /// "3, 8–12" as pages counted from 0, in the order given and each once;
    /// `nil` when it says something else, or a page there is not.
    static func pages(_ text: String, count: Int) -> [Int]? {
        var pages: [Int] = []
        var seen: Set<Int> = []
        for part in text.split(whereSeparator: { ",;،、".contains($0) }) {
            let ends = part.split(omittingEmptySubsequences: false, whereSeparator: { "-–—".contains($0) })
                .map { Int($0.trimmingCharacters(in: .whitespaces)) }
            guard (1...2).contains(ends.count), let first = ends[0], let last = ends[ends.count - 1],
                first >= 1, last >= first, last <= count
            else { return nil }
            for page in first...last where seen.insert(page).inserted { pages.append(page - 1) }
        }
        return pages.isEmpty ? nil : pages
    }

    static func words(_ pages: [Int]) -> String {
        guard let first = pages.first, let last = pages.last else { return "" }
        return first == last ? "\(first + 1)" : "\(first + 1)–\(last + 1)"
    }
}

/// Save, print or copy some of the pages (SPEC §22.10). The document itself
/// is not changed: what is saved is a file of its own.
struct PDFTakePagesView: View {
    @Environment(BrowseServices.self) private var services
    @Environment(PaneDeck.self) private var deck
    let reader: PDFReader
    let pane: BrowsePane
    let close: () -> Void

    @State private var numbers = ""
    @State private var marked: TextSelection?
    @FocusState private var isTyping: Bool
    @State private var name = ""
    @State private var toOther = false
    @State private var canSave = true
    @State private var isWorking = false
    @State private var failure: FerryError?
    @State private var saved: BrowseItem?
    @State private var wasCopied = false

    private var pages: [Int]? { PDFPageRange.pages(numbers, count: reader.count) }
    private var here: ItemPlace? {
        reader.canRemember
            ? ItemPlace(locationId: reader.item.locationId, path: FileNames.parent(of: reader.item.path)) : nil
    }
    private var other: FolderRef? {
        let folder = PaneCarry(deck: deck, pane: pane, services: services).folder
        return folder?.place == here ? nil : folder
    }
    private var target: ItemPlace? { toOther || !canSave ? other?.place : here }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    LabeledContent("Pages") {
                        TextField("Pages", text: $numbers, selection: $marked)
                            .focused($isTyping)
                            // What is typed takes the place of what is there.
                            .onChange(of: isTyping) { _, now in
                                if now { marked = TextSelection(range: numbers.startIndex..<numbers.endIndex) }
                            }
                            .multilineTextAlignment(.trailing)
                            .keyboardType(.numbersAndPunctuation)
                            .accessibilityIdentifier("pdf.take.pages")
                    }
                } footer: {
                    if pages == nil {
                        Text("Pages from 1 to \(reader.count), for example 3, 8–12.").foregroundStyle(.red)
                    } else {
                        Text("Pages from 1 to \(reader.count), for example 3, 8–12.")
                    }
                }
                if reader.may(.save), target != nil || other != nil {
                    save
                }
                Section {
                    if reader.may(.print), UIPrintInteractionController.isPrintingAvailable {
                        Button("Print…") { Task { await printPages() } }
                            .accessibilityIdentifier("pdf.take.print")
                    }
                    if reader.may(.copy) {
                        Button(wasCopied ? "Copied" : "Copy as a Picture") { Task { await copy() } }
                            .disabled(pages?.count != 1)
                            .accessibilityIdentifier("pdf.take.copy")
                    }
                } footer: {
                    if !reader.may(.save) || !reader.may(.print) || !reader.may(.copy) {
                        Text("Who made this document does not allow everything with it.")
                    }
                }
                .disabled(pages == nil || isWorking)
            }
            .navigationTitle("Save or Print Pages")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done", action: close).accessibilityIdentifier("pdf.take.done")
                }
            }
            .errorAlert("Could Not Save the Pages", error: $failure)
        }
        .task {
            numbers = PDFPageRange.words(reader.shownPages)
            name = suggested
            if let here {
                canSave = await services.core.isWritable(locationId: here.locationId)
            } else {
                canSave = false
            }
        }
        .onChange(of: numbers) { old, _ in
            wasCopied = false
            saved = nil
            let before = PDFPageRange.pages(old, count: reader.count) ?? reader.shownPages
            if name.isEmpty || name == suggested(before) { name = suggested }
        }
    }

    private var suggested: String { suggested(pages ?? reader.shownPages) }
    private func suggested(_ pages: [Int]) -> String {
        FileNames.split(reader.item.name).stem + " p" + PDFPageRange.words(pages)
    }

    private var save: some View {
        Section {
            LabeledContent("Name") {
                TextField("Name", text: $name).multilineTextAlignment(.trailing)
                    .accessibilityIdentifier("pdf.take.name")
            }
            if let other, here != nil, canSave {
                Picker("Save In", selection: $toOther) {
                    Text("Beside the document").tag(false)
                    Text(verbatim: other.title).tag(true)
                }
            }
            if let saved {
                Label("Saved as “\(saved.name)”", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
                    .accessibilityIdentifier("pdf.take.saved")
            }
            Button("Save as a New PDF") { Task { await savePages() } }
                .disabled(
                    pages == nil || name.trimmingCharacters(in: .whitespaces).isEmpty || isWorking || saved != nil
                )
                .accessibilityIdentifier("pdf.take.save")
        } footer: {
            if reader.askedForPassword {
                Text("The document you are reading is not changed. The new one opens without a password.")
            } else {
                Text("The document you are reading is not changed.")
            }
        }
    }

    private func savePages() async {
        guard let pages, let target else { return }
        isWorking = true
        defer { isWorking = false }
        guard let made = await reader.document(of: pages) else {
            failure = .unexpected(CocoaError(.fileWriteUnknown))
            return
        }
        let plain = name.trimmingCharacters(in: .whitespaces)
        let file = plain.lowercased().hasSuffix(".pdf") ? plain : plain + ".pdf"
        do {
            // Refused when the name is taken: nothing is written over.
            saved = try await services.core.createFile(
                locationId: target.locationId, folder: target.path, name: file, content: made)
        } catch let error as FerryError {
            failure = error
        } catch {
            failure = .unexpected(error)
        }
    }

    private func printPages() async {
        guard let pages else { return }
        isWorking = true
        defer { isWorking = false }
        guard let made = await reader.document(of: pages) else { return }
        let info = UIPrintInfo.printInfo()
        // It is seen on the printer and on the way there.
        info.jobName = reader.isPrivate ? "Ferry" : reader.item.name
        info.outputType = .general
        PDFPrinting.show(made, info, of: reader)
    }

    private func copy() async {
        guard let page = pages?.first, let picture = await reader.images?.large(of: page) else { return }
        // Not to the person's other devices, when it is out of a vault.
        guard let data = UIImage(cgImage: picture).pngData() else { return }
        UIPasteboard.general.setItems(
            [[UTType.png.identifier: data]], options: reader.isPrivate ? [.localOnly: true] : [:])
        wasCopied = true
        UIAccessibility.post(notification: .announcement, argument: String(localized: "Copied"))
    }
}

/// The system's sheet for printing. It is none of Ferry's own, so closing a
/// pane's sheets does not close it: a vault that locks does so here.
@MainActor
enum PDFPrinting {
    private static weak var reader: PDFReader?

    static func show(_ pages: Data, _ info: UIPrintInfo, of reader: PDFReader) {
        let printer = UIPrintInteractionController.shared
        printer.printInfo = info
        printer.printingItem = pages
        Self.reader = reader
        printer.present(animated: true) { printer, _, _ in
            printer.printingItem = nil
            Self.reader = nil
        }
    }

    static func close(of reader: PDFReader) {
        guard Self.reader === reader else { return }
        Self.reader = nil
        let printer = UIPrintInteractionController.shared
        printer.dismiss(animated: false)
        printer.printingItem = nil
    }
}

/// A short look at where a link leads (SPEC §22.10), without going there.
struct PDFPeek: Identifiable, Equatable {
    let id = UUID()
    let page: Int
    /// How far down the page the link points, from 0 at the top to 1.
    let part: CGFloat
}

struct PDFPeekCard: View {
    @Environment(\.displayScale) private var displayScale
    @Environment(BrowseServices.self) private var services
    let reader: PDFReader
    let peek: PDFPeek
    let pane: BrowsePane
    @State private var picture: CGImage?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            GeometryReader { room in
                if let picture {
                    let height = room.size.width * CGFloat(picture.height) / CGFloat(max(picture.width, 1))
                    let most = max(height - room.size.height, 0)
                    Image(decorative: picture, scale: 1).resizable()
                        .frame(width: room.size.width, height: height)
                        .offset(y: -min(max(height * peek.part - 12, 0), most))
                }
            }
            .frame(minHeight: 90, maxHeight: 220)
            .background(.white)
            .clipShape(.rect(cornerRadius: 10))
            .accessibilityHidden(true)
            HStack {
                VStack(alignment: .leading) {
                    Text("Page \(peek.page + 1)").font(.footnote.weight(.semibold))
                    if let title = reader.chapter(at: peek.page)?.title, !title.isEmpty {
                        Text(verbatim: title).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                Spacer()
                Button("Go There") {
                    reader.peek = nil
                    reader.jump(to: peek.page)
                }
                .accessibilityIdentifier("viewer.pdf.peek.go")
                if reader.canRemember {
                    Button {
                        reader.peek = nil
                        PDFOtherPane(services: services, pane: pane).show(reader, page: peek.page)
                    } label: {
                        Label("Open in the Other Pane", systemImage: "rectangle.split.2x1").labelStyle(.iconOnly)
                            .frame(minWidth: 36, minHeight: 32)
                    }
                    .accessibilityIdentifier("viewer.pdf.peek.pane")
                }
                Button {
                    reader.peek = nil
                } label: {
                    Label("Close", systemImage: "xmark").labelStyle(.iconOnly).frame(minWidth: 36, minHeight: 32)
                }
                .accessibilityIdentifier("viewer.pdf.peek.close")
            }
            .buttonStyle(.bordered)
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
        }
        .padding(14)
        .frame(maxWidth: 460)
        .background(.regularMaterial, in: .rect(cornerRadius: 20))
        .shadow(color: .black.opacity(0.2), radius: 14, y: 4)
        .padding(12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("viewer.pdf.peek")
        .task(id: peek.id) { picture = await reader.images?.large(of: peek.page, side: Int(620 * displayScale)) }
    }
}

/// The same document, or notes on it, beside it (SPEC §22.10).
@MainActor
struct PDFOtherPane {
    let services: BrowseServices
    let pane: BrowsePane

    func show(_ reader: PDFReader, page: Int) {
        PDFReader.opensAt[ItemPlace(locationId: reader.item.locationId, path: reader.item.path)] = page
        open(reader.item)
    }

    private func open(_ item: BrowseItem, editing: Bool = false) {
        PaneMoves(deck: services.deck).showTwo(from: pane) { other in
            other.viewer = ViewerRequest(items: [item], index: 0, editing: editing)
        }
    }

    static func notesName(of name: String) -> String {
        FileNames.split(name).stem + " " + String(localized: "notes") + ".md"
    }

    /// A text file beside the document, made when it is first asked for.
    func notes(on reader: PDFReader) async throws {
        let folder = FileNames.parent(of: reader.item.path)
        let name = Self.notesName(of: reader.item.name)
        let core = services.core
        let path = folder.isEmpty ? name : folder + "/" + name
        if let there = try? await core.stat(locationId: reader.item.locationId, path: path) {
            open(LiveBrowse.item(there, locationId: reader.item.locationId), editing: true)
        } else {
            open(
                try await core.createFile(
                    locationId: reader.item.locationId, folder: folder, name: name,
                    content: Data("# \(FileNames.split(reader.item.name).stem)\n\n".utf8)), editing: true)
        }
    }
}

extension View {
    /// What went wrong, and what can be done about it.
    func errorAlert(_ title: LocalizedStringKey, error: Binding<FerryError?>) -> some View {
        alert(
            title,
            isPresented: Binding(get: { error.wrappedValue != nil }, set: { if !$0 { error.wrappedValue = nil } }),
            presenting: error.wrappedValue
        ) { _ in
            Button("OK", role: .cancel) {}
        } message: { failure in
            Text(verbatim: "\(String(localized: failure.headline)) \(String(localized: failure.advice))")
        }
    }
}
