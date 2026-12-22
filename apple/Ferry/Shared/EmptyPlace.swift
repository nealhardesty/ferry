import SwiftUI

/// The empty state of a list (SPEC §16.4): one line saying what belongs
/// here. The button that adds the first one joins it when that feature
/// exists; until then the line says the truth, that it is on its way.
struct EmptyPlace: View {
    let title: LocalizedStringResource
    let symbol: String
    let message: LocalizedStringResource

    var body: some View {
        ContentUnavailableView {
            Label {
                Text(title)
            } icon: {
                Image(systemName: symbol)
            }
        } description: {
            Text(message)
        }
    }
}
