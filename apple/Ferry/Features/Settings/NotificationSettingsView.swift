import SwiftUI

/// Settings › Notifications (SPEC §18, §21.4): which of the things Ferry
/// has to say become notifications. Ferry notifies only about what needs
/// a person, and each kind can be turned off.
struct NotificationSettingsView: View {
    @Environment(SetupSession.self) private var setup

    var body: some View {
        let settings = setup.settings
        Form {
            Section {
                NotificationPermissionRow()
            } footer: {
                Text("Ferry posts every notification itself, on this device. Nothing is sent through a server.")
            }

            Section {
                Toggle("A Scheduled Sync Is Overdue", isOn: binding(settings, .notifyOverdue))
                    .accessibilityIdentifier("settings.notify.overdue")
                Toggle("A Sync Stopped to Ask You", isOn: binding(settings, .notifyNeedsApproval))
                    .accessibilityIdentifier("settings.notify.approval")
                Toggle("A Sync Found Conflicts", isOn: binding(settings, .notifyConflict))
                    .accessibilityIdentifier("settings.notify.conflict")
                Toggle("A Sync Failed", isOn: binding(settings, .notifyRunFailed))
                    .accessibilityIdentifier("settings.notify.failed")
                Toggle("A Sync Is Waiting for a Locked Vault", isOn: binding(settings, .notifyLockedVault))
                    .accessibilityIdentifier("settings.notify.vault")
                Toggle("A Background Sync Finished", isOn: binding(settings, .notifyRunFinished))
                    .accessibilityIdentifier("settings.notify.finished")
            } header: {
                Text("Tell me when")
            } footer: {
                Text(
                    "A sign-in that has expired is always told: nothing of that account syncs until it is renewed. “A Background Sync Finished” is off unless you want to hear about every quiet success."
                )
            }

            Section {
                Text(
                    "The number on Ferry’s icon counts the syncs that have stopped to ask you and the conflicts not yet settled. It is zero when nothing needs you."
                )
                .font(.subheadline)
            } header: {
                Text("Badge")
            }

            Section {
                HandbookLink(.notifications)
            }
        }
        .navigationTitle("Notifications")
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("settings.notifications.screen")
    }
}
