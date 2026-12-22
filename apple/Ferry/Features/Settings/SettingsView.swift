import SwiftUI

/// The screens inside Settings.
enum SettingsRoute: Hashable, Sendable {
    case about
    case diagnostics
}

/// Settings (SPEC §18). The groups of settings arrive with the features
/// they configure; Diagnostics and About are here from the start.
struct SettingsView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        @Bindable var model = model
        NavigationStack(path: $model.settingsPath) {
            Form {
                Section {
                    NavigationLink(value: SettingsRoute.diagnostics) {
                        Label("Diagnostics", systemImage: "stethoscope")
                    }
                    .accessibilityIdentifier("settings.diagnostics")
                    NavigationLink(value: SettingsRoute.about) {
                        Label("About Ferry", systemImage: "info.circle")
                    }
                    .accessibilityIdentifier("settings.about")
                }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .accessibilityIdentifier("settings.done")
                }
            }
            .navigationDestination(for: SettingsRoute.self) { route in
                switch route {
                case .about: AboutView()
                case .diagnostics: DiagnosticsView()
                }
            }
        }
    }
}

#Preview {
    SettingsView().environment(AppModel(core: PreviewCore()))
}
