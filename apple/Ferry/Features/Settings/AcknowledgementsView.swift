import SwiftUI

/// The licence notices of the Rust crates linked into the app (SPEC §19.8).
///
/// `Resources/CoreAcknowledgements.json` is written by `make ios-notices`
/// from `core/Cargo.lock` with cargo-about, and is not in git. Each distinct
/// licence text is held once; a crate names its own by their place in
/// `texts`.
struct CoreNotices: Decodable, Sendable, Equatable {
    struct Crate: Decodable, Sendable, Equatable, Identifiable {
        var name: String
        var version: String
        /// The licence whose text ships: the choice made where the crate
        /// offered one.
        var licence: String
        /// Where the crate's source is. MPL-2.0 asks that it be said.
        var source: String
        var texts: [Int]

        var id: String { "\(name) \(version)" }
    }

    struct LicenceText: Decodable, Sendable, Equatable {
        var licence: String
        var name: String
        var text: String
    }

    var crates: [Crate]
    var texts: [LicenceText]

    /// The notices in a bundle, or `nil` when the file is missing or is not
    /// what `make ios-notices` writes.
    static func load(from bundle: Bundle = .main) -> CoreNotices? {
        guard let url = bundle.url(forResource: "CoreAcknowledgements", withExtension: "json"),
            let data = try? Data(contentsOf: url)
        else { return nil }
        return try? JSONDecoder().decode(CoreNotices.self, from: data)
    }

    /// The licence texts of one crate, in order. An index that points
    /// nowhere is left out and never a crash.
    func texts(of crate: Crate) -> [LicenceText] {
        crate.texts.compactMap { texts.indices.contains($0) ? texts[$0] : nil }
    }

    /// The crates whose name or licence holds what was typed, whatever
    /// its case: "tokio", or "MPL" for everything under that licence.
    func crates(matching query: String) -> [Crate] {
        let wanted = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !wanted.isEmpty else { return crates }
        let found = crates.filter {
            $0.name.localizedCaseInsensitiveContains(wanted) || $0.licence.localizedCaseInsensitiveContains(wanted)
        }
        // The crate of that name first, then those whose names begin with
        // it: "tokio" is asked for far more often than a crate that ends
        // in it, and the first rows are the ones above the keyboard.
        func rank(_ crate: Crate) -> Int {
            let name = crate.name.lowercased()
            let asked = wanted.lowercased()
            return name == asked ? 0 : name.hasPrefix(asked) ? 1 : 2
        }
        return found.enumerated().sorted { (rank($0.element), $0.offset) < (rank($1.element), $1.offset) }.map(
            \.element)
    }

    /// Whether whoever receives the app must be told where a crate's
    /// source is.
    static func asksForSource(_ crate: Crate) -> Bool { crate.licence.contains("MPL") }
}

/// libgit2, the C library that does the work of git (SPEC §11.1). The
/// generated list names only the Rust binding around it, so its own
/// licence, the GPL version 2 with a linking exception, is kept here:
/// `Resources/Acknowledgements-libgit2.txt` is its COPYING file, unchanged.
/// A new version of libgit2 brings a new copy.
enum LibGit2Notice {
    static let version = "2.0.0"
    static let source = "https://github.com/libgit2/libgit2"

    static var crate: CoreNotices.Crate {
        CoreNotices.Crate(
            name: "libgit2", version: version, licence: "GPL-2.0 with a linking exception", source: source, texts: [0])
    }

    static func text(from bundle: Bundle = .main) -> CoreNotices.LicenceText? {
        guard let url = bundle.url(forResource: "Acknowledgements-libgit2", withExtension: "txt"),
            let text = try? String(contentsOf: url, encoding: .utf8)
        else { return nil }
        return CoreNotices.LicenceText(licence: crate.licence, name: "COPYING", text: text)
    }
}

/// The notices of the open-source work in the app, as their licences ask
/// (SPEC §19.8): the editor's Swift packages, written by hand in
/// `Resources/Acknowledgements.txt` (ARCHITECTURE §14), the terminal's, and the core's
/// Rust crates, generated.
///
/// A list, each row opening its own text: one `Text` of a quarter of a
/// million characters lays out slowly and cannot be searched.
struct AcknowledgementsView: View {
    /// The editor's packages, written by hand.
    static var text: String { notice("Acknowledgements") }
    /// SwiftTerm's licence file, unchanged. A new version brings a new copy.
    static var terminalText: String { notice("Acknowledgements-SwiftTerm") }

    private static func notice(_ name: String) -> String {
        guard let url = Bundle.main.url(forResource: name, withExtension: "txt"),
            let text = try? String(contentsOf: url, encoding: .utf8)
        else { return "" }
        return text
    }

    @State private var notices: CoreNotices?
    @State private var loaded = false
    @State private var query = ""

    var body: some View {
        List {
            Section {
                NavigationLink {
                    NoticeTextView(title: "The Editor", text: Self.text)
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("The Editor")
                        Text("Runestone and the Tree-sitter grammars")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
                .accessibilityIdentifier("about.acknowledgements.editor")
                NavigationLink {
                    NoticeTextView(title: "The Terminal", text: Self.terminalText)
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("The Terminal")
                        Text(verbatim: "SwiftTerm")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
                .accessibilityIdentifier("about.acknowledgements.terminal")
                NavigationLink {
                    CrateNoticeView(crate: LibGit2Notice.crate, texts: LibGit2Notice.text().map { [$0] } ?? [])
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: "libgit2 \(LibGit2Notice.version)")
                        Text(verbatim: LibGit2Notice.crate.licence)
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
                .accessibilityIdentifier("about.acknowledgements.libgit2")
            } footer: {
                Text("Ferry is built with the work of other people, used under their licenses.")
            }

            if let notices {
                Section {
                    ForEach(notices.crates(matching: query)) { crate in
                        NavigationLink {
                            CrateNoticeView(crate: crate, texts: notices.texts(of: crate))
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: "\(crate.name) \(crate.version)")
                                Text(verbatim: crate.licence)
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .accessibilityIdentifier("about.acknowledgements.crate.\(crate.name)")
                    }
                } header: {
                    Text("The Core: ^[\(notices.crates.count) Rust crate](inflect: true)")
                        .accessibilityIdentifier("about.acknowledgements.core")
                } footer: {
                    Text(
                        "The part of Ferry that syncs, reads and writes is written in Rust on these libraries. Each row holds the library's license and where its source code is."
                    )
                }
            } else if loaded {
                Section {
                    Label(
                        "The notices of the core's libraries are missing from this build.",
                        systemImage: "exclamationmark.triangle"
                    )
                    .accessibilityIdentifier("about.acknowledgements.missing")
                }
            }
        }
        .searchable(text: $query, prompt: Text("Search the libraries"))
        .navigationTitle("Acknowledgments")
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("about.acknowledgements.list")
        .task {
            // A quarter of a megabyte of JSON: read off the main thread.
            notices = await Task.detached { CoreNotices.load() }.value
            loaded = true
        }
    }
}

/// One crate: its licence, where its source is, and the licence's text.
private struct CrateNoticeView: View {
    let crate: CoreNotices.Crate
    let texts: [CoreNotices.LicenceText]

    var body: some View {
        List {
            Section {
                LabeledContent("Version") { Text(verbatim: crate.version).monospacedDigit() }
                LabeledContent("License") { Text(verbatim: crate.licence) }
                if let url = URL(string: crate.source) {
                    Link(destination: url) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Source Code")
                            Text(verbatim: crate.source)
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                                .textSelection(.enabled)
                        }
                    }
                    .accessibilityIdentifier("about.acknowledgements.source")
                }
            } footer: {
                if CoreNotices.asksForSource(crate) {
                    Text(
                        "This library is under the Mozilla Public License 2.0. Ferry uses it unchanged; its source code is at the address above."
                    )
                }
            }
            ForEach(Array(texts.enumerated()), id: \.offset) { _, licence in
                Section {
                    Text(verbatim: licence.text)
                        .font(.caption.monospaced())
                        .textSelection(.enabled)
                        .accessibilityIdentifier("about.acknowledgements.licence")
                } header: {
                    Text(verbatim: licence.name)
                }
            }
        }
        .navigationTitle(Text(verbatim: crate.name))
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("about.acknowledgements.crate")
    }
}

/// A notice that is one long text.
private struct NoticeTextView: View {
    let title: LocalizedStringResource
    let text: String

    var body: some View {
        ScrollView {
            Text(verbatim: text)
                .font(.caption.monospaced())
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
        }
        .navigationTitle(Text(title))
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("about.acknowledgements.text")
    }
}

#if DEBUG
    #Preview {
        NavigationStack { AcknowledgementsView() }
    }
#endif
