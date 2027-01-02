import FerryCore
import SwiftUI
import Testing
import UIKit

@testable import Ferry

/// A picture that is cut to a square wants as many dots across as the
/// square shows (SPEC §9.6, "How sharp").
@Suite("Thumbnails: sharp in medium icons")
@MainActor
struct SharpThumbnailTests {
    private func picture(_ width: Int, _ height: Int) -> Data {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let size = CGSize(width: width, height: height)
        return UIGraphicsImageRenderer(size: size, format: format).jpegData(withCompressionQuality: 0.8) {
            UIColor.orange.setFill()
            $0.fill(CGRect(origin: .zero, size: size))
        }
    }

    private func dots(_ image: UIImage?) -> [Int] {
        image.map { [Int($0.size.width * $0.scale), Int($0.size.height * $0.scale)] } ?? []
    }

    @Test("The small thumbnail of a tall picture is too little for a medium icon, and enough for a small one")
    func soft() throws {
        let shot = try #require(UIImage(data: picture(118, 256)))
        let photo = try #require(UIImage(data: picture(192, 256)))
        let square = try #require(UIImage(data: picture(256, 256)))
        #expect(FileIcon.isSoft(shot, over: 312), "a screenshot on an iPhone")
        #expect(FileIcon.isSoft(photo, over: 312), "a photo on an iPhone")
        #expect(FileIcon.isSoft(shot, over: 208), "a screenshot on an iPad")
        #expect(!FileIcon.isSoft(photo, over: 208), "a photo on an iPad")
        #expect(!FileIcon.isSoft(square, over: 208))
    }

    @Test("The large one is cut down to what fills the square, on its shorter side, and never made larger")
    func cut() throws {
        func cut(_ width: Int, _ height: Int) -> UIImage? {
            ThumbnailStore.filling(312, from: ThumbnailRef(path: nil, bytes: picture(width, height)))
        }
        #expect(dots(cut(471, 1024)) == [312, 678] || dots(cut(471, 1024)) == [312, 679])
        #expect(dots(cut(1024, 768)) == [416, 312])
        #expect(cut(1024, 102) == nil, "a panorama is shown as it is")
        #expect(ThumbnailStore.filling(312, from: ThumbnailRef(path: nil, bytes: Data("no".utf8))) == nil)
    }

    @Test("Kept in memory cut down; whole only when nobody says how large the square is")
    func kept() async throws {
        let core = BrowseFixture.core()
        let store = ThumbnailStore(core: core)
        let fog = try await BrowseFixture.item(core, 1, "Photos/Fog.png")
        #expect(dots(await store.image(for: fog, large: true, dots: 312)).min() == 312)
        #expect(dots(await store.image(for: fog, large: true)).first == 512)
        #expect(store.cached(fog, large: true, dots: 208) == nil, "each size is a picture of its own")
    }

    @Test("Where there is no large one the small one is shown")
    func noLargeOne() async throws {
        let core = BrowseFixture.core()
        let store = ThumbnailStore(core: core)
        _ = try core.world.write(
            BrowseFixture.place(2, "Photos/2026/Large.png"), content: Data(count: 5 << 20), replace: false)
        let photo = try await BrowseFixture.item(core, 2, "Photos/2026/Large.png")
        #expect(try await core.thumbnail(item: photo, large: true, priority: 1) == nil)
        #expect(dots(await store.image(for: photo, large: true, dots: 444)).first == 160)
    }

    /// A cell on screen, and whether it came to ask for the large one.
    private func asksForLarge(_ id: Int64, _ path: String, side: CGFloat) async throws -> Bool {
        let core = BrowseFixture.core()
        let services = BrowseServices(core: core, lastPlace: nil)
        await services.reloadDefinitions()
        let item = try await BrowseFixture.item(core, id, path)
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(
            rootView: FileIcon(item: item, side: side).environment(services))
        window.isHidden = false
        defer { window.isHidden = true }
        let store = services.thumbnails
        await BrowseFixture.eventually("the small one", within: .seconds(20)) {
            store.cached(item, large: false) != nil
        }
        let wanted = Int((side * window.traitCollection.displayScale).rounded(.up))
        for _ in 0..<100 where store.cached(item, large: true, dots: wanted) == nil {
            try await Task.sleep(for: .milliseconds(20))
        }
        return store.cached(item, large: true, dots: wanted) != nil
    }

    @Test(
        "A medium icon of a file on the device gets the large one; a small icon, and a file on a server or in a vault, never"
    )
    func onlyHere() async throws {
        #expect(try await asksForLarge(1, "Photos/Fog.png", side: 104))
        #expect(!(try await asksForLarge(1, "Photos/Fog.png", side: 76)))
        #expect(!(try await asksForLarge(2, "Photos/2026/Regatta.png", side: 104)), "it could cost a transfer")
        #expect(!(try await asksForLarge(7, "Passport scan.png", side: 104)))
    }
}
