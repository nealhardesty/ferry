import FerryCore
import SwiftUI
import UIKit

/// Files to hand to another app (SPEC §17.1, "Open In, Share").
struct ShareRequest: Identifiable {
    let id = UUID()
    var items: [BrowseItem]
}

/// Fetches the files, showing how far that has got, then presents the
/// system's share sheet, which is also where Open In lives. A device file
/// is handed over where it is, so the other app's edits come back.
struct ShareSheet: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.dismiss) private var dismiss
    let request: ShareRequest

    @State private var urls: [URL]?
    @State private var fraction = 0.0
    @State private var failure: FerryError?

    var body: some View {
        Group {
            if let urls {
                ActivityView(items: urls) { dismiss() }
                    .ignoresSafeArea()
            } else if let failure {
                ErrorState(title: "Could not get the file ready", error: failure) { dismiss() }
            } else {
                VStack(spacing: 16) {
                    ProgressView(value: fraction)
                        .frame(maxWidth: 220)
                    Text(
                        request.items.count == 1
                            ? "Getting the file ready" : "Getting \(request.items.count) files ready"
                    )
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    Button("Cancel", role: .cancel) { dismiss() }
                }
                .padding(32)
                .presentationDetents([.height(200)])
            }
        }
        .task {
            do {
                var ready: [URL] = []
                let count = Double(request.items.count)
                for (index, item) in request.items.enumerated() {
                    let opened = try await services.core.openFile(item: item) { part in
                        Task { @MainActor in fraction = (Double(index) + part) / count }
                    }
                    ready.append(try ExportedFile.url(for: opened))
                }
                urls = ready
            } catch let error as FerryError {
                failure = error
            } catch is CancellationError {
                dismiss()
            } catch {
                failure = .unexpected(error)
            }
        }
    }
}

/// The system's share sheet.
private struct ActivityView: UIViewControllerRepresentable {
    let items: [URL]
    let done: () -> Void

    func makeUIViewController(context: Context) -> UIActivityViewController {
        let controller = UIActivityViewController(activityItems: items, applicationActivities: nil)
        controller.completionWithItemsHandler = { _, _, _, _ in done() }
        return controller
    }

    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}
