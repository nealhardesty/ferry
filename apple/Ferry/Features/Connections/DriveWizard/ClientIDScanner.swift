import AVFoundation
import SwiftUI
import VisionKit

/// Scans a QR code for the Google Drive wizard (SPEC §8.5): the way an ID
/// made on a computer reaches the phone without being typed. The code
/// holds a `ferry://google-client?id=…` link or the bare client ID;
/// `docs/guides/google-client-id.md` says how to make one.
///
/// The system's own scanner does the looking. Nothing it sees is kept:
/// the first code that reads as text is handed on and the camera stops.
struct ClientIDScannerSheet: View {
    @Environment(\.dismiss) private var dismiss
    /// What a code said. Called once.
    let found: (String) -> Void

    /// Whether this device can scan at all. A simulator cannot.
    @MainActor static var isSupported: Bool { DataScannerViewController.isSupported }

    /// Asks for the camera if it has not been asked for, and says whether
    /// it may be used.
    static func allowed() async -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: true
        case .notDetermined: await AVCaptureDevice.requestAccess(for: .video)
        default: false
        }
    }

    var body: some View {
        NavigationStack {
            Scanner(found: found)
                .ignoresSafeArea(edges: .bottom)
                .overlay(alignment: .bottom) {
                    Text("Point the camera at the QR code of your client ID.")
                        .font(.subheadline.weight(.medium))
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 10)
                        .background(.regularMaterial, in: .capsule)
                        .padding(24)
                }
                .navigationTitle("Scan a QR Code")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { dismiss() }
                            .accessibilityIdentifier("drive.scan.cancel")
                    }
                }
        }
        .accessibilityIdentifier("drive.scan")
    }

    private struct Scanner: UIViewControllerRepresentable {
        let found: (String) -> Void

        func makeCoordinator() -> Coordinator { Coordinator(found: found) }

        func makeUIViewController(context: Context) -> DataScannerViewController {
            let scanner = DataScannerViewController(
                recognizedDataTypes: [.barcode(symbologies: [.qr])], qualityLevel: .balanced,
                recognizesMultipleItems: false, isHighFrameRateTrackingEnabled: false, isHighlightingEnabled: true)
            scanner.delegate = context.coordinator
            return scanner
        }

        func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
            if !scanner.isScanning { try? scanner.startScanning() }
        }

        static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) {
            scanner.stopScanning()
        }

        @MainActor
        final class Coordinator: NSObject, DataScannerViewControllerDelegate {
            private let found: (String) -> Void
            private var answered = false

            init(found: @escaping (String) -> Void) {
                self.found = found
            }

            func dataScanner(
                _ scanner: DataScannerViewController, didAdd added: [RecognizedItem], allItems: [RecognizedItem]
            ) {
                guard !answered else { return }
                for item in added {
                    if case .barcode(let code) = item, let text = code.payloadStringValue {
                        answered = true
                        scanner.stopScanning()
                        found(text)
                        return
                    }
                }
            }
        }
    }
}
