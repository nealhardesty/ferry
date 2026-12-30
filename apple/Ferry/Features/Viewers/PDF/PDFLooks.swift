import FerryCore
import SwiftUI

/// Everything about how a document looks, in one sheet (SPEC §22.10): what
/// one *does* with it is in the menu.
struct PDFLooksView: View {
    let reader: PDFReader
    let close: () -> Void

    private var options: ReadingOptions { .shared }

    var body: some View {
        NavigationStack {
            Form {
                Section("Page Layout") {
                    PDFChoices(
                        choices: ReadingLayout.offered, chosen: reader.layout, name: { "pdf.layout.\($0.name)" },
                        words: \.words
                    ) { layout, _ in
                        Image(systemName: layout.symbol).font(.title2).frame(height: 40)
                    } choose: {
                        reader.choose($0)
                    }
                }
                Section {
                    PDFChoices(
                        choices: ReadingPaper.allCases, chosen: options.paper, name: { "pdf.paper.\($0.rawValue)" },
                        words: \.words
                    ) { paper, _ in
                        PDFPaperSample(paper: paper).frame(width: 34, height: 40)
                    } choose: {
                        options.choose($0)
                    }
                } header: {
                    Text("Paper")
                } footer: {
                    Text("For every document. The file itself is not changed.")
                }
                Section {
                    Toggle("Show as Text", isOn: Binding(get: { reader.isAsText }, set: { reader.setAsText($0) }))
                        .accessibilityIdentifier("pdf.as-text")
                    if reader.isAsText {
                        Stepper {
                            LabeledContent("Text Size") { Text(verbatim: "\(options.textSize) %").monospacedDigit() }
                        } onIncrement: {
                            options.setTextSize(options.textSize + 10)
                        } onDecrement: {
                            options.setTextSize(options.textSize - 10)
                        }
                        .accessibilityIdentifier("pdf.text-size")
                    }
                } footer: {
                    if reader.isAsText { Text("Tables and formulas are easier to read on the page itself.") }
                }
                Section("This Document") {
                    Toggle(
                        "Trim Margins",
                        isOn: Binding(get: { reader.trimsMargins }, set: { reader.setTrimsMargins($0) })
                    )
                    .accessibilityIdentifier("pdf.trim")
                    if reader.layout != .continuous {
                        Toggle(
                            "Right to Left",
                            isOn: Binding(get: { reader.isRightToLeft }, set: { reader.setRightToLeft($0) })
                        )
                        .accessibilityIdentifier("pdf.rtl")
                    }
                }
                Section {
                    if reader.layout == .continuous, !reader.isAsText {
                        Button {
                            close()
                            reader.selfScroll.start()
                        } label: {
                            Label("Scroll by Itself", systemImage: "arrow.down.circle")
                        }
                        .accessibilityIdentifier("pdf.self-scroll")
                    } else {
                        Toggle(
                            "Tap the Edges to Turn",
                            isOn: Binding(get: { options.tapsEdges }, set: { options.setTapsEdges($0) })
                        )
                        .accessibilityIdentifier("pdf.edges")
                    }
                } footer: {
                    if reader.layout == .continuous {
                        Text("Slowly on, with buttons for the speed. A finger on the page holds it.")
                    }
                }
            }
            .navigationTitle("Reading Options")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done", action: close).accessibilityIdentifier("pdf.looks.done")
                }
            }
        }
        // Half the screen, so that the page is seen to change.
        .presentationDetents([.medium, .large])
        .presentationBackgroundInteraction(.enabled(upThrough: .medium))
        .accessibilityIdentifier("pdf.looks")
    }
}

/// A few choices side by side, each with a picture; one under the other
/// where the letters are too large for that.
private struct PDFChoices<Choice: Hashable, Picture: View>: View {
    let choices: [Choice]
    let chosen: Choice
    let name: (Choice) -> String
    let words: (Choice) -> LocalizedStringKey
    @ViewBuilder let picture: (Choice, Bool) -> Picture
    let choose: (Choice) -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        if typeSize.isAccessibilitySize {
            ForEach(choices, id: \.self) { choice in
                button(choice) {
                    HStack(spacing: 14) {
                        picture(choice, choice == chosen)
                        Text(words(choice))
                        Spacer(minLength: 0)
                        if choice == chosen { Image(systemName: "checkmark").foregroundStyle(.tint) }
                    }
                }
            }
        } else {
            HStack(alignment: .top, spacing: 6) {
                ForEach(choices, id: \.self) { choice in
                    button(choice) {
                        VStack(spacing: 6) {
                            picture(choice, choice == chosen)
                            Text(words(choice)).font(.caption).multilineTextAlignment(.center)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .frame(maxWidth: .infinity, alignment: .top)
                        .padding(.vertical, 8)
                        .background(
                            choice == chosen ? AnyShapeStyle(.tint.opacity(0.16)) : AnyShapeStyle(.clear),
                            in: .rect(cornerRadius: 10))
                    }
                }
            }
            .listRowInsets(EdgeInsets(top: 6, leading: 8, bottom: 6, trailing: 8))
        }
    }

    private func button(_ choice: Choice, @ViewBuilder label: () -> some View) -> some View {
        Button {
            choose(choice)
        } label: {
            label().contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(words(choice)))
        .accessibilityAddTraits(choice == chosen ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier(name(choice))
    }
}

/// A little sheet of it, with a line or two.
private struct PDFPaperSample: View {
    let paper: ReadingPaper

    var body: some View {
        ZStack {
            if paper == .auto {
                sheet(.white)
                sheet(.black).mask(alignment: .trailing) {
                    GeometryReader { room in
                        Rectangle().frame(width: room.size.width / 2).offset(x: room.size.width / 2)
                    }
                }
            } else {
                sheet(paper)
            }
        }
        .clipShape(.rect(cornerRadius: 5))
        .overlay { RoundedRectangle(cornerRadius: 5).strokeBorder(.separator, lineWidth: 1) }
    }

    private func sheet(_ paper: ReadingPaper) -> some View {
        ZStack {
            Color(uiColor: paper.color)
            VStack(alignment: .leading, spacing: 4) {
                ForEach([20, 20, 13], id: \.self) { width in
                    Capsule().fill(Color(uiColor: paper.ink)).frame(width: width, height: 2.5)
                }
            }
        }
    }
}
