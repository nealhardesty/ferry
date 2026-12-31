import AVFoundation
import FerryCore
import Foundation
import Testing
import UIKit

@testable import Ferry

@Suite("Viewers")
@MainActor
struct ViewerTests {
    @Test(
        "Each kind of file goes to its viewer; what nobody takes goes to the system's preview",
        arguments: [
            ("Photos/Fog.png", "image"), ("Music/Harbour bell.wav", "media"), ("Timetable 2026.pdf", "pdf"),
            ("Crossing log.md", "markdown"), ("Projects/site/index.html", "html"), ("Shopping.txt", "text"),
            ("Projects/ferry/Package.swift", "text"), ("Projects/ferry/config.json", "text"),
            ("Projects/site/logo.svg", "svg"), ("Projects/site/wake.gif", "gif"), ("Charts.zip", "quicklook"),
        ])
    func registry(path: String, viewer: String) async throws {
        let core = BrowseFixture.core()
        let item = try await BrowseFixture.item(core, 1, path)
        #expect(ViewerRegistry.viewer(for: item).id == viewer)
    }

    @Test("Films and music are played from their address, never downloaded first")
    func streams() async throws {
        let core = BrowseFixture.core()
        let film = try await BrowseFixture.item(core, 2, "Films/Trailer.mov")
        #expect(ViewerRegistry.viewer(for: film).streams)
        let text = try await BrowseFixture.item(core, 1, "Shopping.txt")
        #expect(!ViewerRegistry.viewer(for: text).streams)
        #expect(ViewerRegistry.pages(film))
        #expect(!ViewerRegistry.pages(text), "text does not join the swipe: it scrolls sideways itself")
        let drawing = try await BrowseFixture.item(core, 1, "Projects/site/logo.svg")
        #expect(!ViewerRegistry.pages(drawing), "an SVG is shown by the editor, whose buttons a paged view doubles")
    }

    @Test("Every viewer has an identifier of its own")
    func uniqueIDs() {
        let ids = ViewerRegistry.table.map(\.id)
        #expect(Set(ids).count == ids.count)
        #expect(ids.last == "quicklook", "the fallback is last")
    }

    @Test("The sample image, PDF and sound are real files a viewer can open")
    func sampleContent() async throws {
        let core = BrowseFixture.core()
        let image = try await core.openFile(item: try await BrowseFixture.item(core, 1, "Photos/Fog.png")) { _ in }
        #expect(UIImage(data: try image.data()) != nil)
        let pdf = try await core.openFile(item: try await BrowseFixture.item(core, 1, "Timetable 2026.pdf")) { _ in }
        #expect(try pdf.data().starts(with: Data("%PDF".utf8)))
    }

    @Test("A zip lists a folder at a time, and one file of it opens without extracting the rest")
    func insideAZip() async throws {
        let core = BrowseFixture.core()
        let zip = BrowseFixture.place(1, "Charts.zip")
        let top = try await core.listArchive(archive: zip, inner: "")
        #expect(top.entries.map(\.name).sorted() == ["Charts", "Manifest.txt", "Readme.md"])
        #expect(top.refused == 1)
        let inner = try await core.listArchive(archive: zip, inner: "Charts")
        #expect(inner.entries.map(\.path).sorted() == ["Charts/Harbour.png", "Charts/Tides.csv"])

        let url = try await core.openArchiveEntry(archive: zip, entry: "Charts/Harbour.png")
        #expect(UIImage(data: try Data(contentsOf: url)) != nil)
        #expect(core.world.names(in: BrowseFixture.place(1, "")).contains("Charts.zip"))
        #expect(!core.world.names(in: BrowseFixture.place(1, "")).contains("Charts"), "nothing was extracted")
        await #expect(throws: FerryError.self) {
            _ = try await core.openArchiveEntry(archive: zip, entry: "Charts")
        }
    }

    @Test("A film inside a zip is shown from the unpacked file, not played from an address")
    func zipEntryViewers() async throws {
        let core = BrowseFixture.core()
        let film = try await BrowseFixture.item(core, 2, "Films/Trailer.mov")
        #expect(ViewerRegistry.viewer(for: film).id == "media")
        #expect(ViewerRegistry.viewer(for: film, onDisk: true).id == "quicklook")
        let text = try await BrowseFixture.item(core, 1, "Shopping.txt")
        #expect(ViewerRegistry.viewer(for: text, onDisk: true).id == "text")
    }

    @Test("A player registers once, renews, and gives its address back on close")
    func playback() async throws {
        let core = BrowseFixture.core()
        let item = try await BrowseFixture.item(core, 1, "Music/Harbour bell.wav")
        let session = PlaybackSession(item: item, core: core)
        await session.open()
        #expect(session.state == .ready)
        #expect(session.registrations == 1)
        await session.open()
        #expect(session.registrations == 1, "opening twice registers once")
        await session.renew()
        await session.returnedToForeground()
        #expect(session.registrations == 1, "an address that is alive is kept")
        await session.close()
        #expect(session.player.currentItem == nil)
        await session.open()
        #expect(session.registrations == 1, "a closed player stays closed")
    }

    @Test("Left, a film pauses, unless it is in the small window; closed there, it does not go on unseen")
    func leaving() async throws {
        let core = BrowseFixture.core()
        let item = try await BrowseFixture.item(core, 1, "Music/Harbour bell.wav")
        let session = PlaybackSession(item: item, core: core)
        await session.open()
        session.player.play()
        session.left()
        #expect(session.player.rate == 0)
        session.player.play()
        session.becomesSmall(true, isAway: false)
        session.left()
        #expect(session.player.rate > 0, "it goes on in the small window")
        NotificationCenter.default.post(name: .ferrySpeechStarted, object: nil)
        #expect(session.player.rate == 0, "Read Aloud and a film sound together")
        session.player.play()
        session.becomesSmall(false, isAway: false)
        #expect(session.player.rate > 0, "it came back into Ferry")
        session.becomesSmall(true, isAway: false)
        session.becomesSmall(false, isAway: true)
        #expect(session.player.rate == 0)
        await session.close()
    }

    @Test("A locked vault's file cannot be played")
    func playbackLocked() async throws {
        let core = BrowseFixture.core()
        let item = try await BrowseFixture.item(core, 7, "Passport scan.png")
        let vault = try #require(try await core.vaults().first { $0.vault.locationId == 7 })
        _ = try await core.lockVault(id: vault.vault.id)
        let session = PlaybackSession(item: item, core: core)
        await session.open()
        guard case .failed(let error) = session.state else {
            Issue.record("a locked vault's file was given an address")
            return
        }
        #expect(error.kind() == .locked)
        #expect(session.registrations == 0)
    }
}

@Suite("Markdown")
struct ViewerMarkupTests {
    @Test("Markdown's blocks become HTML")
    func blocks() {
        let html = MarkdownHTML.body(
            """
            # Crossing log

            Left at **dawn**, in *fog*.

            - rope
            - tea

            1. cast off
            2. steer

            > Mind the buoy.

            ```
            let x = 1 < 2
            ```

            ---
            """)
        #expect(html.contains("<h1>Crossing log</h1>"))
        #expect(html.contains("<p>Left at <strong>dawn</strong>, in <em>fog</em>.</p>"))
        #expect(html.contains("<ul><li>rope</li><li>tea</li></ul>"))
        #expect(html.contains("<ol><li>cast off</li><li>steer</li></ol>"))
        #expect(html.contains("<blockquote><p>Mind the buoy.</p></blockquote>"))
        #expect(html.contains("<pre><code>let x = 1 &lt; 2</code></pre>"))
        #expect(html.contains("<hr>"))
    }

    @Test("Nothing in a Markdown file becomes markup or script of its own")
    func escapes() {
        let html = MarkdownHTML.body(
            "<script>alert(1)</script>\n\n[x](javascript:alert(1)) [ok](https://example.org/a)")
        #expect(!html.contains("<script"))
        #expect(html.contains("&lt;script&gt;"))
        #expect(!html.contains("href=\"javascript"))
        #expect(html.contains("<a href=\"https://example.org/a\">ok</a>"))
        let page = MarkdownHTML.page("text", title: "a<b>.md")
        #expect(page.contains("<title>a&lt;b&gt;.md</title>"))
        #expect(page.contains("default-src 'none'"), "the page may load nothing from anywhere")
    }
}
