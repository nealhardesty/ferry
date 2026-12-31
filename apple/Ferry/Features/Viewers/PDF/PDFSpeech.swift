import AVFoundation
import MediaPlayer
import NaturalLanguage
import SwiftUI

/// Reads a document aloud with the system's voices, sentence by sentence
/// (SPEC §22.10). Nothing leaves the device.
///
/// The audio session is active only while something is spoken: never a
/// silent sound to stay alive.
@MainActor
@Observable
final class PDFSpeech: NSObject {
    enum State { case off, speaking, paused }

    enum Timer: Hashable {
        case off, minutes(Int), chapter
    }

    private(set) var state = State.off
    private(set) var current: PDFPageText.Sentence?
    private(set) var timer = Timer.off
    /// There was nothing to read from here to the end.
    var foundNothing = false

    nonisolated static let color = UIColor.systemOrange.withAlphaComponent(0.35)

    /// The words of a page, and how many pages there are.
    @ObservationIgnored var text: (Int) async -> PDFPageText? = { _ in nil }
    @ObservationIgnored var count: () -> Int = { 0 }
    @ObservationIgnored var spoken: (PDFPageText.Sentence?) -> Void = { _ in }
    @ObservationIgnored var chapterEnd: (Int) -> Int? = { _ in nil }
    /// What the lock screen may say; `nil` for "Ferry" and nothing more.
    @ObservationIgnored var title: () async -> String? = { nil }

    @ObservationIgnored private let voice = AVSpeechSynthesizer()
    @ObservationIgnored private var sentences: [PDFPageText.Sentence] = []
    @ObservationIgnored private var at = 0
    @ObservationIgnored private var going: Task<Void, Never>?
    /// The page it is on its way to: paused before it got there, it goes
    /// there when it goes on.
    @ObservationIgnored private var wanted: (page: Int, sentence: Which)?
    @ObservationIgnored private var saying: AVSpeechUtterance?
    @ObservationIgnored private var wasInterrupted = false
    @ObservationIgnored private var ends: Date?
    @ObservationIgnored private var endPage: Int?
    @ObservationIgnored private var language: String?

    /// Only one document is read aloud at a time.
    private static weak var speaking: PDFSpeech?

    override init() {
        super.init()
        voice.delegate = self
        let center = NotificationCenter.default
        center.addObserver(
            self, selector: #selector(interrupted), name: AVAudioSession.didBecomeInactiveNotification, object: nil)
        center.addObserver(
            self, selector: #selector(mayResume), name: AVAudioSession.resumptionRecommendationNotification,
            object: nil)
        center.addObserver(
            self, selector: #selector(routeChanged), name: AVAudioSession.routeChangeNotification, object: nil)
        center.addObserver(self, selector: #selector(playerStarted), name: .ferryPlayerStarted, object: nil)
    }

    // MARK: What a person does

    /// `offset`: the character of the page to begin at.
    func start(at page: Int, from offset: Int? = nil) {
        if let other = Self.speaking, other !== self { other.stop() }
        Self.speaking = self
        language = nil
        state = .speaking
        NotificationCenter.default.post(name: .ferrySpeechStarted, object: nil)
        PDFRemote.shared.take(self)
        go(to: page, sentence: offset.map(Which.from) ?? .first)
    }

    func toggle() { state == .speaking ? pause() : resume() }

    /// `yields`: other apps may have the sound. Not when the system has just
    /// taken it: a session given up is not told to go on after a call.
    func pause(yields: Bool = true) {
        wasInterrupted = false
        guard state == .speaking else { return }
        state = .paused
        going?.cancel()
        silence()
        tellLockScreen()
        if yields { letGo() }
    }

    /// From the beginning of the sentence it was in.
    func resume() {
        guard state == .paused else { return }
        state = .speaking
        wasInterrupted = false
        NotificationCenter.default.post(name: .ferrySpeechStarted, object: nil)
        PDFRemote.shared.take(self)
        if let wanted { go(to: wanted.page, sentence: wanted.sentence) } else { say() }
    }

    func stop() {
        guard state != .off else { return }
        state = .off
        going?.cancel()
        silence()
        sentences = []
        wanted = nil
        current = nil
        timer = .off
        (ends, endPage) = (nil, nil)
        spoken(nil)
        if Self.speaking === self { Self.speaking = nil }
        PDFRemote.shared.leave(self)
        letGo()
    }

    func skip(_ forward: Bool) {
        guard state != .off else { return }
        let next = at + (forward ? 1 : -1)
        if sentences.indices.contains(next) {
            at = next
            again()
        } else if let page = current?.page ?? sentences.first?.page {
            let other = page + (forward ? 1 : -1)
            if (0..<count()).contains(other) { go(to: other, sentence: forward ? .first : .last) }
        }
    }

    func setRate(_ percent: Int) {
        ReadingOptions.shared.setSpeechRate(percent)
        // On its way to another page, it begins there with the new speed.
        if state == .speaking, wanted == nil { again() }
    }

    func setTimer(_ timer: Timer) {
        self.timer = timer
        ends = nil
        endPage = nil
        switch timer {
        case .off: break
        case .minutes(let minutes): ends = Date(timeIntervalSinceNow: Double(minutes) * 60)
        case .chapter: endPage = (current?.page).flatMap(chapterEnd) ?? count() - 1
        }
    }

    // MARK: Going on

    private enum Which: Equatable {
        case first, last
        /// The one that ends after this character of the page.
        case from(Int)
    }

    /// To the next page that has something to say.
    private func go(to page: Int, sentence: Which) {
        going?.cancel()
        silence()
        wanted = (page, sentence)
        going = Task {
            var page = page
            while !Task.isCancelled, (0..<count()).contains(page) {
                let found = await text(page)
                guard !Task.isCancelled else { return }
                let sentences = found.map { $0.isDoubtful ? [] : $0.sentences } ?? []
                if !sentences.isEmpty {
                    self.sentences = sentences
                    wanted = nil
                    at =
                        switch sentence {
                        case .first: 0
                        case .last: sentences.count - 1
                        case .from(let offset):
                            sentences.firstIndex { one in
                                found.map { text in
                                    PDFPageText.onPage(one.range, of: text.blocks[one.block]).contains {
                                        NSMaxRange($0) > offset
                                    }
                                } ?? false
                            } ?? 0
                        }
                    if state == .speaking { say() } else { show() }
                    return
                }
                page += sentence == .last ? -1 : 1
            }
            guard !Task.isCancelled else { return }
            // Nothing before this page, only a cover perhaps: from its
            // beginning again, and not the end of the reading.
            if sentence == .last, !self.sentences.isEmpty { return again() }
            if current == nil { foundNothing = true }
            stop()
        }
    }

    private func show() {
        guard sentences.indices.contains(at) else { return }
        current = sentences[at]
        spoken(current)
        tellLockScreen()
    }

    private func again() {
        // Not on to the page it was on its way to.
        going?.cancel()
        wanted = nil
        silence()
        if state == .speaking { say() } else { show() }
    }

    private func say() {
        guard state == .speaking, sentences.indices.contains(at) else { return }
        show()
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playback, mode: .spokenAudio)
            try session.setActive(true)
        } catch {
            // A call has the sound: later, by hand.
            return pause()
        }
        let utterance = AVSpeechUtterance(string: sentences[at].text)
        utterance.voice = voiceFor(sentences)
        utterance.rate = Self.rate(ReadingOptions.shared.speechRate)
        saying = utterance
        voice.speak(utterance)
    }

    private func finished(_ utterance: ObjectIdentifier) {
        // One that was cut off says so too.
        guard state == .speaking, let saying, ObjectIdentifier(saying) == utterance else { return }
        self.saying = nil
        if let ends, ends <= .now { return stop() }
        if at + 1 < sentences.count {
            at += 1
            say()
        } else if let page = sentences.last?.page {
            if let endPage, page >= endPage { return stop() }
            go(to: page + 1, sentence: .first)
        }
    }

    private func silence() {
        saying = nil
        if voice.isSpeaking || voice.isPaused { voice.stopSpeaking(at: .immediate) }
    }

    /// Other apps may go on with their sound; not while Ferry's own player
    /// has it.
    private func letGo() {
        Task {
            // The voice is still ending; and somebody who goes on at once
            // must not have the sound taken away under them.
            try? await Task.sleep(for: .milliseconds(300))
            guard Self.speaking?.state != .speaking, !PlaybackSession.isAnyPlaying else { return }
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
    }

    /// The system's scale is not even: 0.5 is a voice's own speed, and 0.6
    /// is about half as fast again (iOS 27).
    nonisolated static func rate(_ percent: Int) -> Float {
        let own = AVSpeechUtteranceDefaultSpeechRate
        let part = Float(percent) / 100
        return part <= 1 ? own * (0.4 + 0.6 * part) : own + (part - 1) * 0.15
    }

    /// The voice the person has chosen for the language the page is in.
    private func voiceFor(_ sentences: [PDFPageText.Sentence]) -> AVSpeechSynthesisVoice? {
        if language == nil {
            let sample = sentences.prefix(12).map(\.text).joined(separator: " ")
            language = sample.count < 40 ? nil : NLLanguageRecognizer.dominantLanguage(for: sample)?.rawValue
        }
        let system = AVSpeechSynthesisVoice.currentLanguageCode()
        guard let language, !system.hasPrefix(language) else { return AVSpeechSynthesisVoice(language: system) }
        return AVSpeechSynthesisVoice(language: language) ?? AVSpeechSynthesisVoice(language: system)
    }

    // MARK: Others with a sound

    /// A call, an alarm or another app took the sound.
    @objc nonisolated private func interrupted(_ note: Notification) {
        let context =
            note.userInfo?[AVAudioSession.deactivationContextKey] as? AVAudioSession.DeactivationContext
        guard context?.source == .system else { return }
        Task { @MainActor in
            guard state == .speaking else { return }
            pause(yields: false)
            wasInterrupted = true
        }
    }

    /// It is over, and the system says whether to go on.
    @objc nonisolated private func mayResume(_ note: Notification) {
        let context = note.userInfo?[AVAudioSession.resumptionContextKey] as? AVAudioSession.ResumptionContext
        guard context?.recommendation == .shouldResume else { return }
        Task { @MainActor in if wasInterrupted { resume() } }
    }

    /// The headphones were pulled out: not on through the loudspeaker.
    @objc nonisolated private func routeChanged(_ note: Notification) {
        let reason = (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt)
            .flatMap(AVAudioSession.RouteChangeReason.init)
        guard reason == .oldDeviceUnavailable else { return }
        Task { @MainActor in pause() }
    }

    @objc nonisolated private func playerStarted() {
        Task { @MainActor in
            guard state != .off else { return }
            // Nor does it go on after a call, over the film.
            wasInterrupted = false
            if state == .speaking {
                state = .paused
                going?.cancel()
                silence()
            }
            // The buttons are the player's now, until it reads on.
            PDFRemote.shared.leave(self)
        }
    }

    /// Also when what it may say has changed: the app lock was switched.
    func tellLockScreen() {
        Task {
            let title = await title()
            guard state != .off, PDFRemote.shared.isHeld(by: self) else { return }
            PDFRemote.shared.show(title: title, isSpeaking: state == .speaking)
        }
    }
}

extension PDFSpeech: AVSpeechSynthesizerDelegate {
    nonisolated func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        let which = ObjectIdentifier(utterance)
        Task { @MainActor in finished(which) }
    }
}

extension Notification.Name {
    /// Ferry's own player began to play, and Read Aloud to speak: the other
    /// one gives way.
    static let ferryPlayerStarted = Notification.Name("ferry.player.started")
    static let ferrySpeechStarted = Notification.Name("ferry.speech.started")
}

/// The buttons on the lock screen and on headphones, while something is
/// read aloud and at no other time.
@MainActor
private final class PDFRemote {
    static let shared = PDFRemote()
    private weak var speech: PDFSpeech?
    private var targets: [(MPRemoteCommand, Any)] = []

    func take(_ speech: PDFSpeech) {
        self.speech = speech
        guard targets.isEmpty else { return }
        let center = MPRemoteCommandCenter.shared()
        add(center.playCommand) { $0.resume() }
        add(center.pauseCommand) { $0.pause() }
        add(center.togglePlayPauseCommand) { $0.toggle() }
        add(center.nextTrackCommand) { $0.skip(true) }
        add(center.previousTrackCommand) { $0.skip(false) }
    }

    func isHeld(by speech: PDFSpeech) -> Bool { self.speech === speech }

    private func add(_ command: MPRemoteCommand, _ act: @escaping @MainActor (PDFSpeech) -> Void) {
        command.isEnabled = true
        let target = command.addTarget { _ in
            Task { @MainActor in if let speech = PDFRemote.shared.speech { act(speech) } }
            return .success
        }
        targets.append((command, target))
    }

    func leave(_ speech: PDFSpeech) {
        guard self.speech === speech || self.speech == nil else { return }
        self.speech = nil
        for (command, target) in targets { command.removeTarget(target) }
        targets = []
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
        MPNowPlayingInfoCenter.default().playbackState = .stopped
    }

    func show(title: String?, isSpeaking: Bool) {
        MPNowPlayingInfoCenter.default().nowPlayingInfo = [
            MPMediaItemPropertyTitle: title ?? "Ferry",
            MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.audio.rawValue,
            MPNowPlayingInfoPropertyPlaybackRate: isSpeaking ? 1.0 : 0.0,
        ]
        MPNowPlayingInfoCenter.default().playbackState = isSpeaking ? .playing : .paused
    }
}

/// Its buttons at the foot, while it is on.
struct PDFSpeechBar: View {
    let speech: PDFSpeech
    let hasChapters: Bool
    private var options: ReadingOptions { .shared }

    var body: some View {
        HStack(spacing: 0) {
            Menu {
                Picker("Speed", selection: Binding(get: { options.speechRate }, set: { speech.setRate($0) })) {
                    ForEach([75, 100, 125, 150, 175, 200], id: \.self) { percent in
                        Text(verbatim: Self.speed(percent)).tag(percent)
                    }
                }
            } label: {
                Text(verbatim: Self.speed(options.speechRate)).monospacedDigit().frame(minWidth: 52, minHeight: 44)
            }
            .accessibilityLabel(Text("Speed"))
            .accessibilityValue(Text(verbatim: Self.speed(options.speechRate)))
            .accessibilityIdentifier("viewer.pdf.speech.speed")
            button("Previous Sentence", "backward.fill") { speech.skip(false) }
            button(
                speech.state == .speaking ? "Pause" : "Read On", speech.state == .speaking ? "pause.fill" : "play.fill"
            ) { speech.toggle() }
            button("Next Sentence", "forward.fill") { speech.skip(true) }
            Menu {
                Picker("Sleep Timer", selection: Binding(get: { speech.timer }, set: { speech.setTimer($0) })) {
                    Text("Off").tag(PDFSpeech.Timer.off)
                    ForEach([10, 20, 30, 60], id: \.self) { minutes in
                        Text("\(minutes) Minutes").tag(PDFSpeech.Timer.minutes(minutes))
                    }
                    if hasChapters { Text("End of Chapter").tag(PDFSpeech.Timer.chapter) }
                }
            } label: {
                Image(systemName: speech.timer == .off ? "moon.zzz" : "moon.zzz.fill").frame(
                    minWidth: 44, minHeight: 44)
            }
            .accessibilityLabel(Text("Sleep Timer"))
            .accessibilityIdentifier("viewer.pdf.speech.timer")
            button("Stop Reading Aloud", "xmark") { speech.stop() }
        }
        .font(.body.weight(.semibold))
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
        .buttonStyle(.plain)
        .padding(.horizontal, 6)
        .background(.regularMaterial, in: .capsule)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("viewer.pdf.speech")
    }

    static func speed(_ percent: Int) -> String {
        (Double(percent) / 100).formatted(.number.precision(.fractionLength(0...2))) + "×"
    }

    private func button(_ words: LocalizedStringKey, _ symbol: String, _ act: @escaping () -> Void) -> some View {
        Button(action: act) {
            Label(words, systemImage: symbol).labelStyle(.iconOnly)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(.rect)
        }
        .accessibilityIdentifier("viewer.pdf.speech.\(symbol)")
    }
}
