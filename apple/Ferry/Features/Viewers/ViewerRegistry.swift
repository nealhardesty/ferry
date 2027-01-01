import FerryCore
import SwiftUI

/// What a viewer is given: the row, the opened file (unless the viewer
/// streams), and whether to start in editing.
struct ViewerContext {
    let item: BrowseItem
    /// The file, readable. `nil` for a viewer that streams.
    let file: OpenedFile?
    let editing: Bool
    /// The file is an entry of a zip: it has no place of its own, so nothing
    /// is remembered of it.
    var isEntry = false
}

/// One viewer (SPEC §22.1): a small unit that takes a file and shows it.
struct Viewer: Identifiable {
    /// Its name in tests and logs.
    let id: String
    /// The kinds of file it shows.
    let kinds: Set<FileKind>
    /// Extensions it takes whatever their kind, and ones it leaves alone.
    var also: Set<String> = []
    var except: Set<String> = []
    /// It plays from an address and wants no file fetched first (SPEC §9.5).
    var streams = false
    /// Swiping left and right moves through the folder's files of this sort.
    var pages = false
    let make: @MainActor (ViewerContext) -> AnyView

    func takes(_ item: BrowseItem) -> Bool {
        if except.contains(item.extension) { return false }
        return also.contains(item.extension) || kinds.contains(FileKind(item))
    }
}

/// The table from file type to viewer. **Adding a format means adding one
/// viewer and one line here; nothing else changes** (SPEC §22.1). The
/// first line that takes a file shows it; a type nobody takes falls
/// through to the system's preview.
@MainActor
enum ViewerRegistry {
    static let table: [Viewer] = [
        Viewer(id: "image", kinds: [.image], except: ["gif", "svg"], pages: true) { AnyView(ImageViewer(context: $0)) },
        Viewer(id: "gif", kinds: [], also: ["gif"], pages: true) { AnyView(AnimatedImageViewer(context: $0)) },
        Viewer(id: "svg", kinds: [], also: ["svg"]) { AnyView(SVGViewer(context: $0)) },
        Viewer(id: "media", kinds: [.video, .audio], streams: true, pages: true) { AnyView(MediaViewer(context: $0)) },
        Viewer(id: "pdf", kinds: [.pdf], pages: true) { AnyView(PDFViewer(context: $0)) },
        Viewer(id: "markdown", kinds: [.markdown]) { AnyView(MarkdownViewer(context: $0)) },
        Viewer(id: "html", kinds: [.html]) { AnyView(HTMLViewer(context: $0)) },
        Viewer(id: "text", kinds: [.text, .code], except: ["rtf"]) { AnyView(TextViewer(context: $0)) },
        // Office documents and anything else the system knows.
        Viewer(id: "quicklook", kinds: Set(FileKind.allCases), pages: true) { AnyView(QuickLookViewer(context: $0)) },
    ]

    /// The viewer for a file. `onDisk`: the file is already a file on the
    /// device (an entry unpacked from a zip), so a viewer that plays from
    /// an address does not apply and the next one that takes it does.
    static func viewer(for item: BrowseItem, onDisk: Bool = false) -> Viewer {
        table.first { $0.takes(item) && !(onDisk && $0.streams) } ?? table[table.count - 1]
    }

    /// Whether a file joins the swipe through its folder.
    ///
    /// An SVG does not, though it is a picture: its viewer is the editor,
    /// whose buttons a paged view puts in the bars twice. Nor does what
    /// cannot be opened where it stands: a damaged file (SPEC §10.4), and
    /// one that is not on this device (§17.3).
    nonisolated static func pages(_ item: BrowseItem) -> Bool {
        if item.isDamaged || item.source != nil || item.isFerryInternal { return false }
        if item.extension == "svg" { return false }
        return switch FileKind(item) {
        case .image, .video, .audio, .pdf, .document, .spreadsheet, .presentation: true
        default: false
        }
    }
}
