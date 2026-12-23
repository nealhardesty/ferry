import SwiftUI

/// About (SPEC §16.2): the version, build and commit, exactly as the core
/// reports them (SPEC §24.1), so the app, the command-line tool and a bug
/// report always agree.
struct AboutView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Form {
            Section {
                VStack(spacing: 12) {
                    Image(.ferryMark)
                        .resizable()
                        .frame(width: 96, height: 96)
                        .clipShape(.rect(cornerRadius: 22, style: .continuous))
                        .accessibilityHidden(true)
                    Text(verbatim: "Ferry")
                        .font(.title.bold())
                    Text("Files that make the crossing on their own.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 8)
                .listRowBackground(Color.clear)
            }

            Section {
                LabeledContent("Version") {
                    Text(verbatim: model.build.summary())
                        .monospacedDigit()
                        .textSelection(.enabled)
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("about.version")
                if model.build.isPrerelease() {
                    Label("This is a test build.", systemImage: "hammer")
                        .foregroundStyle(.secondary)
                }
            } footer: {
                Text("Version, build number and commit. Quote all three when reporting a problem.")
            }

            Section {
                Label {
                    Text(
                        "Ferry's Cryptomator support is written from the published format and has not been audited. Keep a second copy of anything you cannot afford to lose."
                    )
                } icon: {
                    Image(systemName: "exclamationmark.shield")
                }
                .font(.footnote)
            }

            Section {
                NavigationLink {
                    AcknowledgementsView()
                } label: {
                    Label("Acknowledgements", systemImage: "heart.text.square")
                }
                .accessibilityIdentifier("about.acknowledgements")
            }
        }
        .navigationTitle("About Ferry")
        .navigationBarTitleDisplayMode(.inline)
    }
}

#if DEBUG
    #Preview {
        NavigationStack { AboutView() }.environment(AppModel(core: PreviewCore()))
    }
#endif

/// The notices of the open-source work in the app, as their licences ask.
/// The text is `Resources/Acknowledgements.txt`: a package added to
/// `project.yml` adds its notice there (ARCHITECTURE §14).
struct AcknowledgementsView: View {
    static var text: String {
        guard let url = Bundle.main.url(forResource: "Acknowledgements", withExtension: "txt"),
            let text = try? String(contentsOf: url, encoding: .utf8)
        else { return "" }
        return text
    }

    var body: some View {
        ScrollView {
            Text(verbatim: Self.text)
                .font(.caption.monospaced())
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
        }
        .navigationTitle("Acknowledgements")
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("about.acknowledgements.text")
    }
}
