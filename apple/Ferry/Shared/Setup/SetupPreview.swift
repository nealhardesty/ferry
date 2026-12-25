#if DEBUG
    import SwiftUI

    /// Everything a setup screen needs from the environment, over `PreviewCore`:
    /// for `#Preview` and for tests of views.
    ///
    ///     #Preview { SetupPreview { session in VaultsView() } }
    struct SetupPreview<Content: View>: View {
        @State private var model: AppModel
        @State private var session: SetupSession
        private let content: (SetupSession) -> Content

        init(
            scenario: PreviewScenario = .populated, services: SetupServices = .preview(),
            @ViewBuilder content: @escaping (SetupSession) -> Content
        ) {
            let core = PreviewCore(setup: PreviewSetup(scenario: scenario))
            _model = State(initialValue: AppModel(core: core))
            _session = State(initialValue: SetupSession(core: core, services: services))
            self.content = content
        }

        var body: some View {
            content(session)
                .environment(model)
                .environment(session)
                .task {
                    await model.start()
                    await session.start()
                }
        }
    }
#endif
