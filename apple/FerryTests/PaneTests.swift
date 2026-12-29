import Testing

@testable import Ferry

/// Which screen a pane of Browse ends at: whether a folder's screen that
/// is told it has gone really has (SPEC §27, 2026-12-28).
@MainActor
@Suite("A pane of Browse")
struct PaneTests {
    private let top = FolderRef(locationId: 1, path: "", locationName: "Phone")

    @Test("A folder is on top until something else is")
    func endsAt() {
        let pane = BrowsePane()
        #expect(!pane.endsAt(top), "nothing is open")
        pane.show(top)
        #expect(pane.endsAt(top))

        let films = top.child("Films")
        pane.push(.folder(films))
        #expect(pane.endsAt(films) && !pane.endsAt(top), "the folder above is covered")

        pane.push(.archive(ArchiveRef(archive: films.child("a.zip").place, inner: "", title: "a.zip")))
        #expect(!pane.endsAt(films), "a zip is opened over it")

        pane.path.removeLast(2)
        #expect(pane.endsAt(top) && !pane.endsAt(films), "back, and the folder that was left is gone")

        pane.show(FolderRef(locationId: 2, path: "", locationName: "NAS"))
        #expect(!pane.endsAt(top), "another location")
    }
}
