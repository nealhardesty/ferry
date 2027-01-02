import FerryCore
import SwiftUI

/// Transfers (SPEC §16.2): running and finished jobs, with pause, resume
/// and cancel, the questions that wait for an answer, and what failed,
/// file by file.
struct TransfersView: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.dismiss) private var dismiss
    @State private var asking: ClashQuestion?

    private var model: TransfersModel { services.transfers }

    var body: some View {
        @Bindable var model = services.transfers
        NavigationStack {
            Group {
                if model.records.isEmpty {
                    if let error = model.loadError {
                        ErrorState(title: "Could not read the transfers", error: error) {
                            Task { await model.reload() }
                        }
                    } else {
                        ContentUnavailableView {
                            Label("No Transfers", systemImage: "ferry")
                        } description: {
                            Text("Copies, moves and other long transfers show here while they run, and after.")
                        }
                        .accessibilityIdentifier("transfers.empty")
                    }
                } else {
                    list
                }
            }
            .navigationTitle("Transfers")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .accessibilityIdentifier("transfers.done")
                }
                if !model.finished.isEmpty {
                    ToolbarItem(placement: .topBarLeading) {
                        Button("Clear Finished") {
                            Task { await model.clearFinished() }
                        }
                        .accessibilityIdentifier("transfers.clear")
                    }
                }
            }
            .navigationDestination(for: Int64.self) { id in
                if let record = model.records.first(where: { $0.id == id }) {
                    TransferDetailView(record: record)
                }
            }
            .problemAlert(
                Binding(
                    get: { model.problem.map { Problem($0, title: "That did not work", in: nil) } },
                    set: { if $0 == nil { model.problem = nil } }))
        }
        .sheet(item: $asking) { question in
            ClashSheet(question: question)
        }
        .onChange(of: model.questions.first, initial: true) { _, next in
            // The oldest question is asked first; answering it brings the next.
            asking = next
        }
        .modifier(MobileDataAsker(transfers: model, covered: false))
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    private var list: some View {
        List {
            if !model.active.isEmpty {
                Section {
                    ForEach(model.active, id: \.id) { record in
                        ActiveTransferRow(record: record) { asking = record.question }
                    }
                } header: {
                    Text("In Progress")
                } footer: {
                    if model.active.count > 2 {
                        Text("Two transfers run at a time; the rest wait their turn.")
                    }
                }
            }
            if !model.finished.isEmpty {
                Section("Finished") {
                    ForEach(model.finished, id: \.id) { record in
                        NavigationLink(value: record.id) {
                            FinishedTransferRow(record: record)
                        }
                        .swipeActions {
                            Button(role: .destructive) {
                                Task { await model.remove(record) }
                            } label: {
                                Label("Remove from List", systemImage: "xmark")
                            }
                        }
                        .accessibilityIdentifier("transfers.finished.\(record.id)")
                    }
                }
            }
        }
        .listStyle(.insetGrouped)
        .accessibilityIdentifier("transfers.list")
    }
}

/// A job that has not finished: what it is doing, how far it is, and the
/// controls.
private struct ActiveTransferRow: View {
    @Environment(BrowseServices.self) private var services
    let record: TransferRecord
    let ask: () -> Void

    private var model: TransfersModel { services.transfers }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Image(systemName: TransferWords.symbol(record.kind))
                    .foregroundStyle(.tint)
                    .frame(width: 24)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(TransferWords.title(record))
                        .font(.body.weight(.medium))
                    Text(detail)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                }
                Spacer(minLength: 8)
                controls
            }
            if let why = TransferWords.whyItWaits(record) {
                Text(why)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("transfers.why.\(record.id)")
            }
            if record.phase == .asking, record.mobileData == nil {
                Button(action: ask) {
                    Label("Answer…", systemImage: "questionmark.circle")
                }
                .buttonStyle(.bordered)
                .accessibilityIdentifier("transfers.answer.\(record.id)")
            } else if let fraction = model.fraction(of: record) {
                ProgressView(value: fraction)
                    .accessibilityLabel(Text("Progress"))
                    .accessibilityValue(Text(fraction.formatted(.percent.precision(.fractionLength(0)))))
            } else if record.state == .running {
                ProgressView()
                    .progressViewStyle(.linear)
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("transfers.active.\(record.id)")
    }

    private var detail: String {
        var parts: [String] = [String(localized: TransferWords.state(record))]
        let counts = model.counts(of: record)
        if let total = counts.total, total > 0 {
            parts.append(String(localized: "\(counts.done) of \(total)"))
        }
        if let destination = record.destLocationId, record.kind == .copy || record.kind == .move {
            parts.append(
                String(localized: "to \(services.describe(locationId: destination, path: record.destPath ?? ""))"))
        }
        if record.state == .running, record.phase == .working, let current = model.current(of: record) {
            parts.append(current)
        }
        return parts.joined(separator: " · ")
    }

    @ViewBuilder private var controls: some View {
        HStack(spacing: 14) {
            switch record.state {
            case .running, .queued:
                Button {
                    Task { await model.pause(record) }
                } label: {
                    Label("Pause", systemImage: "pause.circle.fill")
                }
                .accessibilityIdentifier("transfers.pause.\(record.id)")
            case .paused, .interrupted:
                Button {
                    Task { await model.resume(record) }
                } label: {
                    Label("Resume", systemImage: "play.circle.fill")
                }
                .accessibilityIdentifier("transfers.resume.\(record.id)")
            default:
                EmptyView()
            }
            Button(role: .destructive) {
                Task { await model.cancel(record) }
            } label: {
                Label("Cancel", systemImage: "xmark.circle.fill")
            }
            .accessibilityIdentifier("transfers.cancel.\(record.id)")
        }
        .labelStyle(.iconOnly)
        .font(.title2)
        .symbolRenderingMode(.hierarchical)
        .buttonStyle(.borderless)
    }
}

private struct FinishedTransferRow: View {
    let record: TransferRecord

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: symbol)
                .foregroundStyle(record.state == .failed ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                .frame(width: 24)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(TransferWords.title(record))
                Text("\(String(localized: TransferWords.state(record))) · \(FileFormat.when(record.finishedMs))")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var symbol: String {
        switch record.state {
        case .done: "checkmark.circle"
        case .failed: "exclamationmark.triangle"
        default: "xmark.circle"
        }
    }
}

/// One job: what it was, how it ended, and every item that failed with
/// the reason in words (SPEC §9.7).
struct TransferDetailView: View {
    @Environment(BrowseServices.self) private var services
    let record: TransferRecord

    @State private var failures: [TransferFailure] = []
    @State private var failureCount: UInt64 = 0

    private var model: TransfersModel { services.transfers }

    var body: some View {
        List {
            Section {
                LabeledContent("Status") { Text(TransferWords.state(record)) }
                if let source = record.sourceLocationId {
                    LabeledContent("From") {
                        Text(
                            services.describe(
                                locationId: source, path: FileNames.parent(of: record.sourcePaths.first ?? "")))
                    }
                }
                if let destination = record.destLocationId {
                    LabeledContent("To") {
                        Text(services.describe(locationId: destination, path: record.destPath ?? ""))
                    }
                }
                LabeledContent("Files") {
                    Text(
                        record.filesTotal.map { "\(record.filesDone) of \($0)" } ?? "\(record.filesDone)")
                }
                if record.bytesDone > 0 {
                    LabeledContent("Size") { Text(FileFormat.size(record.bytesDone)) }
                }
                if record.finishedMs != nil {
                    LabeledContent("Finished") { Text(FileFormat.when(record.finishedMs)) }
                }
            }
            if record.canResume {
                Section {
                    Button {
                        Task { await model.resume(record) }
                    } label: {
                        Label(
                            record.state == .failed ? "Try the Failed Items Again" : "Resume",
                            systemImage: "arrow.clockwise")
                    }
                    .accessibilityIdentifier("transfer.retry")
                } footer: {
                    Text("Files already copied in full are skipped.")
                }
            }
            if !failures.isEmpty {
                Section {
                    ForEach(Array(failures.enumerated()), id: \.offset) { index, failure in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(verbatim: FileNames.name(of: failure.path))
                                .font(.body.weight(.medium))
                            Text(failure.error.headline)
                                .font(.subheadline)
                            Text(failure.error.advice)
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                            ErrorDetails(error: failure.error)
                        }
                        .padding(.vertical, 2)
                        .accessibilityIdentifier("transfer.failure.\(index)")
                    }
                } header: {
                    Text("Could Not Be Done")
                } footer: {
                    if failureCount > UInt64(failures.count) {
                        Text("And \(Int(failureCount) - failures.count) more.")
                    }
                }
            } else if record.state == .failed, let code = record.errorCode {
                Section("Could Not Be Done") {
                    VStack(alignment: .leading, spacing: 4) {
                        if let path = record.errorPath {
                            Text(verbatim: FileNames.name(of: path)).font(.body.weight(.medium))
                        }
                        Group {
                            if code == LedElsewhere.code, let words = errorWords(code: code) {
                                Text(verbatim: words)
                            } else {
                                Text("Ferry was closed since, so the failed items are no longer listed.")
                            }
                        }
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        Text(verbatim: code)
                            .font(.footnote.monospaced())
                            .foregroundStyle(.secondary)
                    }
                }
            }
        }
        .navigationTitle(Text(TransferWords.title(record)))
        .navigationBarTitleDisplayMode(.inline)
        .task(id: record) {
            let found = await model.failures(of: record)
            failureCount = found.count
            failures = found.list
        }
    }
}

/// A name that is taken (SPEC §9.2): replace, keep both, or skip, with the
/// option to apply the answer to the rest of the job.
struct ClashSheet: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.dismiss) private var dismiss
    let question: ClashQuestion
    @State private var applyToRest = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    side(title: "New File", item: question.incoming)
                    side(title: "Existing File", item: question.existing)
                } header: {
                    Text(
                        "“\(question.existing.name)” is already in \(services.describe(locationId: question.existing.locationId, path: FileNames.parent(of: question.existing.path)))."
                    )
                    .textCase(nil)
                    .font(.subheadline)
                    .foregroundStyle(.primary)
                }
                Section {
                    Toggle("Apply to the rest of this transfer", isOn: $applyToRest)
                        .accessibilityIdentifier("clash.rest")
                }
                Section {
                    Button {
                        answer(.keepBoth)
                    } label: {
                        Label("Keep Both", systemImage: "plus.square.on.square")
                    }
                    .accessibilityIdentifier("clash.keep-both")
                    Button {
                        answer(.replace)
                    } label: {
                        Label("Replace", systemImage: "arrow.triangle.swap")
                    }
                    .accessibilityIdentifier("clash.replace")
                    Button {
                        answer(.skip)
                    } label: {
                        Label("Skip", systemImage: "arrow.uturn.right")
                    }
                    .accessibilityIdentifier("clash.skip")
                } footer: {
                    Text("Keep Both gives the new file a numbered name.")
                }
            }
            .navigationTitle("Name Already Taken")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Later") { dismiss() }
                }
            }
        }
        .presentationDetents([.medium, .large])
        .accessibilityIdentifier("clash.sheet")
    }

    private func side(title: LocalizedStringResource, item: BrowseItem) -> some View {
        HStack(spacing: 12) {
            FileIcon(item: item, side: 40)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                Text(verbatim: "\(FileFormat.size(item.size)) · \(FileFormat.when(item.modifiedMs))")
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func answer(_ choice: ClashChoice) {
        let rest = applyToRest
        Task {
            await services.transfers.answer(question, choice, applyToRest: rest)
            dismiss()
        }
    }
}

extension ClashQuestion: @retroactive Identifiable {
    public var id: String { "\(transferId):\(incoming.path)" }
}

/// Asks about a name clash wherever the user is, when the Transfers sheet
/// is not already doing so.
struct ClashAsker: ViewModifier {
    let transfers: TransfersModel
    let covered: Bool
    @State private var asking: ClashQuestion?

    func body(content: Content) -> some View {
        content
            .sheet(item: $asking) { question in
                ClashSheet(question: question)
            }
            .onChange(of: covered ? nil : transfers.questions.first, initial: true) { _, next in
                asking = next
            }
    }
}

/// Asks before a large transfer on mobile data (SPEC §9.7), wherever the
/// user is when the Transfers sheet is not already doing so. Both answers
/// are answers: there is no "later", since the job has not begun.
struct MobileDataAsker: ViewModifier {
    let transfers: TransfersModel
    let covered: Bool
    @State private var asking: MobileDataQuestion?

    private var title: LocalizedStringResource {
        guard let asking, let record = transfers.records.first(where: { $0.id == asking.transferId }) else {
            return "Use mobile data?"
        }
        return TransferWords.title(record)
    }

    func body(content: Content) -> some View {
        content
            .alert(
                Text(title), isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
                presenting: asking
            ) { question in
                Button("Continue") { Task { await transfers.useMobileData(question) } }
                    .accessibilityIdentifier("mobile-data.continue")
                Button("Cancel", role: .cancel) { Task { await transfers.cancel(question) } }
                    .accessibilityIdentifier("mobile-data.cancel")
            } message: { question in
                Text(TransferWords.ask(question))
            }
            .onChange(of: covered ? nil : transfers.mobileQuestions.first, initial: true) { _, next in
                asking = next
            }
    }
}

/// The compact mark of the queue in a toolbar: a ring that fills as the
/// unfinished jobs go, and opens Transfers.
struct TransfersIndicator: View {
    @Environment(BrowseServices.self) private var services

    var body: some View {
        let model = services.transfers
        if model.hasSomethingToShow {
            Button {
                services.showsTransfers = true
            } label: {
                ZStack {
                    Circle()
                        .stroke(.tertiary, lineWidth: 2.5)
                    if let fraction = model.overallFraction {
                        Circle()
                            .trim(from: 0, to: max(0.03, fraction))
                            .stroke(.tint, style: StrokeStyle(lineWidth: 2.5, lineCap: .round))
                            .rotationEffect(.degrees(-90))
                            .animation(.smooth, value: fraction)
                    }
                    Image(systemName: symbol(model))
                        .font(.system(size: 10, weight: .bold))
                        .foregroundStyle(model.active.isEmpty ? AnyShapeStyle(.orange) : AnyShapeStyle(.tint))
                }
                .frame(width: 24, height: 24)
                .padding(4)
                .contentShape(.rect)
            }
            .accessibilityLabel(Text("Transfers"))
            .accessibilityValue(Text(value(model)))
            .accessibilityIdentifier("browse.transfers")
        }
    }

    private func symbol(_ model: TransfersModel) -> String {
        if model.needsAnswer { return "questionmark" }
        if model.active.isEmpty { return "exclamationmark" }
        return "arrow.up.arrow.down"
    }

    private func value(_ model: TransfersModel) -> String {
        if model.needsAnswer { return String(localized: "A transfer needs an answer") }
        if model.active.isEmpty { return String(localized: "\(model.failedCount) finished with problems") }
        if let fraction = model.overallFraction {
            return String(
                localized:
                    "\(model.active.count) in progress, \(fraction.formatted(.percent.precision(.fractionLength(0))))")
        }
        return String(localized: "\(model.active.count) in progress")
    }
}

#if DEBUG
    #Preview("Transfers") {
        Color.clear
            .sheet(isPresented: .constant(true)) { TransfersView() }
            .browsePreview()
    }
#endif
