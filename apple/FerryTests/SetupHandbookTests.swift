import Foundation
import Testing

@testable import Ferry

/// The handbook (SPEC §22.5): its Markdown, its library and its search,
/// and the pages bundled with the app.
@Suite("The handbook")
struct SetupHandbookTests {
    // MARK: Markdown

    @Test("Headings, paragraphs and rules are read as blocks")
    func headingsAndParagraphs() {
        let blocks = HandbookMarkdown.blocks(
            """
            ## Locking

            A vault locks
            after ten minutes.

            ### Sooner

            ---

            # Top
            """)
        #expect(
            blocks == [
                .heading(level: 2, text: "Locking"),
                .paragraph("A vault locks after ten minutes."),
                .heading(level: 3, text: "Sooner"),
                .rule,
                .heading(level: 1, text: "Top"),
            ])
    }

    @Test("Lists keep their items, and a wrapped line carries on its item")
    func lists() {
        let blocks = HandbookMarkdown.blocks(
            """
            - one
            - two,
              continued
            - three

            1. first
            2. second
            10. tenth
            """)
        #expect(
            blocks == [
                .bullets(["one", "two, continued", "three"]),
                .numbered(["first", "second", "tenth"]),
            ])
    }

    @Test("A quote is a callout, and says whether it is a note or a caution")
    func callouts() {
        let blocks = HandbookMarkdown.blocks(
            """
            > **Caution:** Keep a second copy.

            > **Note:** Arrives later.
            > It will work like this.

            > Just a quote.
            """)
        #expect(
            blocks == [
                .callout(kind: .caution, text: "Keep a second copy."),
                .callout(kind: .note, text: "Arrives later. It will work like this."),
                .callout(kind: .quote, text: "Just a quote."),
            ])
    }

    @Test("A pipe table has a header and rows, without its divider")
    func table() {
        let blocks = HandbookMarkdown.blocks(
            """
            Before.

            | Mode | What it does |
            |---|:---|
            | Mirror | Copies the hub |
            | Two-way | Both directions |
            After.
            """)
        #expect(
            blocks == [
                .paragraph("Before."),
                .table(
                    header: ["Mode", "What it does"],
                    rows: [["Mirror", "Copies the hub"], ["Two-way", "Both directions"]]),
                .paragraph("After."),
            ])
    }

    @Test("Fenced code is kept as written")
    func code() {
        let blocks = HandbookMarkdown.blocks(
            """
            ```
            - not a list
              indented
            ```
            Then text.
            """)
        #expect(blocks == [.code("- not a list\n  indented"), .paragraph("Then text.")])
    }

    @Test("Inline marks are applied, and emphasis inside emphasis survives")
    func inline() {
        let styled = HandbookMarkdown.inline("Keep **a _second_ copy** in `d/` or [read on](https://example.com).")
        #expect(String(styled.characters) == "Keep a second copy in d/ or read on.")
        #expect(styled.runs.contains { $0.link != nil })
        let emphasised = styled.runs.filter { run in
            run.inlinePresentationIntent?.contains(.stronglyEmphasized) == true
        }
        #expect(!emphasised.isEmpty)
        let both = styled.runs.contains { run in
            guard let intent = run.inlinePresentationIntent else { return false }
            return intent.contains(.stronglyEmphasized) && intent.contains(.emphasized)
        }
        #expect(both)
        #expect(String(HandbookMarkdown.inline("plain").characters) == "plain")
    }

    // MARK: Pages

    @Test("A page is read from its file: title, summary, then the rest")
    func pageFromMarkdown() {
        let page = HandbookPage(
            id: "vaults",
            markdown: "# Vaults\n\n*Encrypted folders.*\n\nA vault is a folder.\n\n## Locking\n")
        #expect(page.title == "Vaults")
        #expect(page.summary == "Encrypted folders.")
        #expect(page.body.hasPrefix("A vault is a folder."))
        #expect(page.topic == .vaults)
        #expect(page.symbol == HandbookTopic.vaults.symbol)

        let bare = HandbookPage(id: "odd", markdown: "Just text.\n")
        #expect(bare.title == "odd")
        #expect(bare.summary.isEmpty)
        #expect(bare.body == "Just text.\n")
        #expect(bare.topic == nil)
    }

    // MARK: Library

    private static let library = HandbookLibrary(pages: [
        HandbookPage(
            id: "troubles", title: "When something goes wrong", summary: "Each kind of error.",
            body: "A café server that is not answering is waiting, not failed."),
        HandbookPage(
            id: "vaults", title: "Vaults", summary: "Encrypted folders.",
            body: "## Locking\n\nA vault locks after **10 minutes** without use, and when the app lock applies."),
        HandbookPage(
            id: "sync", title: "How a sync works", summary: "A hub and its targets.",
            body: "A first run never deletes. A locked vault makes a sync wait."),
    ])

    @Test("Pages are in the handbook's order, whatever order they were found in")
    func order() {
        #expect(Self.library.pages.map(\.id) == ["sync", "vaults", "troubles"])
        #expect(Self.library.page(id: "vaults")?.title == "Vaults")
        #expect(Self.library.page(.sync)?.id == "sync")
        #expect(Self.library.page(id: "nothing") == nil)
        #expect(Self.library.page(.git) == nil)
    }

    @Test("Search finds titles first, then pages, with the words around the match")
    func search() {
        let hits = Self.library.search("VAULT")
        #expect(hits.map(\.page.id) == ["vaults", "sync"])
        #expect(hits.last?.snippet?.contains("A locked vault makes a sync wait.") == true)

        let minutes = Self.library.search("10 minutes")
        #expect(minutes.map(\.page.id) == ["vaults"])
        // The snippet reads as text, without the marks that shape it.
        #expect(minutes.first?.snippet == "A vault locks after 10 minutes without use, and when the app lock applies.")
    }

    @Test("Search ignores accents, and finds nothing when there is nothing")
    func searchEdges() {
        #expect(Self.library.search("cafe").map(\.page.id) == ["troubles"])
        #expect(Self.library.search("CAFÉ").map(\.page.id) == ["troubles"])
        #expect(Self.library.search("zeppelin").isEmpty)
        #expect(Self.library.search("   ").isEmpty)
    }

    @Test("A long line is cut around the match")
    func snippetIsCut() {
        let long = String(repeating: "word ", count: 60) + "needle " + String(repeating: "more ", count: 60)
        let library = HandbookLibrary(pages: [
            HandbookPage(id: "sync", title: "T", summary: "", body: long)
        ])
        let snippet = library.search("needle").first?.snippet ?? ""
        #expect(snippet.contains("needle"))
        #expect(snippet.hasPrefix("…"))
        #expect(snippet.hasSuffix("…"))
        #expect(snippet.count < 150)
    }

    // MARK: The bundled pages

    @Test("Every page is in the app, with a title and a summary, and every topic has its page")
    func bundledPages() {
        let library = HandbookLibrary(bundle: .main)
        #expect(library.pages.count == HandbookTopic.allCases.count)
        #expect(library.pages.count == 14)
        #expect(library.pages.map(\.id) == HandbookTopic.allCases.map(\.rawValue))
        for topic in HandbookTopic.allCases {
            let page = library.page(topic)
            #expect(page != nil, "no page for \(topic.rawValue)")
            #expect(page?.title.isEmpty == false, "\(topic.rawValue) has no title")
            #expect(page?.summary.isEmpty == false, "\(topic.rawValue) has no summary")
            let blocks = HandbookMarkdown.blocks(page?.body ?? "")
            #expect(blocks.count > 3, "\(topic.rawValue) is nearly empty")
            // The title is the page's only first-level heading.
            #expect(!blocks.contains { if case .heading(level: 1, _) = $0 { true } else { false } })
        }
        // The owner's priority: the vault page says the two things nobody may miss.
        let vaults = library.page(.vaults)?.body ?? ""
        #expect(vaults.contains("unaudited"))
        #expect(vaults.contains("no recovery key"))
    }
}
