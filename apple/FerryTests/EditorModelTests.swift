import FerryCore
import Foundation
import Testing

@testable import Ferry

@Suite("Text as the editor reads and writes it")
struct EditorCodecTests {
    @Test("Plain UTF-8 goes in and comes out byte for byte")
    func utf8() {
        let data = Data("Rope, 20 m\nBrass polish — two tins\n".utf8)
        let decoded = TextCodec.decode(data)
        #expect(decoded.format == TextFormat())
        #expect(TextCodec.encode(decoded.text, as: decoded.format) == data)
    }

    @Test("A byte-order mark and Windows line endings are kept, and hidden from the editor")
    func bomAndCRLF() {
        let data = Data([0xEF, 0xBB, 0xBF]) + Data("one\r\ntwo\r\n".utf8)
        let decoded = TextCodec.decode(data)
        #expect(decoded.text == "one\ntwo\n")
        #expect(decoded.format.lineEnding == .crlf)
        #expect(decoded.format.bom == [0xEF, 0xBB, 0xBF])
        #expect(TextCodec.encode(decoded.text, as: decoded.format) == data)
        // A line added in the editor gets the file's ending.
        let more = TextCodec.encode(decoded.text + "three\n", as: decoded.format)
        #expect(more == data + Data("three\r\n".utf8))
    }

    @Test("UTF-16 and old Mac line endings survive a round trip")
    func utf16() throws {
        let body = try #require("tide\rtable\r".data(using: .utf16LittleEndian))
        let data = Data([0xFF, 0xFE]) + body
        let decoded = TextCodec.decode(data)
        #expect(decoded.text == "tide\ntable\n")
        #expect(decoded.format.encoding == .utf16LittleEndian)
        #expect(decoded.format.lineEnding == .cr)
        #expect(TextCodec.encode(decoded.text, as: decoded.format) == data)
    }

    @Test("Bytes that are not UTF-8 are read as Latin-1 and written back unchanged")
    func latin1() {
        let data = Data([0x63, 0x61, 0x66, 0xE9, 0x0A])
        let decoded = TextCodec.decode(data)
        #expect(decoded.text == "café\n")
        #expect(decoded.format.encoding == .isoLatin1)
        #expect(TextCodec.encode(decoded.text, as: decoded.format) == data)
    }

    @Test("Binary data is told apart from text")
    func binary() {
        #expect(TextCodec.looksLikeText(Data("plain\n".utf8)))
        #expect(!TextCodec.looksLikeText(Data([0x89, 0x50, 0x4E, 0x47, 0x00, 0x00, 0x01])))
    }
}

@Suite("The editor's model")
@MainActor
struct EditorModelTests {
    private func open(_ core: PreviewCore, _ location: Int64, _ path: String) async throws -> EditorModel {
        let item = try await BrowseFixture.item(core, location, path)
        let file = try await core.openFile(item: item) { _ in }
        let model = EditorModel(file: file, core: core)
        model.load()
        return model
    }

    @Test("A file opens read-only and clean; typing makes it dirty; saving writes it back")
    func editAndSave() async throws {
        let core = BrowseFixture.core()
        let model = try await open(core, 1, "Shopping.txt")
        #expect(model.loaded)
        #expect(model.canEdit)
        #expect(!model.isEditing)
        #expect(!model.isDirty)
        #expect(model.text == "Rope, 20 m\nBrass polish\nTea\n")
        #expect(model.lineCount == 4)

        model.isEditing = true
        model.text += "Lamp oil\n"
        #expect(model.isDirty)
        #expect(await model.save())
        #expect(!model.isDirty)
        #expect(model.saveState == .idle)
        #expect(model.savedAs == nil)
        #expect(
            core.world.node(BrowseFixture.place(1, "Shopping.txt"))?.content
                == Data("Rope, 20 m\nBrass polish\nTea\nLamp oil\n".utf8))

        // A second save has the new stamp to compare with, and goes through.
        model.text += "Wicks\n"
        #expect(await model.save())
        #expect(model.saveState == .idle)
    }

    @Test("Revert puts back what was last saved")
    func revert() async throws {
        let core = BrowseFixture.core()
        let model = try await open(core, 1, "Shopping.txt")
        model.text = "nothing"
        #expect(model.isDirty)
        model.revert()
        #expect(model.text == "Rope, 20 m\nBrass polish\nTea\n")
        #expect(!model.isDirty)
    }

    @Test("A file changed underneath is not overwritten: the save stops and asks")
    func changedUnderneath() async throws {
        let core = BrowseFixture.core()
        let model = try await open(core, 2, "Documents/Notes.txt")
        model.text = "mine\n"
        core.world.touch(BrowseFixture.place(2, "Documents/Notes.txt"), content: Data("theirs\n".utf8))

        #expect(await model.save() == false)
        #expect(model.saveState == .changedUnderneath)
        #expect(model.isDirty, "my text is still in the editor")
        #expect(model.text == "mine\n")
        #expect(core.world.node(BrowseFixture.place(2, "Documents/Notes.txt"))?.content == Data("theirs\n".utf8))
    }

    @Test("Keep Both saves mine beside theirs as a conflict copy")
    func keepBoth() async throws {
        let core = BrowseFixture.core()
        let model = try await open(core, 2, "Documents/Notes.txt")
        model.text = "mine\n"
        core.world.touch(BrowseFixture.place(2, "Documents/Notes.txt"), content: Data("theirs\n".utf8))
        #expect(await model.save() == false)

        #expect(await model.save(rule: .keepBoth))
        let name = try #require(model.savedAs)
        #expect(name.hasPrefix("Notes (conflict, "))
        #expect(name.hasSuffix(").txt"))
        #expect(core.world.node(BrowseFixture.place(2, "Documents/Notes.txt"))?.content == Data("theirs\n".utf8))
        #expect(core.world.node(BrowseFixture.place(2, "Documents/\(name)"))?.content == Data("mine\n".utf8))
        #expect(!model.isDirty)
    }

    @Test("Replace writes mine over theirs, only when asked to")
    func overwrite() async throws {
        let core = BrowseFixture.core()
        let model = try await open(core, 2, "Documents/Notes.txt")
        model.text = "mine\n"
        core.world.touch(BrowseFixture.place(2, "Documents/Notes.txt"), content: Data("theirs\n".utf8))
        #expect(await model.save() == false)
        #expect(await model.save(rule: .overwrite))
        #expect(model.savedAs == nil)
        #expect(core.world.node(BrowseFixture.place(2, "Documents/Notes.txt"))?.content == Data("mine\n".utf8))
    }

    @Test("Discard drops mine and shows theirs")
    func discard() async throws {
        let core = BrowseFixture.core()
        let model = try await open(core, 2, "Documents/Notes.txt")
        model.isEditing = true
        model.text = "mine\n"
        core.world.touch(BrowseFixture.place(2, "Documents/Notes.txt"), content: Data("theirs\n".utf8))
        #expect(await model.save() == false)
        await model.discardAndReload()
        #expect(model.text == "theirs\n")
        #expect(!model.isDirty)
        #expect(!model.isEditing)
        #expect(model.saveState == .idle)
    }

    @Test("A vault's file is edited in memory and saved back into the vault")
    func vaultFile() async throws {
        let core = BrowseFixture.core()
        let item = try await BrowseFixture.item(core, 7, "Itinerary.md")
        let file = try await core.openFile(item: item) { _ in }
        guard case .memory = file.content else {
            Issue.record("a vault's file was written to disk")
            return
        }
        let model = EditorModel(file: file, core: core)
        model.load()
        model.text = "# Changed\n"
        #expect(await model.save())
        #expect(core.world.node(BrowseFixture.place(7, "Itinerary.md"))?.content == Data("# Changed\n".utf8))
    }

    @Test("A file too large to edit opens read-only, a page at a time")
    func largeFile() async throws {
        let core = BrowseFixture.core()
        let line = String(repeating: "x", count: 99) + "\n"
        let big = Data(String(repeating: line, count: EditorModel.editLimit / 100 + 1000).utf8)
        _ = try core.world.write(BrowseFixture.place(1, "Big.log"), content: big, replace: false)
        let model = try await open(core, 1, "Big.log")
        #expect(model.isPaged)
        #expect(!model.canEdit)
        #expect(model.pageCount == (big.count + EditorModel.pageSize - 1) / EditorModel.pageSize)
        #expect(model.text.utf8.count == EditorModel.pageSize)
        model.show(page: model.pageCount + 5)
        #expect(model.page == model.pageCount - 1)
        #expect(!model.isDirty)
        #expect(await model.save() == false)
        #expect(core.world.node(BrowseFixture.place(1, "Big.log"))?.content == big)
    }

    @Test("Go to Line finds the line's range, and refuses a line that is not there")
    func lines() async throws {
        let core = BrowseFixture.core()
        let model = try await open(core, 1, "Shopping.txt")
        #expect(model.range(ofLine: 1) == NSRange(location: 0, length: 10))
        #expect(model.range(ofLine: 2) == NSRange(location: 11, length: 12))
        #expect(model.range(ofLine: 0) == nil)
        #expect(model.range(ofLine: 99) == nil)
    }
}
