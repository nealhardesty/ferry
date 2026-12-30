import SwiftUI

/// The bar that looks for words in a PDF: how many there are, which one the
/// person is at, and the way to the next.
struct PDFFindBar: View {
    let reader: PDFReader
    @FocusState private var isTyping: Bool

    var body: some View {
        @Bindable var search = reader.search
        VStack(spacing: 4) {
            HStack(spacing: 12) {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
                    TextField("Find in Document", text: $search.text)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .submitLabel(.search)
                        .focused($isTyping)
                        .onSubmit {
                            search.next()
                            isTyping = true
                        }
                        .accessibilityIdentifier("viewer.pdf.find")
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .background(.quaternary, in: .rect(cornerRadius: 10))
                Button("Previous", systemImage: "chevron.up") {
                    isTyping = false
                    search.previous()
                }
                    .disabled(search.found.isEmpty)
                    .accessibilityIdentifier("viewer.pdf.find.previous")
                // The keyboard goes: it may lie over the place.
                Button("Next", systemImage: "chevron.down") {
                    isTyping = false
                    search.next()
                }
                    .disabled(search.found.isEmpty)
                    .accessibilityIdentifier("viewer.pdf.find.next")
                Button("Close", systemImage: "xmark") { reader.endFinding() }
                    .accessibilityIdentifier("viewer.pdf.find.close")
            }
            .labelStyle(.iconOnly)
            // Its line is there from the start: the pages are laid out anew
            // for every change of their room.
            count.font(.footnote).monospacedDigit().foregroundStyle(.secondary)
                .opacity(search.text.isEmpty ? 0 : 1)
                .accessibilityHidden(search.text.isEmpty)
                .accessibilityIdentifier("viewer.pdf.find.count")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(.bar)
        .onAppear { isTyping = true }
    }

    private var count: Text {
        let search = reader.search
        if search.found.isEmpty { return search.isLooking ? Text("Looking…") : Text("Not found") }
        let at = (search.at ?? 0) + 1
        return search.stoppedShort
            ? Text("\(at) of more than \(search.found.count)") : Text("\(at) of \(search.found.count)")
    }
}
