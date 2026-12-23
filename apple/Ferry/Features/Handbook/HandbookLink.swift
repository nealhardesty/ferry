import SwiftUI

/// The way from a feature's screen to its page of the handbook
/// (SPEC §22.5: "every feature screen has a link to its page"):
///
///     Section { HandbookLink(.vaults) }
///
/// It opens the page in a sheet of its own, so the screen underneath stays
/// where it was. A topic whose page is missing from the bundle shows
/// nothing, and a test checks that none is.
struct HandbookLink: View {
    private let topic: HandbookTopic
    private let title: LocalizedStringResource
    private let library: HandbookLibrary
    @State private var shown = false

    init(
        _ topic: HandbookTopic,
        title: LocalizedStringResource = "Learn more in the handbook",
        library: HandbookLibrary = .shared
    ) {
        self.topic = topic
        self.title = title
        self.library = library
    }

    var body: some View {
        if let page = library.page(topic) {
            Button {
                shown = true
            } label: {
                Label {
                    Text(title)
                } icon: {
                    Image(systemName: "book")
                }
            }
            .accessibilityIdentifier("handbook.link.\(topic.rawValue)")
            .sheet(isPresented: $shown) {
                NavigationStack {
                    HandbookPageView(page: page)
                        .toolbar {
                            ToolbarItem(placement: .confirmationAction) {
                                Button("Done") { shown = false }
                                    .accessibilityIdentifier("handbook.done")
                            }
                        }
                }
            }
        }
    }
}

#if DEBUG
    #Preview("A link") {
        Form {
            HandbookLink(.vaults, library: HandbookPreview.library)
        }
    }
#endif
