import Observation
import SwiftUI

/// What the pages of every document are printed on (SPEC §22.10).
enum ReadingPaper: String, CaseIterable, Sendable {
    /// As the document has it.
    case white
    case sepia, gray, black
    /// White, and black where the system is dark.
    case auto

    func shown(systemIsDark: Bool) -> ReadingPaper { self == .auto ? (systemIsDark ? .black : .white) : self }

    /// Light words on it.
    var isDark: Bool { self == .gray || self == .black }

    /// For the drawing, which happens on the system's threads.
    var printed: PDFShownDocument.Paper {
        switch self {
        case .white, .auto: .white
        case .sepia: .sepia
        case .gray: .gray
        case .black: .black
        }
    }

    var words: LocalizedStringKey {
        switch self {
        case .white: "White"
        case .sepia: "Sepia"
        case .gray: "Gray"
        case .black: "Black"
        case .auto: "Automatic"
        }
    }

    /// What white paper becomes.
    var color: UIColor {
        switch self {
        case .white: .white
        case .sepia: UIColor(red: 0.965, green: 0.925, blue: 0.835, alpha: 1)
        case .gray: UIColor(white: 0.18, alpha: 1)
        case .black: .black
        case .auto: UIColor { $0.userInterfaceStyle == .dark ? .black : .white }
        }
    }

    /// What black print becomes.
    var ink: UIColor {
        switch self {
        case .white, .sepia: UIColor(white: 0.08, alpha: 1)
        case .gray, .black: UIColor(white: 0.9, alpha: 1)
        case .auto: UIColor { UIColor(white: $0.userInterfaceStyle == .dark ? 0.9 : 0.08, alpha: 1) }
        }
    }

    /// The room beside the pages.
    /// How dark what stands on that ground must be; `nil`: as the system is.
    var scheme: ColorScheme? {
        switch self {
        case .sepia: .light
        case .gray, .black: .dark
        case .white, .auto: nil
        }
    }

    var ground: UIColor {
        switch self {
        case .sepia: UIColor(red: 0.92, green: 0.87, blue: 0.76, alpha: 1)
        // No edge round the page: in a dark room it shows as a box.
        case .black: .black
        case .gray:
            UIColor.secondarySystemBackground.resolvedColor(with: UITraitCollection(userInterfaceStyle: .dark))
        case .white, .auto: .secondarySystemBackground
        }
    }
}

/// What holds for every document and in both panes: the core keeps it, and
/// all open readers look at this one.
@MainActor
@Observable
final class ReadingOptions {
    static let shared = ReadingOptions()

    private enum Key {
        static let paper = "reading.paper"
        static let tapEdges = "reading.tap_edges"
        static let textSize = "reading.text_size"
        static let scrollSpeed = "reading.scroll_speed"
        static let speechRate = "reading.speech_rate"
    }
    static let keys = [Key.paper, Key.tapEdges, Key.textSize, Key.scrollSpeed, Key.speechRate]

    private(set) var paper = ReadingPaper.white
    /// A tap at an edge turns the page.
    private(set) var tapsEdges = true
    /// The size of the words in Show as Text, in percent of the system's.
    private(set) var textSize = 100
    /// Thousandths of the pane's height a second.
    private(set) var scrollSpeed = 30
    /// Percent of the voice's own speed.
    private(set) var speechRate = 100

    static let textSizes = 60...300
    static let scrollSpeeds = 5...200
    static let speechRates = 50...200

    @ObservationIgnored private var core: (any SetupCore)?

    func load(from core: any SetupCore) async {
        self.core = core
        func number(_ key: String, _ range: ClosedRange<Int>, _ usual: Int) async -> Int {
            guard let text = try? await core.settingJSON(key: key), let value = Int(text) else { return usual }
            return min(max(value, range.lowerBound), range.upperBound)
        }
        let name = (try? await core.settingJSON(key: Key.paper))?.trimmingCharacters(in: ["\""])
        let paper = name.flatMap(ReadingPaper.init) ?? .white
        let edges = (try? await core.settingJSON(key: Key.tapEdges)) != "false"
        let size = await number(Key.textSize, Self.textSizes, 100)
        let scroll = await number(Key.scrollSpeed, Self.scrollSpeeds, 30)
        let speech = await number(Key.speechRate, Self.speechRates, 100)
        // Only what differs: every open page looks at these.
        if self.paper != paper { self.paper = paper }
        if tapsEdges != edges { tapsEdges = edges }
        if textSize != size { textSize = size }
        if scrollSpeed != scroll { scrollSpeed = scroll }
        if speechRate != speech { speechRate = speech }
    }

    func choose(_ paper: ReadingPaper) {
        self.paper = paper
        keep(Key.paper, "\"\(paper.rawValue)\"")
        PDFReader.paperChanged()
    }

    func setTapsEdges(_ on: Bool) {
        tapsEdges = on
        keep(Key.tapEdges, on ? "true" : "false")
    }

    func setTextSize(_ percent: Int) {
        textSize = min(max(percent, Self.textSizes.lowerBound), Self.textSizes.upperBound)
        keep(Key.textSize, "\(textSize)")
    }

    func setScrollSpeed(_ speed: Int) {
        scrollSpeed = min(max(speed, Self.scrollSpeeds.lowerBound), Self.scrollSpeeds.upperBound)
        keep(Key.scrollSpeed, "\(scrollSpeed)")
    }

    func setSpeechRate(_ percent: Int) {
        speechRate = min(max(percent, Self.speechRates.lowerBound), Self.speechRates.upperBound)
        keep(Key.speechRate, "\(speechRate)")
    }

    /// One after the other, so that the last choice is the one kept.
    @ObservationIgnored private var writing: Task<Void, Never>?
    private func keep(_ key: String, _ json: String) {
        guard let core else { return }
        writing = Task { [writing] in
            await writing?.value
            try? await core.setSetting(key: key, json: json)
        }
    }
}
