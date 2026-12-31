import FerryCore
import SwiftUI

/// "Where should this go?" for something shared to Ferry with no place
/// chosen, or whose place could not take it (SPEC §21.6).
struct ShareInboxSheet: View {
    @Environment(BrowseServices.self) private var services
    let parcel: ShareInbox.Parcel
    @State private var choosing = false
    @State private var confirmsDiscard = false

    private var inbox: ShareInboxModel { services.shareInbox }

    var body: some View {
        NavigationStack {
            List {
                if let problem = inbox.problem[parcel.id] {
                    Section {
                        Label {
                            VStack(alignment: .leading, spacing: 3) {
                                Text("Could not save to \(parcel.manifest.destination?.label ?? "")")
                                    .font(.body.weight(.medium))
                                Text(problem.advice)
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            }
                        } icon: {
                            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("share-inbox.problem")
                    }
                }
                Section {
                    ForEach(parcel.files, id: \.self) { file in
                        Label {
                            Text(verbatim: file.lastPathComponent)
                        } icon: {
                            Image(systemName: FileKind(extension: file.pathExtension).symbol)
                        }
                    }
                } header: {
                    Text("Shared \(parcel.manifest.created.formatted(.relative(presentation: .named)))")
                } footer: {
                    Text("These are kept on this device until you choose where they go.")
                }
                Section {
                    Button {
                        choosing = true
                    } label: {
                        Label("Choose Where…", systemImage: "folder")
                    }
                    .accessibilityIdentifier("share-inbox.choose")
                    Button(role: .destructive) {
                        confirmsDiscard = true
                    } label: {
                        Label("Discard", systemImage: "trash")
                    }
                    .accessibilityIdentifier("share-inbox.discard")
                }
            }
            .navigationTitle("Shared to Ferry")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Later") { inbox.later() }
                        .accessibilityIdentifier("share-inbox.later")
                }
            }
            .confirmationDialog(
                "Discard what was shared?", isPresented: $confirmsDiscard, titleVisibility: .visible
            ) {
                Button("Discard", role: .destructive) { inbox.discard(parcel) }
            } message: {
                Text("The copy Ferry was given is removed. The original, in the app it came from, is not touched.")
            }
            .sheet(isPresented: $choosing) {
                DestinationPicker(request: DestinationRequest(locationId: 0, paths: [], move: false, incoming: true)) {
                    place in
                    Task { await inbox.choose(place, for: parcel, named: services.ref(place).title) }
                }
                .environment(services)
            }
        }
        .accessibilityIdentifier("share-inbox")
        .interactiveDismissDisabled()
    }
}

/// One line, for a few seconds, when something shared has been handed to
/// the transfer queue. Transfers shows how it goes from there.
struct ShareNotice: View {
    let text: String
    var symbol = "tray.and.arrow.down.fill"
    let dismiss: () -> Void

    var body: some View {
        Label {
            Text(verbatim: text)
        } icon: {
            Image(systemName: symbol)
        }
        .font(.subheadline.weight(.medium))
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(.regularMaterial, in: .capsule)
        .overlay(Capsule().strokeBorder(.separator))
        .padding(.bottom, 64)
        .transition(.move(edge: .bottom).combined(with: .opacity))
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("share-inbox.notice")
        .onTapGesture(perform: dismiss)
        .task {
            AccessibilityNotification.Announcement(text).post()
            try? await Task.sleep(for: .seconds(5))
            dismiss()
        }
    }
}
