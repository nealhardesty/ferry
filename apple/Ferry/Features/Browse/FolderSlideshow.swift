import AVFoundation
import FerryCore
import SwiftUI

/// Whether a slideshow is playing around a viewer. A film then starts by
/// itself, and the slideshow moves on when it has played to its end.
extension EnvironmentValues {
    @Entry var slideshowPlaying = false
}

/// What the slideshow keeps between folders and launches.
enum SlideshowPace {
    /// The app's own setting, kept in the core's database with the rest
    /// (SPEC §18) and so carried by a configuration export.
    static let key = "app.slideshow.seconds"
    static let choices = [2, 4, 8, 15]
    static let fallback = 4

    static func read(_ core: any SetupCore) async -> Int {
        guard let json = try? await core.settingJSON(key: key), let seconds = Int(json), choices.contains(seconds)
        else { return fallback }
        return seconds
    }
}

/// Which of a folder's rows a slideshow shows: pictures and films
/// (SPEC §17.4). Sound alone has nothing to show, and a damaged file or
/// one that is not on this device cannot be opened.
enum SlideshowItems {
    static func of(_ items: [BrowseItem]) -> [BrowseItem] {
        items.filter { item in
            guard item.kind == .file, !item.isDamaged, item.source == nil else { return false }
            let kind = FileKind(item)
            return kind == .image || kind == .video
        }
    }
}

/// The slideshow view of a folder (SPEC §17.4): its pictures and films, one
/// at a time over the whole screen.
///
/// Swipe to move; play to let it move by itself; Full Screen leaves only
/// the picture, and a tap brings the controls back. A picture stays for the time chosen; a film plays to its end.
/// The pages are made as they come into view, so a folder of thousands of
/// pictures costs no more than one of ten.
struct FolderSlideshow: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @Bindable var model: FolderModel
    /// The controls and the bars are hidden: only the picture shows.
    @Binding var immersed: Bool

    @State private var current: String?
    @State private var playing = false
    @State private var awake = AwakeHold()
    @State private var seconds = SlideshowPace.fallback
    /// Counts up each time the picture should be held again from now.
    @State private var beat = 0

    private var media: [BrowseItem] { SlideshowItems.of(model.items) }

    var body: some View {
        let media = media
        Group {
            if media.isEmpty {
                empty
            } else {
                stage(media)
            }
        }
        .task { seconds = await SlideshowPace.read(services.core) }
        .onDisappear {
            playing = false
            immersed = false
            awake.set(false)
        }
        .onChange(of: playing) { _, on in
            // A slideshow that plays keeps the screen awake, as a film does.
            awake.set(on)
            if !on { immersed = false }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active { playing = false }
        }
    }

    // MARK: Nothing to show

    private var empty: some View {
        ContentUnavailableView {
            Label("No pictures or films here", systemImage: "photo.on.rectangle.angled")
        } description: {
            Text("The slideshow shows a folder's pictures and films. This folder holds none.")
        } actions: {
            Button("Show as List") { Task { await model.setView(.list) } }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("slideshow.as-list")
        }
        .accessibilityIdentifier("slideshow.empty")
    }

    // MARK: The stage

    private func index(in media: [BrowseItem]) -> Int {
        media.firstIndex { $0.path == current } ?? 0
    }

    private func stage(_ media: [BrowseItem]) -> some View {
        let here = index(in: media)
        let item = media[here]
        return ScrollView(.horizontal) {
            LazyHStack(spacing: 0) {
                ForEach(media, id: \.path) { item in
                    ViewerPage(item: item, editing: false)
                        .containerRelativeFrame([.horizontal, .vertical])
                        .environment(\.slideshowPlaying, playing)
                        .id(item.path)
                }
            }
            .scrollTargetLayout()
        }
        .scrollTargetBehavior(.paging)
        .scrollPosition(id: $current)
        // On the pictures alone: an identifier on the whole view would
        // replace those of the controls drawn over them.
        .accessibilityIdentifier("folder.slideshow")
        // Said, and still there when the controls are not.
        .accessibilityLabel(Text("Slideshow"))
        .accessibilityValue(Text("\(here + 1) of \(media.count)"))
        // On the pictures, before the controls are laid over them: set
        // on the whole, the actions would be given to each control too.
        .accessibilityAction(named: Text("Next")) { step(1, in: media) }
        .accessibilityAction(named: Text("Previous")) { step(-1, in: media) }
        .scrollIndicators(.hidden)
        // A hair clear of the bars: a scroll view that touches them reaches
        // under them, and a picture then lay below its place, under the tab
        // bar, once the sync strip had come or gone.
        .padding(.vertical, immersed ? 0 : 1)
        .background(.black.opacity(immersed ? 1 : 0))
        .ignoresSafeArea(edges: immersed ? .all : [])
        // With only the picture showing, a tap brings the controls back.
        // (Not the other way: a double tap is how a picture is zoomed.)
        .simultaneousGesture(
            TapGesture().onEnded {
                guard immersed else { return }
                if reduceMotion {
                    immersed = false
                } else {
                    withAnimation(.easeInOut(duration: 0.2)) { immersed = false }
                }
            }
        )
        .overlay(alignment: .bottom) {
            if !immersed {
                controls(media, here: here, item: item)
                    .transition(.opacity.combined(with: .move(edge: .bottom)))
            }
        }
        .overlay(alignment: .top) {
            if !immersed, otherCount(media) > 0 {
                Text("Not shown, because not a picture or a film: \(otherCount(media))")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(.thinMaterial, in: .capsule)
                    .padding(.top, 8)
                    .accessibilityIdentifier("slideshow.others")
            }
        }
        .onAppear { if current == nil { current = media.first?.path } }
        .onChange(of: model.sight, initial: true) { _, sight in if let sight { current = sight.path } }
        .onChange(of: current) { _, path in
            beat += 1
            // The rows are paged: more are asked for near the end.
            if let path, model.hasMore, let item = model.items.first(where: { $0.path == path }) {
                Task { await model.loadMoreIfNeeded(after: item) }
            }
        }
        .task(id: Hold(playing: playing, beat: beat, seconds: seconds)) {
            // A picture is held for the time chosen; a film is waited for.
            guard playing, FileKind(item) != .video else { return }
            try? await Task.sleep(for: .seconds(seconds))
            if !Task.isCancelled { step(1, in: media) }
        }
        .onReceive(NotificationCenter.default.publisher(for: AVPlayerItem.didPlayToEndTimeNotification)) { _ in
            if playing, FileKind(item) == .video { step(1, in: media) }
        }
        .background { shortcuts(media) }
    }

    private struct Hold: Equatable {
        var playing: Bool
        var beat: Int
        var seconds: Int
    }

    private func otherCount(_ media: [BrowseItem]) -> Int { max(0, model.items.count - media.count) }

    /// Moves by one, round the ends.
    private func step(_ by: Int, in media: [BrowseItem]) {
        guard !media.isEmpty else { return }
        let next = (index(in: media) + by + media.count) % media.count
        if reduceMotion { current = media[next].path } else { withAnimation { current = media[next].path } }
    }

    // MARK: Controls

    private func controls(_ media: [BrowseItem], here: Int, item: BrowseItem) -> some View {
        VStack(spacing: 8) {
            Text(verbatim: item.name)
                .font(.footnote.weight(.medium))
                .lineLimit(1)
                .truncationMode(.middle)
                .accessibilityIdentifier("slideshow.name")
            HStack(spacing: 4) {
                Button {
                    step(-1, in: media)
                } label: {
                    Label("Previous", systemImage: "backward.end.fill")
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(.rect)
                }
                .accessibilityIdentifier("slideshow.previous")
                Button {
                    playing.toggle()
                    if playing {
                        beat += 1
                        if reduceMotion { immersed = true } else { withAnimation { immersed = true } }
                    }
                } label: {
                    Label(playing ? "Pause" : "Play", systemImage: playing ? "pause.fill" : "play.fill")
                        .font(.title2)
                        .frame(minWidth: 44, minHeight: 44)
                }
                .accessibilityIdentifier("slideshow.play")
                Button {
                    step(1, in: media)
                } label: {
                    Label("Next", systemImage: "forward.end.fill")
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(.rect)
                }
                .accessibilityIdentifier("slideshow.next")
                Text("\(here + 1) of \(media.count)")
                    .font(.footnote.weight(.medium))
                    .monospacedDigit()
                    .accessibilityIdentifier("slideshow.position")
                Button {
                    if reduceMotion {
                        immersed = true
                    } else {
                        withAnimation(.easeInOut(duration: 0.2)) { immersed = true }
                    }
                } label: {
                    Label("Full Screen", systemImage: "arrow.up.left.and.arrow.down.right")
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(.rect)
                }
                .accessibilityIdentifier("slideshow.full-screen")
                Menu {
                    Picker("Each Picture Stays", selection: paceBinding) {
                        ForEach(SlideshowPace.choices, id: \.self) { seconds in
                            Text("^[\(seconds) second](inflect: true)").tag(seconds)
                        }
                    }
                    Button {
                        services.open(item, among: media)
                    } label: {
                        Label("Open in the Viewer", systemImage: "doc.viewfinder")
                    }
                } label: {
                    Label("Slideshow Options", systemImage: "timer")
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(.rect)
                }
                .accessibilityIdentifier("slideshow.options")
            }
            .labelStyle(.iconOnly)
            .frame(minHeight: 44)
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 10)
        .background(.regularMaterial, in: .rect(cornerRadius: 18, style: .continuous))
        .padding(.horizontal, 12)
        .padding(.bottom, 10)
    }

    private var paceBinding: Binding<Int> {
        Binding(
            get: { seconds },
            set: { chosen in
                seconds = chosen
                let core = services.core
                Task { try? await core.setSetting(key: SlideshowPace.key, json: "\(chosen)") }
            })
    }

    /// Arrow keys move, Space plays and pauses, Escape brings the controls
    /// back (SPEC §22.8).
    private func shortcuts(_ media: [BrowseItem]) -> some View {
        Group {
            Button("Next") { step(1, in: media) }
                .keyboardShortcut(.rightArrow, modifiers: [])
            Button("Previous") { step(-1, in: media) }
                .keyboardShortcut(.leftArrow, modifiers: [])
            Button("Play or Pause") {
                playing.toggle()
                if playing { beat += 1 }
            }
            .keyboardShortcut(.space, modifiers: [])
            Button("Show Controls") {
                immersed = false
                playing = false
            }
            .keyboardShortcut(.escape, modifiers: [])
        }
        .opacity(0)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}
