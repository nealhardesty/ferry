import FerryCore
import Foundation
import Testing
import UIKit

@testable import Ferry

/// A vault's picture comes as bytes and its thumbnail goes back as bytes:
/// nothing of it is written to the device (SPEC §10.5, §9.6).
@Suite("Thumbnails")
struct ThumbnailTests {
    private func picture(_ side: CGFloat, opaque: Bool) -> Data {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = opaque
        let image = UIGraphicsImageRenderer(size: CGSize(width: side, height: side), format: format).image { context in
            UIColor.systemTeal.setFill()
            context.fill(CGRect(x: 0, y: 0, width: side, height: side / 2))
        }
        return (opaque ? image.jpegData(compressionQuality: 0.9) : image.pngData()) ?? Data()
    }

    @Test("A picture given as bytes is drawn small and answered as bytes, with no file")
    func fromBytes() async throws {
        let source = picture(800, opaque: true)
        let request = ThumbnailRequest(
            locationId: 1, path: "Photo.jpg", localPath: nil, pixels: 128, memoryOnly: true, sourceBytes: source)
        let made = try #require(try await ThumbnailMakerService().make(request: request))
        #expect(made.file == nil)
        let bytes = try #require(made.bytes)
        let small = try #require(UIImage(data: bytes))
        #expect(max(small.size.width, small.size.height) <= 128)
        #expect(made.extension == "jpg")
    }

    @Test("A picture with transparency keeps it")
    func transparent() throws {
        let made = try #require(ThumbnailMakerService.drawn(from: picture(400, opaque: false), pixels: 64))
        #expect(made.extension == "png")
        #expect(made.file == nil)
    }

    @Test("Bytes that are no picture, and a request with nothing to draw from, are answered with nothing")
    func nothing() async throws {
        #expect(ThumbnailMakerService.drawn(from: Data("not a picture".utf8), pixels: 64) == nil)
        let request = ThumbnailRequest(
            locationId: 1, path: "Photo.jpg", localPath: nil, pixels: 64, memoryOnly: true, sourceBytes: nil)
        #expect(try await ThumbnailMakerService().make(request: request) == nil)
    }
}
