import CryptoKit
import FerryCore
import SwiftUI
import UIKit

/// The pictures in Continue Reading: the page each document was left at.
/// They are in the cache, which the system may empty, and never of anything
/// in a vault or a zip (SPEC §22.10).
enum ReadingPictures {
    /// As long as the longer side of what is shown, for the sharpest screen.
    static let side = 240

    /// How many documents Continue Reading shows.
    static let listed: UInt32 = 6

    static var folder: URL { URL.cachesDirectory.appending(path: "reading", directoryHint: .isDirectory) }

    /// A name that says nothing of the file.
    static func url(_ place: ItemPlace, in folder: URL = Self.folder) -> URL {
        let name = SHA256.hash(data: Data("\(place.locationId)/\(place.path)".utf8))
        return folder.appending(path: name.map { String(format: "%02x", $0) }.joined() + ".jpg")
    }

    @concurrent
    static func keep(_ picture: CGImage, of place: ItemPlace, in folder: URL = Self.folder) async {
        guard let data = UIImage(cgImage: picture).jpegData(compressionQuality: 0.8) else { return }
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try? data.write(to: url(place, in: folder), options: [.atomic, .completeFileProtection])
    }

    @concurrent
    static func picture(of place: ItemPlace, in folder: URL = Self.folder) async -> UIImage? {
        guard let data = try? Data(contentsOf: url(place, in: folder)) else { return nil }
        return UIImage(data: data)
    }

    /// Only those of documents that are still listed stay.
    @concurrent
    static func forget(but places: [ItemPlace], in folder: URL = Self.folder) async {
        let kept = Set(places.map { url($0, in: folder).lastPathComponent })
        let there = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        for name in there where !kept.contains(name) {
            try? FileManager.default.removeItem(at: folder.appending(path: name))
        }
    }
}

/// Tells the rows that a picture has been made: it is, only once the viewer
/// has closed over them.
@MainActor
@Observable
final class ReadingPicturesNews {
    static let shared = ReadingPicturesNews()
    private(set) var version = 0
    func tell() { version += 1 }
}

/// A document under way: the page it was left at, and how far that is.
struct ReadingUnderWayRow: View {
    let one: ReadingUnderWay
    let location: String
    @State private var picture: UIImage?
    @Environment(\.dynamicTypeSize) private var typeSize

    static func percent(_ one: ReadingUnderWay) -> Int {
        // Never "100 %": it is not finished.
        min(max(Int((Double(one.page + 1) / Double(max(one.pages, 1)) * 100).rounded()), 1), 99)
    }

    var body: some View {
        HStack(spacing: 14) {
            Group {
                if let picture {
                    Image(uiImage: picture).resizable().scaledToFit()
                        .border(.separator, width: 1)
                } else {
                    KindIcon(kind: .pdf, side: 44)
                }
            }
            .frame(width: 52, height: 70)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: FileNames.name(of: one.path)).foregroundStyle(.primary)
                    .lineLimit(typeSize.isAccessibilitySize ? nil : 2)
                Text("Page \(Int(one.page) + 1) of \(Int(one.pages))").font(.footnote).monospacedDigit()
                    .foregroundStyle(.secondary)
                ProgressView(value: Double(one.page + 1), total: Double(max(one.pages, 1)))
                    .accessibilityLabel(Text(verbatim: "\(Self.percent(one)) %"))
                    .accessibilityValue(Text(verbatim: ""))
                Text(verbatim: location).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        .task(id: ReadingPicturesNews.shared.version) { await look() }
        .task(id: one) { await look() }
    }

    private func look() async {
        picture = await ReadingPictures.picture(of: ItemPlace(locationId: one.locationId, path: one.path))
    }
}
