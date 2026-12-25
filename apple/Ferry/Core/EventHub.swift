import FerryCore
import Synchronization

/// The app's one subscription to the core's events (ARCHITECTURE §5.2),
/// fanned out to whoever is listening.
///
/// The core calls `onEvent` from its own threads. Each interested screen
/// asks for a `stream()` and reads it with `for await`; a stream ends when
/// its reader stops or the core stops.
final class EventHub: EventListener {
    private struct State {
        var next = 0
        var readers: [Int: AsyncStream<Event>.Continuation] = [:]
        var finished = false
    }

    private let state = Mutex(State())

    /// A stream of every event from now on.
    func stream() -> AsyncStream<Event> {
        // A reader that falls behind keeps the newest events; the core does
        // the same on its side and says so with `Event.missed`.
        let (stream, continuation) = AsyncStream.makeStream(
            of: Event.self,
            bufferingPolicy: .bufferingNewest(512)
        )
        let id: Int? = state.withLock { state in
            if state.finished { return nil }
            state.next += 1
            state.readers[state.next] = continuation
            return state.next
        }
        guard let id else {
            continuation.finish()
            return stream
        }
        continuation.onTermination = { [weak self] _ in
            self?.state.withLock { _ = $0.readers.removeValue(forKey: id) }
        }
        return stream
    }

    // MARK: EventListener

    func onEvent(event: Event) {
        let readers = state.withLock { state -> [AsyncStream<Event>.Continuation] in
            if event == .stopped { state.finished = true }
            let readers = Array(state.readers.values)
            if state.finished { state.readers.removeAll() }
            return readers
        }
        for reader in readers {
            reader.yield(event)
            if event == .stopped { reader.finish() }
        }
    }
}
