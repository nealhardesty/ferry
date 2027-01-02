import UIKit
import UniformTypeIdentifiers

/// The two things Ferry asks the person about a folder from outside it:
/// which one, and what it is called. Asked from whatever screen is in
/// front, a sheet included, so that every way of adding a folder is the
/// same (SPEC §8.1).
@MainActor
protocol FolderAsking: Sendable {
    /// The system's folder picker, opened at a folder when it can be.
    /// `nil` when it was closed without choosing.
    func pick(startingAt: URL?) async -> URL?
    /// The system's picker for one file of any kind, opened at a folder when
    /// it can be. `nil` when it was closed without choosing.
    func pickFile(startingAt: URL?) async -> URL?
    /// What to call a folder that nothing names. `nil` when it could not
    /// be asked.
    func name(suggesting: String) async -> String?
}

@MainActor
final class SystemFolderAsking: NSObject, FolderAsking, UIDocumentPickerDelegate {
    private var picked: CheckedContinuation<URL?, Never>?

    nonisolated override init() { super.init() }

    func pick(startingAt start: URL?) async -> URL? { await ask(for: .folder, startingAt: start) }

    func pickFile(startingAt start: URL?) async -> URL? { await ask(for: .data, startingAt: start) }

    private func ask(for type: UTType, startingAt start: URL?) async -> URL? {
        #if DEBUG
            if let answer = ScriptedPicks.answer(for: type) { return answer }
        #endif
        guard picked == nil, let front = await Self.front() else { return nil }
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [type])
        picker.delegate = self
        picker.directoryURL = start
        return await withCheckedContinuation { done in
            picked = done
            front.present(picker, animated: true)
        }
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        answer(urls.first)
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) { answer(nil) }

    private func answer(_ url: URL?) {
        picked?.resume(returning: url)
        picked = nil
    }

    func name(suggesting suggestion: String) async -> String? {
        guard let front = await Self.front() else { return nil }
        return await withCheckedContinuation { done in
            front.present(Self.question(suggesting: suggestion) { done.resume(returning: $0) }, animated: true)
        }
    }

    /// The question itself: one field, already filled in, and one button.
    static func question(suggesting suggestion: String, answer: @escaping (String) -> Void) -> UIAlertController {
        let alert = UIAlertController(
            title: String(localized: "What should this folder be called?"),
            message: String(
                localized:
                    "iOS does not tell Ferry which app the folder belongs to. The app's name is a good choice. You can change it later."
            ),
            preferredStyle: .alert)
        alert.addTextField { field in
            field.text = suggestion
            field.clearButtonMode = .always
            field.autocapitalizationType = .words
            field.accessibilityIdentifier = "foldername.field"
        }
        let save = UIAlertAction(title: String(localized: "Save"), style: .default) { [weak alert] _ in
            answer(alert?.textFields?.first?.text ?? suggestion)
        }
        alert.addAction(save)
        alert.preferredAction = save
        return alert
    }

    /// What is in front once nothing is still on its way out: the picker
    /// has only just closed when its folder is asked about.
    private static func front() async -> UIViewController? {
        for _ in 0..<100 {
            if let found = settledFront() { return found }
            try? await Task.sleep(for: .milliseconds(100))
        }
        return nil
    }

    private static func settledFront() -> UIViewController? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
            .filter { $0.activationState == .foregroundActive }
        let scene = scenes.first { $0.keyWindow?.isKeyWindow == true } ?? scenes.first
        let window =
            scene?.windows.first { $0.isKeyWindow && $0.windowLevel == .normal }
            ?? scene?.windows.first { $0.windowLevel == .normal && !$0.isHidden }
        guard var top = window?.rootViewController else { return nil }
        while let next = top.presentedViewController {
            if next.isBeingDismissed || next.isBeingPresented { return nil }
            top = next
        }
        return top is UIAlertController ? nil : top
    }
}

#if DEBUG
    /// `-FerryPicks folder|backups`: what the system's picker would answer,
    /// for the interface tests over the real core, which cannot use the
    /// picker. A folder is `Picked` or `Backups` in the temporary files; a
    /// file is the newest backup in `Backups`. The folders are then opened by
    /// their path (`SetupServices.live`). A person never sets it.
    enum ScriptedPicks {
        static var isOn: Bool { LaunchArguments.string("FerryPicks") != nil }
        static var picked: URL { folder("Picked") }
        static var backups: URL { folder("Backups") }

        private static func folder(_ name: String) -> URL {
            FileManager.default.temporaryDirectory.appending(path: name, directoryHint: .notDirectory)
        }

        static func answer(for type: UTType) -> URL? {
            guard isOn else { return nil }
            if type == .folder { return LaunchArguments.string("FerryPicks") == "backups" ? backups : picked }
            let names =
                (try? FileManager.default.contentsOfDirectory(atPath: backups.path(percentEncoded: false))) ?? []
            return names.filter { $0.hasPrefix("ferry-backup-") }.max().map { backups.appending(path: $0) }
        }
    }

    /// Answers at once: with the top of the place the picker was opened
    /// for, and with the name suggested, unless told otherwise.
    final class PreviewFolderAsking: FolderAsking {
        /// The folder "chosen". `nil`: the picker was closed.
        let choice: @Sendable (URL?) -> URL?
        let called: String?

        nonisolated init(called: String? = nil, choice: @escaping @Sendable (URL?) -> URL? = PreviewFolderAsking.top) {
            self.choice = choice
            self.called = called
        }

        /// iCloud Drive for iCloud Drive; for Ferry's own folder, where the
        /// picker opens for On My iPhone, the storage one step above it.
        @Sendable nonisolated static func top(_ start: URL?) -> URL? {
            guard let start, !WholePlace.iCloudDrive.isTop(start.path(percentEncoded: false)) else { return start }
            return URL(
                fileURLWithPath: "/private/var/mobile/Containers/Shared/AppGroup/PREVIEW/File Provider Storage",
                isDirectory: true)
        }

        func pick(startingAt start: URL?) async -> URL? {
            guard let scripted = ScriptedPicks.answer(for: .folder) else { return choice(start) }
            try? FileManager.default.createDirectory(at: scripted, withIntermediateDirectories: true)
            return scripted
        }

        /// The sample backup of the stand-in core.
        func pickFile(startingAt start: URL?) async -> URL? {
            let file = FileManager.default.temporaryDirectory.appending(path: "ferry-backup-old-iphone-51c2d8.json.age")
            try? PreviewBackup.write(sample: file)
            return file
        }
        func name(suggesting suggestion: String) async -> String? { called ?? suggestion }
    }
#endif
