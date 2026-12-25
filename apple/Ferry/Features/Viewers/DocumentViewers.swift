import PDFKit
import QuickLook
import SwiftUI
import UIKit

/// PDF documents (SPEC §22.1), with the system's own renderer: continuous
/// scrolling, pinch to zoom, text selection.
struct PDFViewer: View {
    let context: ViewerContext

    var body: some View {
        if let document = Self.document(context.file) {
            PDFPages(document: document)
                .ignoresSafeArea(edges: .bottom)
                .accessibilityIdentifier("viewer.pdf.pages")
        } else {
            QuickLookViewer(context: context)
        }
    }

    private static func document(_ file: OpenedFile?) -> PDFDocument? {
        switch file?.content {
        case .file(let url): PDFDocument(url: url)
        case .memory(let data): PDFDocument(data: data)
        case nil: nil
        }
    }
}

private struct PDFPages: UIViewRepresentable {
    let document: PDFDocument

    func makeUIView(context: Context) -> PDFView {
        let view = PDFView()
        view.autoScales = true
        view.displayMode = .singlePageContinuous
        view.displayDirection = .vertical
        view.backgroundColor = .secondarySystemBackground
        view.document = document
        return view
    }

    func updateUIView(_ view: PDFView, context: Context) {
        if view.document !== document { view.document = document }
    }
}

/// The system's preview (SPEC §22.1): office documents, animated GIFs, and
/// the fall-through for any type with no viewer of its own. When the
/// system cannot preview the file either, it says so and offers sharing.
struct QuickLookViewer: View {
    let context: ViewerContext
    @State private var url: URL?
    @State private var scratch: URL?
    @State private var sharing: ShareRequest?

    var body: some View {
        Group {
            if let url, QLPreviewController.canPreview(url as NSURL) {
                QuickLookPreview(url: url)
                    .ignoresSafeArea(edges: .bottom)
            } else if url != nil {
                ContentUnavailableView {
                    Label("No preview for this kind of file", systemImage: FileKind(context.item).symbol)
                } description: {
                    Text("Another app may be able to open it.")
                } actions: {
                    Button {
                        sharing = ShareRequest(items: [context.item])
                    } label: {
                        Label("Share or Open In…", systemImage: "square.and.arrow.up")
                    }
                    .buttonStyle(.borderedProminent)
                    .accessibilityIdentifier("viewer.open-in")
                }
            } else {
                ProgressView()
            }
        }
        .sheet(item: $sharing) { ShareSheet(request: $0) }
        .task {
            guard let file = context.file, url == nil else { return }
            switch file.content {
            case .file(let found):
                url = found
            case .memory(let data):
                // Quick Look reads files only. A vault's file is put in a
                // protected scratch folder for as long as it is on screen.
                let folder = FileManager.default.temporaryDirectory.appending(
                    path: "view-\(UUID().uuidString)", directoryHint: .isDirectory)
                try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                let made = folder.appending(path: context.item.name)
                try? data.write(to: made, options: [.atomic, .completeFileProtection])
                scratch = folder
                url = made
            }
        }
        .onDisappear {
            if let scratch { try? FileManager.default.removeItem(at: scratch) }
        }
    }
}

private struct QuickLookPreview: UIViewControllerRepresentable {
    let url: URL

    func makeCoordinator() -> Coordinator { Coordinator(url: url) }

    func makeUIViewController(context: Context) -> QLPreviewController {
        let controller = QLPreviewController()
        controller.dataSource = context.coordinator
        return controller
    }

    func updateUIViewController(_ controller: QLPreviewController, context: Context) {
        if context.coordinator.url != url {
            context.coordinator.url = url
            controller.reloadData()
        }
    }

    @MainActor
    final class Coordinator: NSObject, QLPreviewControllerDataSource {
        var url: URL

        init(url: URL) {
            self.url = url
        }

        func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }

        func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> any QLPreviewItem {
            url as NSURL
        }
    }
}
