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
            PDFScansOffer(reader: reader).font(.footnote)
        }
        .task { await reader.scans.check() }
        .onChange(of: reader.scans.isReading) { _, reading in if !reading { search.again() } }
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

/// Pages that are pictures have no words until they are read: how many
/// there are, the button that reads them, and how far that has got.
struct PDFScansOffer: View {
    let reader: PDFReader

    var body: some View {
        let scans = reader.scans
        if let progress = scans.progress {
            HStack(spacing: 10) {
                ProgressView(value: Double(progress.done), total: Double(max(progress.all, 1))).frame(maxWidth: 120)
                Text("Reading picture \(min(progress.done + 1, max(progress.all, 1))) of \(progress.all)")
                    .monospacedDigit()
                Button("Stop") { scans.stop() }.accessibilityIdentifier("viewer.pdf.scans.stop")
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("viewer.pdf.scans.progress")
        } else if let missing = scans.missing, !missing.isEmpty {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) { offer(missing.count) }
                VStack(spacing: 4) { offer(missing.count) }
            }
        }
    }

    @ViewBuilder
    private func offer(_ count: Int) -> some View {
        Text("Pages without readable text: \(count)").foregroundStyle(.secondary)
        Button("Recognize Text") { reader.scans.read(from: reader.page) }
            .accessibilityHint(Text("On this device; nothing is sent anywhere"))
            .accessibilityIdentifier("viewer.pdf.scans.read")
    }
}
