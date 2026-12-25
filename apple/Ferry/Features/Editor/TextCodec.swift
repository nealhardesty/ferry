import Foundation

/// How a text file was written, so it can be written back the same way
/// (SPEC §22.2: "The file's line endings and encoding are preserved").
struct TextFormat: Equatable, Sendable {
    enum LineEnding: String, Sendable {
        case lf = "\n"
        case crlf = "\r\n"
        case cr = "\r"
    }

    var encoding: String.Encoding = .utf8
    /// A byte-order mark to put back at the front.
    var bom: [UInt8] = []
    var lineEnding = LineEnding.lf
}

/// Reads and writes text: UTF-8 is assumed, UTF-16 is detected by its
/// byte-order mark, and bytes that are not UTF-8 are read as Latin-1,
/// which never fails and loses nothing (SPEC §22.2).
enum TextCodec {
    /// The text with `\n` line endings, and how to write it back.
    static func decode(_ data: Data) -> (text: String, format: TextFormat) {
        var format = TextFormat()
        var body = data
        if data.starts(with: [0xEF, 0xBB, 0xBF]) {
            format.bom = [0xEF, 0xBB, 0xBF]
            body = data.dropFirst(3)
        } else if data.starts(with: [0xFF, 0xFE]) {
            format.encoding = .utf16LittleEndian
            format.bom = [0xFF, 0xFE]
            body = data.dropFirst(2)
        } else if data.starts(with: [0xFE, 0xFF]) {
            format.encoding = .utf16BigEndian
            format.bom = [0xFE, 0xFF]
            body = data.dropFirst(2)
        }
        var text: String
        if let decoded = String(data: body, encoding: format.encoding) {
            text = decoded
        } else {
            format.encoding = .isoLatin1
            text = String(data: body, encoding: .isoLatin1) ?? ""
        }
        if text.contains("\r\n") {
            format.lineEnding = .crlf
            text = text.replacingOccurrences(of: "\r\n", with: "\n")
        } else if text.contains("\r") {
            format.lineEnding = .cr
            text = text.replacingOccurrences(of: "\r", with: "\n")
        }
        return (text, format)
    }

    static func encode(_ text: String, as format: TextFormat) -> Data {
        var written = text
        if format.lineEnding != .lf {
            written = written.replacingOccurrences(of: "\n", with: format.lineEnding.rawValue)
        }
        // Text typed into a Latin-1 file may not fit it; UTF-8 always does.
        let body = written.data(using: format.encoding) ?? Data(written.utf8)
        return Data(format.bom) + body
    }

    /// Whether bytes look like text at all: no NUL in the first few
    /// thousand, unless it is UTF-16.
    static func looksLikeText(_ data: Data) -> Bool {
        if data.starts(with: [0xFF, 0xFE]) || data.starts(with: [0xFE, 0xFF]) { return true }
        return !data.prefix(8192).contains(0)
    }
}
