import SwiftUI

extension View {
    /// At least 44 points each way, the smallest a finger hits reliably.
    /// For the label of a button outside a system bar, which is only as
    /// large as its symbol: a navigation bar enlarges its buttons itself,
    /// and the iPad's own bars over a pane do not.
    func tapArea() -> some View {
        frame(minWidth: 44, minHeight: 44).contentShape(.rect)
    }
}
