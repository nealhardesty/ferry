import UIKit

/// Keeps the screen from going dark while something is being watched or
/// read. Two panes may both ask: it goes on until neither does.
@MainActor
enum ScreenAwake {
    /// Weakly: one that is gone asks for nothing.
    private static let holders = NSHashTable<AnyObject>.weakObjects()

    static func hold(_ on: Bool, for holder: AnyObject) {
        if on { holders.add(holder) } else { holders.remove(holder) }
        refresh()
    }

    static func refresh() { UIApplication.shared.isIdleTimerDisabled = !holders.allObjects.isEmpty }

    static func isHeld(by holder: AnyObject) -> Bool { holders.contains(holder) }
}

/// Something that can hold the screen on without being an object itself.
@MainActor
final class AwakeHold {
    func set(_ on: Bool) { ScreenAwake.hold(on, for: self) }
}
