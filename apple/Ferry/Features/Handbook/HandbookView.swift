import SwiftUI

/// Help (SPEC §16.2, §22.5): the handbook's pages, with search. It is
/// pushed inside the navigation stack of whatever shows it, and needs
/// nothing from the core, so it reads the same offline.
struct HandbookView: View {
    private let library: HandbookLibrary
    @State private var query = ""

    init(library: HandbookLibrary = .shared) {
        self.library = library
    }

    private var searching: Bool {
        !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        let hits = library.search(query)
        List {
            if searching {
                ForEach(hits) { hit in
                    HandbookRow(page: hit.page, detail: hit.snippet ?? hit.page.summary)
                }
            } else {
                Section {
                    ForEach(library.pages) { page in
                        HandbookRow(page: page, detail: page.summary)
                    }
                } footer: {
                    Text("Short pages, kept on this device. They read the same with no network.")
                }
            }
        }
        .accessibilityIdentifier("handbook.list")
        .overlay {
            if searching, hits.isEmpty {
                ContentUnavailableView.search(text: query)
                    .accessibilityIdentifier("handbook.search.empty")
            }
        }
        .searchable(text: $query, prompt: Text("Search the handbook"))
        .navigationTitle("Handbook")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// One page in the list: its symbol, its title, and a line under it.
private struct HandbookRow: View {
    let page: HandbookPage
    let detail: String

    var body: some View {
        NavigationLink {
            HandbookPageView(page: page)
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Image(systemName: page.symbol)
                    .font(.body.weight(.medium))
                    .foregroundStyle(.tint)
                    .frame(minWidth: 30)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: page.title)
                        .font(.headline)
                    if !detail.isEmpty {
                        Text(verbatim: detail)
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .padding(.vertical, 2)
        }
        .accessibilityIdentifier("handbook.page.\(page.id)")
    }
}

/// Pages for previews, so that a preview needs no bundle.
enum HandbookPreview {
    static let page = HandbookPage(
        id: "vaults",
        markdown: """
            # Vaults

            *Encrypted folders that Cryptomator can open too.*

            A vault is a folder whose **names and contents** are encrypted before they leave this device.

            > **Caution:** Ferry's vault code is unaudited. Keep a second copy.

            ## Locking

            A vault locks:

            - after 10 minutes without use;
            - when the app lock applies;
            - when you lock it yourself.

            1. Choose a location.
            2. Choose a password.

            | What Ferry says | What it means |
            |---|---|
            | The password is not right | Nothing else is wrong |
            | The vault is damaged | Its key file is missing or altered |

            > **Note:** A vault's password cannot be changed in this version.
            """)

    static let library = HandbookLibrary(pages: [
        page,
        HandbookPage(
            id: "sync", title: "How a sync works",
            summary: "A hub, its targets, and why a first crossing never deletes anything.",
            body: "A sync keeps a folder here and a folder somewhere else the same."),
        HandbookPage(
            id: "troubles", title: "When something goes wrong",
            summary: "Each kind of error, in plain words.",
            body: "Every error says what happened, to which item, and what to do next."),
    ])
}

#if DEBUG
    #Preview("The handbook") {
        NavigationStack {
            HandbookView(library: HandbookPreview.library)
        }
    }
#endif
