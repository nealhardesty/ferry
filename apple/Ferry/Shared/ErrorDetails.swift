import FerryCore
import SwiftUI

/// The part of an error that is for support, not for reading: its code, the
/// path and the library's own text, behind a Details disclosure
/// (SPEC §16.4, §22.4).
struct ErrorDetails: View {
    let error: FerryError
    @State private var expanded = false

    var body: some View {
        DisclosureGroup("Details", isExpanded: $expanded) {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(error.detailLines, id: \.self) { line in
                    Text(verbatim: line)
                        .font(.footnote.monospaced())
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .padding(.top, 4)
        }
        .font(.footnote)
    }
}

#if DEBUG
    #Preview {
        Form {
            ErrorDetails(
                error: .NotFound(
                    detail: ErrorDetail(
                        code: "store.smb.missing", retryable: false, path: "/Photos/2026",
                        message: "STATUS_OBJECT_NAME_NOT_FOUND")))
        }
    }
#endif
