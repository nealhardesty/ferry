import AVFoundation
import FerryCore
import Observation
import UIKit

/// One file being played from the core's loopback server (SPEC §9.5), and
/// the life of its address, which follows ferry-serve's rules for apps:
///
/// 1. Register when the player opens, release when it closes. An address
///    is never kept for later.
/// 2. Renew while the player is on screen: playback renews by itself, a
///    paused player does not. If renewing fails, register again and
///    replace the player's item.
/// 3. The address is a secret. It goes to the player and nowhere else: it
///    is never logged, shown or copied. The registration number is what
///    names it.
/// 4. After the app returns to the screen, ask the core to check its
///    listener; if every address is gone, register again.
@MainActor
@Observable
final class PlaybackSession {
    enum State: Equatable {
        case preparing
        case ready
        case failed(FerryError)
    }

    let player = AVPlayer()
    private(set) var state = State.preparing

    private let core: any BrowseCore
    private let item: BrowseItem
    private var registration: UInt64?
    private var renewer: Task<Void, Never>?
    private var closed = false
    /// How many times an address was registered. For tests.
    private(set) var registrations = 0

    /// The film is in the system's small window, or on its way there: then
    /// it goes on when Ferry is left, and only then.
    @ObservationIgnored private(set) var isSmall = false

    @ObservationIgnored private var watch: NSKeyValueObservation?
    @ObservationIgnored private var gives: NSObjectProtocol?
    @ObservationIgnored private var leaves: NSObjectProtocol?

    private static let all = NSHashTable<PlaybackSession>.weakObjects()
    /// Whether any film or sound of Ferry's plays now.
    static var isAnyPlaying: Bool { all.allObjects.contains { $0.player.rate > 0 } }

    init(item: BrowseItem, core: any BrowseCore) {
        self.item = item
        self.core = core
        Self.all.add(self)
        // Read Aloud and the player do not talk at once: the one that
        // began last goes on (SPEC §22.10).
        watch = player.observe(\.rate, options: [.new, .old]) { [weak self] _, change in
            guard change.oldValue == 0, (change.newValue ?? 0) > 0 else { return }
            Task { @MainActor in
                // Nor may the lock screen's button start it out there.
                if UIApplication.shared.applicationState == .background { self?.left() }
            }
            NotificationCenter.default.post(name: .ferryPlayerStarted, object: nil)
        }
        gives = NotificationCenter.default.addObserver(
            forName: .ferrySpeechStarted, object: nil, queue: .main
        ) { [weak player] _ in MainActor.assumeIsolated { player?.pause() } }
        // The declaration for sound in the background is Read Aloud's: what
        // plays here stops when Ferry is left (SPEC §22.1).
        leaves = NotificationCenter.default.addObserver(
            forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main
        ) { [weak self] _ in MainActor.assumeIsolated { self?.left() } }
    }

    /// Ferry is not on the screen.
    func left() {
        if !isSmall { player.pause() }
    }

    /// The small window comes, or has gone. Closed out there, its film does
    /// not go on unseen.
    func becomesSmall(_ small: Bool, isAway: Bool) {
        isSmall = small
        if !small, isAway { player.pause() }
    }

    isolated deinit {
        if let gives { NotificationCenter.default.removeObserver(gives) }
        if let leaves { NotificationCenter.default.removeObserver(leaves) }
    }

    /// Registers the file and hands its address to the player.
    func open() async {
        guard registration == nil, !closed else { return }
        await register(resumingAt: nil)
    }

    private func register(resumingAt time: CMTime?) async {
        state = .preparing
        do {
            let playing = try await core.playAddress(locationId: item.locationId, path: item.path)
            guard !closed else {
                await core.playRelease(registration: playing.registration)
                return
            }
            guard let url = URL(string: playing.url) else {
                await core.playRelease(registration: playing.registration)
                throw FerryError.Internal(
                    detail: ErrorDetail(code: "play.address.unreadable", retryable: true, path: nil, message: nil))
            }
            registration = playing.registration
            registrations += 1
            player.replaceCurrentItem(with: AVPlayerItem(asset: AVURLAsset(url: url)))
            if let time, time.isValid { await player.seek(to: time) }
            state = .ready
            keepAlive(every: max(10, playing.idleSeconds / 3))
        } catch let error as FerryError {
            state = .failed(error)
        } catch {
            state = .failed(.unexpected(error))
        }
    }

    /// Renews at least three times as often as the address would expire.
    private func keepAlive(every seconds: UInt64) {
        renewer?.cancel()
        renewer = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(Int(seconds)))
                guard !Task.isCancelled, let self else { return }
                await self.renew()
            }
        }
    }

    /// Keeps the address alive; if it has expired, takes a new one and
    /// carries on from where the player was.
    func renew() async {
        guard let registration, !closed else { return }
        do {
            try await core.playRenew(registration: registration)
        } catch {
            await reopen()
        }
    }

    /// Call when the scene becomes active again with the player still open:
    /// iOS suspends listening sockets in the background (SPEC §12.7).
    func returnedToForeground() async {
        guard registration != nil, !closed else { return }
        let alive = (try? await core.playRecover()) ?? false
        if !alive { await reopen() }
    }

    private func reopen() async {
        let time = player.currentTime()
        let wasPlaying = player.rate > 0
        if let old = registration { await core.playRelease(registration: old) }
        registration = nil
        await register(resumingAt: time)
        if wasPlaying, state == .ready { player.play() }
    }

    /// Stops playing and gives the address back. Nothing of the file stays
    /// in the core's memory after this.
    func close() async {
        closed = true
        renewer?.cancel()
        renewer = nil
        player.pause()
        player.replaceCurrentItem(with: nil)
        if let registration {
            self.registration = nil
            await core.playRelease(registration: registration)
        }
    }
}
