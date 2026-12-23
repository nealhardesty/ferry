import FerryCore
import Foundation
import Testing

@testable import Ferry

@Suite("The Transfers screen's model")
@MainActor
struct TransfersModelTests {
    private func started(_ core: PreviewCore) async -> TransfersModel {
        let model = TransfersModel(core: core)
        model.start()
        await model.reload()
        return model
    }

    @Test("The history is listed, with what failed counted and its files named")
    func history() async throws {
        let core = BrowseFixture.core()
        let model = await started(core)
        #expect(model.loadError == nil)
        #expect(model.active.isEmpty)
        #expect(model.finished.map(\.id).sorted() == [11, 12])
        #expect(model.failedCount == 1)
        #expect(model.hasSomethingToShow, "a failure is worth the indicator")
        #expect(model.overallFraction == nil, "nothing is running")

        let failed = try #require(model.finished.first { $0.id == 12 })
        let report = await model.failures(of: failed)
        #expect(report.count == 2)
        #expect(report.list.map(\.path) == ["Receipt 14.pdf", "Receipt 15.pdf"])
    }

    @Test("A job is followed from queued to done by the core's events")
    func follows() async throws {
        let core = BrowseFixture.core()
        core.world.pace = .milliseconds(5)
        let model = await started(core)
        let record = try await core.queueCopy(
            from: 1, paths: ["Photos"], to: BrowseFixture.place(2, "Shared"), clash: .ask)
        await BrowseFixture.eventually("the job is listed") { model.records.contains { $0.id == record.id } }
        await core.world.settle()
        await BrowseFixture.eventually("the job ends as done") {
            model.finished.first { $0.id == record.id }?.state == .done
        }
        let done = try #require(model.finished.first { $0.id == record.id })
        #expect(model.fraction(of: done) == 1)
        #expect(model.counts(of: done).done == 9)
        #expect(model.justFinished?.id == record.id, "the flourish is offered once")
        model.clearFlourish()
        #expect(model.justFinished == nil)
        #expect(core.world.names(in: BrowseFixture.place(2, "Shared/Photos")).count == 9)
    }

    @Test("A job pauses, shows as paused, resumes and finishes")
    func pauseAndResume() async throws {
        let core = BrowseFixture.core()
        core.world.pace = .milliseconds(20)
        let model = await started(core)
        let record = try await core.queueCopy(
            from: 1, paths: ["Photos"], to: BrowseFixture.place(2, "Shared"), clash: .ask)
        await BrowseFixture.eventually("the job is listed") { model.active.contains { $0.id == record.id } }
        await model.pause(try #require(model.active.first { $0.id == record.id }))
        await BrowseFixture.eventually("the job is paused") {
            model.records.first { $0.id == record.id }?.state == .paused
        }
        let copied = core.world.names(in: BrowseFixture.place(2, "Shared/Photos")).count
        try await Task.sleep(for: .milliseconds(120))
        #expect(core.world.names(in: BrowseFixture.place(2, "Shared/Photos")).count == copied, "paused work stops")
        #expect(model.problem == nil)

        core.world.pace = .zero
        await model.resume(try #require(model.records.first { $0.id == record.id }))
        await core.world.settle()
        await BrowseFixture.eventually("the job ends as done") {
            model.records.first { $0.id == record.id }?.state == .done
        }
        #expect(core.world.names(in: BrowseFixture.place(2, "Shared/Photos")).count == 9)
    }

    @Test("A cancelled job stops, and what it had copied stays")
    func cancel() async throws {
        let core = BrowseFixture.core()
        core.world.pace = .milliseconds(20)
        let model = await started(core)
        let record = try await core.queueCopy(
            from: 1, paths: ["Photos"], to: BrowseFixture.place(2, "Shared"), clash: .ask)
        await BrowseFixture.eventually("the job is listed") { model.active.contains { $0.id == record.id } }
        await model.cancel(try #require(model.active.first { $0.id == record.id }))
        await BrowseFixture.eventually("the job is cancelled") {
            model.records.first { $0.id == record.id }?.state == .cancelled
        }
        #expect(core.world.names(in: BrowseFixture.place(1, "Photos")).count == 9, "the source is untouched")
    }

    @Test("A name that is taken is asked about; Keep Both for the rest keeps every file")
    func clashKeepBoth() async throws {
        let core = BrowseFixture.core()
        let model = await started(core)
        // Both names exist in the destination already.
        _ = try core.world.write(BrowseFixture.place(2, "Shared/Fog.png"), content: Data("theirs".utf8), replace: false)
        _ = try core.world.write(
            BrowseFixture.place(2, "Shared/Nets.png"), content: Data("theirs".utf8), replace: false)
        let record = try await core.queueCopy(
            from: 1, paths: ["Photos/Fog.png", "Photos/Nets.png", "Photos/Gulls.png"],
            to: BrowseFixture.place(2, "Shared"), clash: .ask)
        await BrowseFixture.eventually("the question arrives") { !model.questions.isEmpty }
        let question = try #require(model.questions.first)
        #expect(question.transferId == record.id)
        #expect(question.incoming.name == question.existing.name)
        #expect(TransferWords.state(try #require(model.records.first { $0.id == record.id })).key == "Needs an answer")

        await model.answer(question, .keepBoth, applyToRest: true)
        await core.world.settle()
        await BrowseFixture.eventually("no question is left") { model.questions.isEmpty }
        let names = core.world.names(in: BrowseFixture.place(2, "Shared"))
        #expect(names.count == 5, "\(names)")
        #expect(core.world.node(BrowseFixture.place(2, "Shared/Fog.png"))?.content == Data("theirs".utf8))
        #expect(core.world.node(BrowseFixture.place(2, "Shared/Nets.png"))?.content == Data("theirs".utf8))
    }

    @Test("Skip leaves the file that was there; Replace is asked for each file when not applied to the rest")
    func clashSkipThenReplace() async throws {
        let core = BrowseFixture.core()
        let model = await started(core)
        _ = try core.world.write(BrowseFixture.place(2, "Shared/Fog.png"), content: Data("theirs".utf8), replace: false)
        _ = try core.world.write(
            BrowseFixture.place(2, "Shared/Nets.png"), content: Data("theirs".utf8), replace: false)
        _ = try await core.queueCopy(
            from: 1, paths: ["Photos/Fog.png", "Photos/Nets.png"], to: BrowseFixture.place(2, "Shared"), clash: .ask)
        await BrowseFixture.eventually("the first question arrives") { !model.questions.isEmpty }
        let first = try #require(model.questions.first)
        await model.answer(first, .skip, applyToRest: false)
        await BrowseFixture.eventually("the second question arrives") {
            model.questions.first.map { $0.incoming.path != first.incoming.path } ?? false
        }
        await model.answer(try #require(model.questions.first), .replace, applyToRest: false)
        await core.world.settle()
        let skipped = FileNames.name(of: first.incoming.path)
        let replaced = skipped == "Fog.png" ? "Nets.png" : "Fog.png"
        #expect(core.world.node(BrowseFixture.place(2, "Shared/\(skipped)"))?.content == Data("theirs".utf8))
        #expect(core.world.node(BrowseFixture.place(2, "Shared/\(replaced)"))?.content != Data("theirs".utf8))
        #expect(core.world.names(in: BrowseFixture.place(2, "Shared")).count == 2)
    }

    @Test("Finished jobs are cleared from the list, one or all")
    func clearing() async throws {
        let core = BrowseFixture.core()
        let model = await started(core)
        await model.remove(try #require(model.finished.first { $0.id == 11 }))
        #expect(model.finished.map(\.id) == [12])
        await model.clearFinished()
        #expect(model.records.isEmpty)
        #expect(!model.hasSomethingToShow)
    }

    @Test("A vault's jobs are refused while it is locked")
    func lockedVault() async throws {
        let core = BrowseFixture.core()
        await #expect(throws: FerryError.self) {
            _ = try await core.queueDelete(locationId: 3, paths: ["Passport.pdf"])
        }
        #expect(core.world.node(BrowseFixture.place(3, "Passport.pdf")) != nil)
    }
}
