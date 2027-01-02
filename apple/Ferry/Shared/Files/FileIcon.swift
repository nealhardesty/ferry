import FerryCore
import SwiftUI

/// The picture at the start of a row or in a grid cell: the file's
/// thumbnail when it has one, and until then (or otherwise) an icon for
/// its kind.
///
/// Decorative to VoiceOver: the row says the name and the kind in words.
struct FileIcon: View {
    @Environment(BrowseServices.self) private var services
    let item: BrowseItem
    /// The side of the square it is drawn in, in points.
    var side: CGFloat = 40
    /// Ask for the 1,024 pixel thumbnail (large icons), not the 256 one.
    var large = false
    var priority: Int32 = 10

    @Environment(\.displayScale) private var scale
    @State private var image: UIImage?

    private var kind: FileKind { FileKind(item) }

    var body: some View {
        let dots = Int((side * scale).rounded(.up))
        let thumbnails = services.thumbnails
        ZStack {
            if let image = image ?? thumbnails.cached(item, large: true, dots: dots)
                ?? thumbnails.cached(item, large: false)
            {
                Image(uiImage: image)
                    .resizable()
                    .aspectRatio(contentMode: .fill)
                    .frame(width: side, height: side)
                    .clipShape(.rect(cornerRadius: side * 0.16, style: .continuous))
                    .overlay {
                        RoundedRectangle(cornerRadius: side * 0.16, style: .continuous)
                            .strokeBorder(.separator, lineWidth: 0.5)
                    }
                    .transition(.opacity)
            } else {
                KindIcon(kind: kind, side: side)
            }
        }
        .frame(width: side, height: side)
        .opacity(item.hidden ? 0.5 : 1)
        .accessibilityHidden(true)
        .task(id: ThumbnailStore.key(item, large: large, dots: dots)) {
            if let sharp = thumbnails.cached(item, large: true, dots: dots) {
                image = sharp
                return
            }
            guard await thumbnails.wants(item) else {
                image = nil
                return
            }
            // A large icon of a file elsewhere: one picture, one transfer.
            let isHere = services.isOnDevice(item.locationId)
            if large, !isHere {
                image = await thumbnails.image(for: item, large: true, dots: dots, priority: priority)
                return
            }
            // The small one is made three to five times as fast, so it is there
            // while the folder is scrolled. Once the cell stays on screen,
            // one that is too small for it gives way to a sharp one, where
            // that costs no transfer (SPEC §9.6).
            image = await thumbnails.image(for: item, large: false, priority: priority)
            guard isHere, side >= Self.sharpFrom, image.map({ Self.isSoft($0, over: dots) }) ?? large else { return }
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled else { return }
            if let sharp = await thumbnails.image(for: item, large: true, dots: dots, priority: priority - 1) {
                image = sharp
            }
        }
    }

    /// Medium icons and larger. A row shows no more dots than the small
    /// thumbnail has, and small icons want few more.
    static let sharpFrom: CGFloat = 100

    /// Whether a picture that is cut to a square of that many dots has too
    /// few across. A tenth too few is not seen.
    static func isSoft(_ image: UIImage, over dots: Int) -> Bool {
        min(image.size.width, image.size.height) * image.scale < CGFloat(dots) * 0.9
    }
}

/// The icon of a kind of file, on a soft tile of its colour.
struct KindIcon: View {
    let kind: FileKind
    var side: CGFloat = 40

    var body: some View {
        if kind == .folder || kind == .share {
            Image(systemName: kind.symbol)
                .resizable()
                .aspectRatio(contentMode: .fit)
                .symbolRenderingMode(.hierarchical)
                .foregroundStyle(kind.tint)
                .frame(width: side * 0.86, height: side * 0.86)
                .frame(width: side, height: side)
        } else {
            RoundedRectangle(cornerRadius: side * 0.22, style: .continuous)
                .fill(kind.tint.opacity(0.14))
                .overlay {
                    Image(systemName: kind.symbol)
                        .font(.system(size: side * 0.42, weight: .medium))
                        .foregroundStyle(kind.tint)
                }
                .frame(width: side, height: side)
        }
    }
}

/// A mark on a file (SPEC §17.2): a symbol with a spoken label, never
/// colour alone.
struct ItemMarkView: View {
    let mark: ItemMark

    var body: some View {
        Image(systemName: symbol)
            .font(.footnote.weight(.semibold))
            .foregroundStyle(.secondary)
            .accessibilityLabel(Text(label))
    }

    private var symbol: String {
        switch mark {
        case .synced: "checkmark.circle"
        case .waitingToUpload: "arrow.up.circle"
        case .waitingToDownload: "arrow.down.circle"
        case .conflict: "exclamationmark.triangle"
        case .notOnThisDevice: "icloud.slash"
        case .keptNotSyncing: "pause.circle"
        case .skipped: "minus.circle"
        case .other: "circle.dotted"
        }
    }

    var label: LocalizedStringResource {
        switch mark {
        case .synced: "Synced"
        case .waitingToUpload: "Waiting to upload"
        case .waitingToDownload: "Waiting to download"
        case .conflict: "Conflict"
        case .notOnThisDevice: "Not on this device"
        case .keptNotSyncing: "Kept, not syncing"
        case .skipped: "Skipped"
        case .other: "Has a status"
        }
    }
}
