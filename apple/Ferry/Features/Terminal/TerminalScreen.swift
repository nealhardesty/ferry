import FerryCore
import SwiftUI

/// A terminal in a pane (SPEC §16.2): the screen of the computer, the keys
/// under it, and when it has ended, why and how to go on.
struct TerminalScreen: View {
    @Environment(BrowseServices.self) private var services
    @Environment(BrowsePane.self) private var pane
    @Environment(SetupSession.self) private var setup: SetupSession?
    let id: UUID

    var body: some View {
        if let model = services.terminals[id] {
            TerminalContent(model: model, keeper: services.terminals, pane: pane)
        } else {
            ContentUnavailableView("This terminal was closed", systemImage: "terminal")
        }
    }
}

private struct TerminalContent: View {
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(BrowseServices.self) private var services
    @Environment(\.openURL) private var openURL
    let model: TerminalModel
    let keeper: TerminalKeeper
    let pane: BrowsePane

    @AppStorage("FerryTerminalKeys") private var showsKeys = true
    @State private var asksToClose = false

    private var size: TerminalTextSize { .shared }
    private var isLocked: Bool { setup?.appLock.isLocked == true }

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 0) {
            TerminalQuietLine(model: model) { useMosh() }
            TerminalSurfaceView(model: model)
                .padding(.horizontal, 4)
                .overlay { if model.phase == .connecting { connecting } }
            if case .ended(let ending) = model.phase {
                TerminalEndedBar(model: model, ending: ending) { keeper.close(model) }
            } else if showsKeys {
                TerminalKeyRow(model: model)
            }
        }
        .background(Color(uiColor: .systemBackground))
        .navigationTitle(Text(verbatim: model.title))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .topBarTrailing) { menu } }
        .onAppear {
            if model.isLive, !isLocked { _ = model.surface.becomeFirstResponder() }
        }
        .onDisappear {
            _ = model.surface.resignFirstResponder()
            keeper.sweep()
        }
        .onChange(of: size.points, initial: true) { _, points in
            if model.surface.font.pointSize != points { model.surface.font = TerminalSurface.font(points) }
        }
        // In the other pane now: what is typed must not go to a terminal
        // that may be out of sight.
        .onChange(of: pane === services.deck.inUse) { _, inUse in
            if !inUse { _ = model.surface.resignFirstResponder() }
        }
        // Behind the lock no key reaches the computer.
        .onChange(of: isLocked, initial: true) { _, locked in
            model.surface.takesKeyboard = !locked && model.isLive
            if locked { _ = model.surface.resignFirstResponder() }
        }
        .onChange(of: model.phase == .open) { _, open in
            if open, !isLocked, pane === services.deck.inUse { _ = model.surface.becomeFirstResponder() }
        }
        .sheet(item: pasted) { paste in
            PasteReviewSheet(text: paste.text) { model.pasteNow(paste.text) }
        }
        .alert(
            "Open this link?", isPresented: showing { if case .link = $0 { true } else { false } },
            presenting: link
        ) { url in
            Button("Open") {
                model.question = nil
                openURL(url)
            }
            .accessibilityIdentifier("terminal.link.open")
            Button("Copy Address") {
                model.question = nil
                UIPasteboard.general.url = url
            }
            Button("Cancel", role: .cancel) { model.question = nil }
        } message: { url in
            Text(verbatim: url.absoluteString)
        }
        .alert(
            "Let “\(model.title)” change the clipboard?",
            isPresented: showing { if case .clipboard = $0 { true } else { false } },
            presenting: clipboard
        ) { text in
            Button("Allow Once") { model.answerClipboard(text, allow: true) }
                .accessibilityIdentifier("terminal.clipboard.allow")
            Button("Don't Allow", role: .cancel) { model.answerClipboard(text, allow: false) }
                .accessibilityIdentifier("terminal.clipboard.refuse")
        } message: { text in
            Text("A program on the computer wants to put this on it: \(String(text.prefix(200)))")
        }
        .confirmationDialog("Close this terminal?", isPresented: $asksToClose, titleVisibility: .visible) {
            Button("Close Terminal", role: .destructive) { keeper.close(model) }
                .accessibilityIdentifier("terminal.close.confirm")
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("What runs in it on the computer ends.")
        }
    }

    private func useMosh() {
        Task {
            do {
                try await keeper.useMosh(for: model)
                await setup?.refresh()
            } catch {
                services.problem = Problem(
                    FerryError.from(error), title: "Could not switch mosh on", in: model.place.locationId)
            }
        }
    }

    // MARK: What is asked

    private struct Pasted: Identifiable {
        let text: String
        var id: String { text }
    }

    private var pasted: Binding<Pasted?> {
        Binding {
            if case .paste(let text) = model.question { Pasted(text: text) } else { nil }
        } set: { new in
            if new == nil, case .paste = model.question { model.question = nil }
        }
    }

    private var link: URL? { if case .link(let url) = model.question { url } else { nil } }
    private var clipboard: String? { if case .clipboard(let text) = model.question { text } else { nil } }

    private func showing(_ kind: @escaping (TerminalModel.Question) -> Bool) -> Binding<Bool> {
        Binding {
            model.question.map(kind) ?? false
        } set: { shown in
            if !shown, let question = model.question, kind(question) { model.question = nil }
        }
    }

    private var connecting: some View {
        VStack(spacing: 12) {
            ProgressView()
            Text("Connecting to \(model.place.name)…")
                .foregroundStyle(.secondary)
            Button("Stop") { model.end() }
                .accessibilityIdentifier("terminal.connecting.stop")
        }
        .padding(24)
        .background(.regularMaterial, in: .rect(cornerRadius: 16))
    }

    // MARK: The menu

    private var menu: some View {
        Menu {
            Section {
                Button {
                    model.surface.paste(nil)
                } label: {
                    Label("Paste", systemImage: "doc.on.clipboard")
                }
                .disabled(!model.isOpen)
                .accessibilityIdentifier("terminal.menu.paste")
                Button {
                    model.surface.selectAll(nil)
                    model.surface.copy(nil)
                } label: {
                    Label("Copy Everything", systemImage: "doc.on.doc")
                }
                .accessibilityIdentifier("terminal.menu.copy-all")
            }
            Section {
                ControlGroup("Text Size") {
                    Button {
                        size.change(by: -1)
                    } label: {
                        Label("Smaller Text", systemImage: "textformat.size.smaller")
                    }
                    .accessibilityIdentifier("terminal.menu.smaller")
                    Button {
                        size.change(by: 1)
                    } label: {
                        Label("Larger Text", systemImage: "textformat.size.larger")
                    }
                    .accessibilityIdentifier("terminal.menu.larger")
                }
                .menuActionDismissBehavior(.disabled)
                if !size.isStandard {
                    Button("Standard Text Size") { size.reset() }
                        .accessibilityIdentifier("terminal.menu.standard-size")
                }
                Toggle(isOn: $showsKeys) { Label("Show Keys", systemImage: "keyboard") }
                    .accessibilityIdentifier("terminal.menu.keys")
            }
            Section {
                if let location = services.location(model.place.locationId) {
                    Button {
                        keeper.start(location, folder: nil, in: pane)
                    } label: {
                        Label("New Terminal", systemImage: "plus")
                    }
                    .accessibilityIdentifier("terminal.menu.new")
                }
                ForEach(keeper.others(than: model)) { other in
                    Button {
                        keeper.show(other, in: pane)
                    } label: {
                        Label {
                            Text(verbatim: other.title)
                        } icon: {
                            Image(systemName: "terminal")
                        }
                    }
                }
                PaneMenuItems(pane: pane)
            }
            Section {
                Button(role: .destructive) {
                    if model.isOpen { asksToClose = true } else { keeper.close(model) }
                } label: {
                    Label("Close Terminal", systemImage: "xmark")
                }
                .accessibilityIdentifier("terminal.menu.close")
            }
        } label: {
            Label("Terminal Actions", systemImage: "ellipsis.circle")
        }
        .accessibilityIdentifier("terminal.menu")
    }
}

/// One quiet line over the terminal: no word from the computer (mosh), or
/// something worth knowing once. It takes nothing away from what is shown.
struct TerminalQuietLine: View {
    let model: TerminalModel
    let useMosh: () -> Void

    var body: some View {
        if case .waiting(let since) = model.phase {
            TimelineView(.periodic(from: .now, by: 1)) { time in
                line("wifi.slash") { Text(verbatim: Self.silence(since: since, now: time.date)) }
            }
            .accessibilityIdentifier("terminal.waiting")
        } else if model.note == .offersMosh {
            HStack {
                Text("mosh keeps a terminal open when the network changes, and this computer has it.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer()
                Button("Use mosh", action: useMosh)
                    .fontWeight(.semibold)
                    .accessibilityHint(Text("Counts from the next terminal on."))
                    .accessibilityIdentifier("terminal.note.mosh")
                Button {
                    model.dismissNote()
                } label: {
                    Label("Not Now", systemImage: "xmark").labelStyle(.iconOnly)
                }
                .accessibilityIdentifier("terminal.note.dismiss")
            }
            .font(.footnote)
            .buttonStyle(.borderless)
            .padding(.vertical, 6)
            .padding(.horizontal, 12)
            .background(.bar)
        } else if let note = model.note {
            Button {
                model.dismissNote()
            } label: {
                line("info.circle") { Self.words(note) }
            }
            .buttonStyle(.plain)
            .accessibilityHint(Text("Hides this line."))
            .accessibilityIdentifier("terminal.note")
        }
    }

    static func words(_ note: TerminalModel.Note) -> Text {
        switch note {
        case .overSSH(let code):
            errorWords(code: code).map(Text.init(verbatim:))
                ?? Text("mosh does not work here, so the terminal uses SSH.")
        case .offersMosh: Text("This computer has mosh.")
        case .moshNext:
            Text(
                "The next terminal uses mosh. mosh sends the screen, not what went before it. tmux on the computer keeps the history."
            )
        }
    }

    static func silence(since: Date, now: Date) -> String {
        let seconds = max(0, Int(now.timeIntervalSince(since)))
        let length = Duration.seconds(seconds).formatted(
            .units(allowed: [.hours, .minutes, .seconds], width: .wide, maximumUnitCount: 1))
        return String(localized: "No word from the computer for \(length)")
    }

    private func line(_ symbol: String, @ViewBuilder words: () -> some View) -> some View {
        HStack(spacing: 6) {
            Image(systemName: symbol).accessibilityHidden(true)
            words()
        }
        .font(.footnote)
        .foregroundStyle(.secondary)
        .frame(maxWidth: .infinity)
        .padding(.vertical, 4)
        .padding(.horizontal, 12)
        .background(.bar)
        .accessibilityElement(children: .combine)
    }
}

/// Under a terminal that has ended: why, in plain words, and Connect Again.
/// What is on the screen stays and can be read and copied.
private struct TerminalEndedBar: View {
    @Environment(SetupSession.self) private var setup: SetupSession?
    let model: TerminalModel
    let ending: TerminalModel.Ending
    let close: () -> Void

    /// The sentence about tmux was read once; it is not said again.
    @AppStorage("FerryTerminalTmuxTold") private var wasTold = false
    @State private var tellsNow = false
    @State private var repairs: Repair?

    private enum Repair: Int, Identifiable {
        case signIn, computer
        var id: Int { rawValue }
    }

    private var words: TerminalEndWords { TerminalEndWords(ending) }

    private var repair: Repair? {
        guard let error = ending.error else { return nil }
        if SshCode.isHostKey(error.code) { return .computer }
        return error.kind() == .auth ? .signIn : nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(words.headline)
                    .font(.subheadline.weight(.semibold))
                    .accessibilityIdentifier("terminal.ended")
                if let advice = words.advice {
                    Text(advice)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                if tellsNow {
                    Text("To keep a program running while you are away, start tmux on the computer and run it inside.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("terminal.ended.tmux")
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            ViewThatFits(in: .horizontal) {
                HStack { buttons }
                VStack(alignment: .leading) { buttons }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        // Larger than this, and nothing would be left to see of the screen
        // that it stands under.
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
        .background(.bar)
        .onAppear {
            guard ending.whileAway, !wasTold else { return }
            tellsNow = true
            wasTold = true
        }
        .sheet(item: $repairs) { repair in
            if let setup {
                Group {
                    switch repair {
                    case .signIn:
                        ConnectionSignInSheet(connectionId: model.place.connectionId) { model.connectAgain() }
                    case .computer:
                        ConnectionEditSheet(
                            connectionId: model.place.connectionId, checksComputer: true,
                            onSaved: { model.connectAgain() })
                    }
                }
                .environment(setup)
            }
        }
    }

    @ViewBuilder private var buttons: some View {
        switch repair {
        case .computer?:
            Button("Compare Fingerprints…") { repairs = .computer }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("terminal.ended.compare")
        case .signIn?:
            Button("Sign In…") { repairs = .signIn }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("terminal.ended.sign-in")
        // It would end the same way: nothing is offered and then refused.
        case nil where ending.error?.code == SshCode.noShell: EmptyView()
        case nil:
            Button("Connect Again") { model.connectAgain() }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("terminal.ended.again")
        }
        Button("Close", action: close)
            .buttonStyle(.bordered)
            .accessibilityIdentifier("terminal.ended.close")
    }
}

/// Why a terminal ended, in words.
struct TerminalEndWords {
    let headline: LocalizedStringResource
    let advice: LocalizedStringResource?

    init(_ ending: TerminalModel.Ending) {
        if ending.byPerson {
            headline = "You closed the connection."
            advice = nil
        } else if ending.whileAway {
            headline = "The connection ended while Ferry was in the background."
            advice = "iOS stops an app's connections soon after you leave it."
        } else if let error = ending.error {
            switch error.kind() {
            case .unreachable where error.code != "store.unreachable.tailscale_off":
                headline = "The connection to the computer was lost."
                advice = "Check that it is on and that this device is online, then connect again."
            default:
                headline = error.headline
                advice = error.advice
            }
        } else if let status = ending.status, status != 0 {
            headline = "The shell ended with status \(status)."
            advice = nil
        } else {
            headline = "The shell ended."
            advice = nil
        }
    }
}

/// Several lines, before they are sent: each but the last is carried out as
/// soon as it arrives.
struct PasteReviewSheet: View {
    @Environment(\.dismiss) private var dismiss
    let text: String
    let paste: () -> Void

    private var lines: Int { text.trimmingCharacters(in: .newlines).split(whereSeparator: \.isNewline).count }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    Text("The computer runs each line as it arrives.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                    Text(verbatim: String(text.prefix(20_000)))
                        .font(.footnote.monospaced())
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityIdentifier("terminal.paste.text")
                }
                .padding()
            }
            .navigationTitle(Text("Paste ^[\(lines) Line](inflect: true)?"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .accessibilityIdentifier("terminal.paste.cancel")
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Paste") {
                        paste()
                        dismiss()
                    }
                    .accessibilityIdentifier("terminal.paste.confirm")
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}

/// Open Terminal, in a location's menu.
struct OpenTerminalButton: View {
    let keeper: TerminalKeeper
    let location: LocationRecord
    let pane: BrowsePane
    /// The folder on the screen, for Open Terminal Here.
    var folder: String?

    var body: some View {
        if keeper.hasTerminal(location.id) {
            Button {
                if let folder {
                    keeper.start(location, folder: folder, in: pane)
                } else {
                    keeper.open(location, in: pane)
                }
            } label: {
                Label(folder == nil ? "Open Terminal" : "Open Terminal Here", systemImage: "terminal")
            }
            .accessibilityIdentifier(folder == nil ? "home.menu.terminal" : "folder.menu.terminal")
        }
    }
}

#if DEBUG
    #Preview("Paste") {
        PasteReviewSheet(text: "cd Projects\nmake clean\nmake") {}
    }
#endif
