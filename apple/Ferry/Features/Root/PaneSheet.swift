import FerryCore
import SwiftUI

/// A larger screen that belongs to a pane: a repository, a form, Transfers.
struct PaneSheetRequest: Identifiable {
    let id: AnyHashable
    /// Whether what was filled in is lost when it closes.
    let isForm: Bool
    let content: AnyView
    /// It closed, by its own button or because its pane went on.
    let closed: () -> Void
}

extension View {
    /// A sheet that, with two panes, stays in the pane it was opened from
    /// (SPEC §16.1). With one pane it is the system's sheet.
    ///
    /// Not for a short question (a name, a password, which folder): those
    /// are the system's sheets always.
    func paneSheet<Item: Identifiable, Content: View>(
        item: Binding<Item?>, isForm: Bool = false, @ViewBuilder content: @escaping (Item) -> Content
    ) -> some View {
        modifier(PaneSheet(item: item, isForm: isForm, screen: content))
    }

    func paneSheet<Content: View>(
        _ name: String, isPresented: Binding<Bool>, isForm: Bool = false, @ViewBuilder content: @escaping () -> Content
    ) -> some View {
        paneSheet(
            item: Binding(
                get: { isPresented.wrappedValue ? PaneSheetName(id: name) : nil },
                set: { isPresented.wrappedValue = $0 != nil }), isForm: isForm
        ) { _ in content() }
    }
}

private struct PaneSheetName: Identifiable {
    let id: String
}

private struct PaneSheet<Item: Identifiable, Screen: View>: ViewModifier {
    @Environment(PaneDeck.self) private var deck: PaneDeck?
    @Binding var item: Item?
    let isForm: Bool
    @ViewBuilder let screen: (Item) -> Screen
    /// The pane it was put in, when there were two as it opened: it stays
    /// there also when the other pane closes.
    @State private var home: BrowsePane?

    private var isInPane: Bool { home != nil || deck?.hasTwo == true }

    func body(content: Content) -> some View {
        content
            .sheet(item: Binding(get: { isInPane ? nil : item }, set: { item = $0 }), content: screen)
            .onChange(of: item.map { AnyHashable($0.id) }, initial: true) { _, id in place(id) }
    }

    private func place(_ id: AnyHashable?) {
        guard let id, let item else {
            if let home, home.sheet != nil { home.sheet = nil }
            home = nil
            return
        }
        guard isInPane, let pane = home ?? deck?.inUse else { return }
        home = pane
        // One screen at a time: another that is open there gives way.
        let before = pane.sheet
        pane.sheet = PaneSheetRequest(
            id: id, isForm: isForm, content: AnyView(screen(item)),
            closed: {
                home = nil
                self.item = nil
            })
        if let before, before.id != id { before.closed() }
    }
}

/// Something else was asked for while a form is open in its place.
struct LeaveRequest {
    let go: () -> Void
}
