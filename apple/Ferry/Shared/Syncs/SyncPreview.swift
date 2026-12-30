#if DEBUG
    import SwiftUI

    /// Puts a sync screen in a preview or a test host: the stand-in core, the
    /// app's model and a started `SyncsSession`.
    ///
    ///     #Preview { NavigationStack { SyncsView() }.syncPreview() }
    struct SyncPreviewHost: ViewModifier {
        @State private var model: AppModel
        @State private var session: SyncsSession

        init(core: PreviewCore) {
            _model = State(initialValue: AppModel(core: core))
            _session = State(initialValue: SyncsSession(core: core))
        }

        func body(content: Content) -> some View {
            content
                .environment(model)
                .environment(session)
                .environment(session.deck.inUse)
                .task { await session.start() }
        }
    }

    extension View {
        func syncPreview(_ core: PreviewCore = PreviewCore()) -> some View {
            modifier(SyncPreviewHost(core: core))
        }
    }
#endif
