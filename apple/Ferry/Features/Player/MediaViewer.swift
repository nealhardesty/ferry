import AVKit
import FerryCore
import SwiftUI

/// Video and audio (SPEC §22.1): the system player, fed by the core's
/// loopback server, so a film on a server or inside a vault plays and
/// seeks without being downloaded (SPEC §9.5).
struct MediaViewer: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.scenePhase) private var scenePhase
    /// Inside a slideshow that is playing, a film starts by itself.
    @Environment(\.slideshowPlaying) private var slideshowPlaying
    /// What the pane's bar says of the file: whether it is to be silent.
    @Environment(ViewerChrome.self) private var chrome: ViewerChrome?
    @Environment(BrowsePane.self) private var pane: BrowsePane?
    @Environment(PaneDeck.self) private var deck: PaneDeck?
    let context: ViewerContext

    @State private var session: PlaybackSession?

    var body: some View {
        Group {
            if let session {
                switch session.state {
                case .failed(let error):
                    ErrorState(title: "Could not play “\(context.item.name)”", error: error) {
                        Task { await session.open() }
                    }
                case .preparing, .ready:
                    SystemPlayer(
                        session: session, mayBeSmall: !services.isVault(context.item.locationId),
                        // The film is back where it came from: that pane is
                        // shown, and in use.
                        comesBack: { if let deck, let pane { deck.use(pane.id) } }
                    )
                        .ignoresSafeArea(edges: .bottom)
                        .overlay {
                            if FileKind(context.item) == .audio {
                                AudioPlate(name: context.item.name)
                                    .allowsHitTesting(false)
                            }
                        }
                        .overlay {
                            if session.state == .preparing { ProgressView().controlSize(.large) }
                        }
                }
            } else {
                ProgressView()
            }
        }
        .task {
            // Sound plays whatever the ring switch says, as a player's should.
            try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
            let made = PlaybackSession(item: context.item, core: services.core)
            made.player.isMuted = chrome?.isSilent ?? false
            session = made
            await made.open()
            if slideshowPlaying { made.player.play() }
        }
        .task {
            // A film that plays is being watched, though nobody touches it.
            while !Task.isCancelled {
                if let player = session?.player, player.rate > 0 { chrome?.used() }
                try? await Task.sleep(for: .seconds(5))
            }
        }
        .onChange(of: chrome?.isSilent) { _, silent in session?.player.isMuted = silent ?? false }
        .onChange(of: slideshowPlaying) { _, playing in
            if playing { session?.player.play() } else { session?.player.pause() }
        }
        .onDisappear {
            let closing = session
            session = nil
            Task { await closing?.close() }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active, let session { Task { await session.returnedToForeground() } }
        }
    }
}

private struct SystemPlayer: UIViewControllerRepresentable {
    let session: PlaybackSession
    /// Whether it may go on in the system's small window. Not a film in a
    /// vault: while it is paused out there Ferry may be suspended, and could
    /// not close the window when the vault locks (SPEC §10.5).
    let mayBeSmall: Bool
    let comesBack: () -> Void

    func makeCoordinator() -> SmallWindow { SmallWindow(session: session) }

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let controller = AVPlayerViewController()
        controller.player = session.player
        controller.delegate = context.coordinator
        controller.allowsPictureInPicturePlayback = mayBeSmall
        return controller
    }

    func updateUIViewController(_ controller: AVPlayerViewController, context: Context) {
        context.coordinator.comesBack = comesBack
        if controller.allowsPictureInPicturePlayback != mayBeSmall {
            controller.allowsPictureInPicturePlayback = mayBeSmall
        }
    }

    /// The viewer is closed: so is the small window.
    static func dismantleUIViewController(_ controller: AVPlayerViewController, coordinator: SmallWindow) {
        controller.allowsPictureInPicturePlayback = false
        controller.player = nil
    }
}

/// What the system tells of its small window, picture in picture.
@MainActor
private final class SmallWindow: NSObject, AVPlayerViewControllerDelegate {
    private let session: PlaybackSession
    var comesBack: () -> Void = {}

    init(session: PlaybackSession) { self.session = session }

    private func small(_ small: Bool) {
        session.becomesSmall(small, isAway: UIApplication.shared.applicationState == .background)
    }

    func playerViewControllerWillStartPictureInPicture(_ controller: AVPlayerViewController) { small(true) }

    func playerViewController(
        _ controller: AVPlayerViewController, failedToStartPictureInPictureWithError error: any Error
    ) { small(false) }

    func playerViewControllerDidStopPictureInPicture(_ controller: AVPlayerViewController) { small(false) }

    func playerViewController(
        _ controller: AVPlayerViewController,
        restoreUserInterfaceForPictureInPictureStopWithCompletionHandler done: @escaping (Bool) -> Void
    ) {
        comesBack()
        done(true)
    }
}

/// Something to look at while a sound plays.
private struct AudioPlate: View {
    let name: String

    var body: some View {
        VStack(spacing: 16) {
            Image(systemName: "waveform")
                .font(.system(size: 72, weight: .light))
                .foregroundStyle(.white.opacity(0.85))
                .accessibilityHidden(true)
            Text(verbatim: FileNames.split(name).stem)
                .font(.title3.weight(.medium))
                .foregroundStyle(.white)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 32)
        }
        .offset(y: -40)
    }
}
