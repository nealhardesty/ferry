import FerryCore
import SwiftUI
import UniformTypeIdentifiers

/// What a file is, as far as its name says: which icon it gets, which
/// words describe it, and which viewer opens it (SPEC §22.1).
enum FileKind: String, Sendable, CaseIterable {
    case folder
    /// A share of a server, at the top of a connection to all of them
    /// (SPEC §8.11): opened like a folder.
    case share
    case image
    case video
    case audio
    case pdf
    case markdown
    case html
    case text
    case code
    case archive
    case document
    case spreadsheet
    case presentation
    case other

    init(_ item: BrowseItem) {
        self = item.kind == .folder ? (item.isShare ? .share : .folder) : FileKind(extension: item.extension)
    }

    init(extension ext: String) {
        let ext = ext.lowercased()
        if let known = Self.table[ext] {
            self = known
            return
        }
        guard let type = UTType(filenameExtension: ext) else {
            self = .other
            return
        }
        self =
            if type.conforms(to: .image) {
                .image
            } else if type.conforms(to: .movie) || type.conforms(to: .video) {
                .video
            } else if type.conforms(to: .audio) {
                .audio
            } else if type.conforms(to: .sourceCode) || type.conforms(to: .script) {
                .code
            } else if type.conforms(to: .text) {
                .text
            } else if type.conforms(to: .archive) {
                .archive
            } else {
                .other
            }
    }

    private static let table: [String: FileKind] = {
        var table: [String: FileKind] = [:]
        func add(_ kind: FileKind, _ extensions: String) {
            for ext in extensions.split(separator: " ") { table[String(ext)] = kind }
        }
        add(.image, "png jpg jpeg heic heif gif webp tiff tif bmp svg raw dng")
        add(.video, "mp4 mov m4v mkv avi webm mpg mpeg")
        add(.audio, "mp3 m4a aac wav aiff aif flac ogg opus caf")
        add(.pdf, "pdf")
        add(.markdown, "md markdown mdown")
        add(.html, "html htm")
        add(.text, "txt text log csv tsv ini conf cfg env rtf srt vtt ics")
        add(
            .code,
            "swift rs py js ts jsx tsx json yaml yml toml xml c h cpp hpp cc m mm java kt kts go rb php sh bash zsh "
                + "fish sql css scss less lua pl r dart gradle mk cmake dockerfile gitignore gitattributes lock plist "
                + "xcconfig tex bib diff patch")
        add(.archive, "zip tar gz tgz bz2 xz 7z rar")
        add(.document, "doc docx pages odt")
        add(.spreadsheet, "xls xlsx numbers ods")
        add(.presentation, "ppt pptx key odp")
        return table
    }()

    var symbol: String {
        switch self {
        case .folder: "folder.fill"
        case .share: "externaldrive.connected.to.line.below.fill"
        case .image: "photo"
        case .video: "film"
        case .audio: "waveform"
        case .pdf: "doc.richtext"
        case .markdown: "doc.text"
        case .html: "globe"
        case .text: "doc.plaintext"
        case .code: "chevron.left.forwardslash.chevron.right"
        case .archive: "doc.zipper"
        case .document: "doc.text.fill"
        case .spreadsheet: "tablecells"
        case .presentation: "rectangle.on.rectangle.angled"
        case .other: "doc"
        }
    }

    /// A colour for the icon. Never the only thing that tells two kinds
    /// apart: the symbol differs too (SPEC §22.7).
    var tint: Color {
        switch self {
        case .folder, .share: .accentColor
        case .image: .orange
        case .video: .purple
        case .audio: .pink
        case .pdf: .red
        case .markdown, .text: .secondary
        case .html: .blue
        case .code: .teal
        case .archive: .brown
        case .document: .blue
        case .spreadsheet: .green
        case .presentation: .orange
        case .other: .secondary
        }
    }

    /// The kind in words, for Get Info and for VoiceOver.
    var name: LocalizedStringResource {
        switch self {
        case .folder: "Folder"
        case .share: "Share"
        case .image: "Image"
        case .video: "Video"
        case .audio: "Audio"
        case .pdf: "PDF document"
        case .markdown: "Markdown"
        case .html: "Web page"
        case .text: "Text"
        case .code: "Source code"
        case .archive: "Archive"
        case .document: "Document"
        case .spreadsheet: "Spreadsheet"
        case .presentation: "Presentation"
        case .other: "File"
        }
    }

    /// Whether the system can usually draw a thumbnail of it.
    var hasThumbnail: Bool {
        switch self {
        case .image, .video, .pdf, .document, .spreadsheet, .presentation: true
        default: false
        }
    }

    /// Whether it is text the editor can open (SPEC §22.1).
    var isText: Bool {
        switch self {
        case .text, .code, .markdown, .html: true
        default: false
        }
    }
}

/// Sizes, dates and counts through the system's formatters (SPEC §22.9).
enum FileFormat {
    static func size(_ bytes: UInt64?) -> String {
        guard let bytes else { return "" }
        return Int64(clamping: bytes).formatted(.byteCount(style: .file))
    }

    static func date(_ ms: Int64?) -> Date? {
        ms.map { Date(timeIntervalSince1970: Double($0) / 1000) }
    }

    /// "Today, 14:32", "Yesterday", "3 Dec 2026": short, and relative when
    /// that is clearer.
    static func when(_ ms: Int64?) -> String {
        guard let date = date(ms) else { return "" }
        return date.formatted(.dateTime.day().month(.abbreviated).year().hour().minute())
    }

    static func day(_ ms: Int64?) -> String {
        guard let date = date(ms) else { return "" }
        return date.formatted(date: .abbreviated, time: .omitted)
    }
}
