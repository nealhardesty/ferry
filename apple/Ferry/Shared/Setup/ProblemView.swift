import FerryCore
import SwiftUI

/// Something that went wrong, in words (SPEC §22.4): what happened, what to
/// do next, and the code under Details. A screen that knows more than the
/// error's kind says it in its own words; otherwise the error's own are used.
struct Problem: Equatable, Sendable {
    var headline: LocalizedStringResource
    var advice: LocalizedStringResource?
    var error: FerryError?
    /// What was being done, when the screen says so: "Could not rename …".
    var title: LocalizedStringResource?
    /// Where it happened. With it the alert can offer Unlock or Sign In.
    var locationId: Int64?
    /// What to do again, for Try Again and after Unlock or Sign In.
    var retry: Retry?

    /// Something to do again.
    /// Made and run on the main actor only, by the screen that failed.
    struct Retry: @unchecked Sendable {
        var run: @MainActor () async -> Void
    }

    init(_ headline: LocalizedStringResource, advice: LocalizedStringResource? = nil, error: FerryError? = nil) {
        self.headline = headline
        self.advice = advice
        self.error = error
    }

    /// The error's own words, where it happened, and how to try again.
    init(
        _ error: FerryError, title: LocalizedStringResource? = nil, in locationId: Int64?,
        retry: (@MainActor () async -> Void)? = nil
    ) {
        self.init(error)
        self.title = title
        self.locationId = locationId
        self.retry = retry.map(Retry.init)
    }

    /// The error's own words.
    init(_ error: FerryError) {
        if error.isNotBuilt {
            self.init(
                "This is not in this build of Ferry yet.", advice: "It is not available yet.", error: error)
        } else {
            self.init(error.headline, advice: error.advice, error: error)
        }
    }

    static func == (lhs: Problem, rhs: Problem) -> Bool {
        lhs.headline.key == rhs.headline.key && lhs.advice?.key == rhs.advice?.key && lhs.error == rhs.error
    }
}

/// A problem as a row of a form. The symbol is decoration: the words carry
/// everything (SPEC §22.7).
struct ProblemRow: View {
    let problem: Problem
    var symbol = "exclamationmark.triangle.fill"

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Image(systemName: symbol)
                    .foregroundStyle(.orange)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 4) {
                    Text(problem.headline)
                        .font(.body.weight(.semibold))
                        .fixedSize(horizontal: false, vertical: true)
                    if let advice = problem.advice {
                        Text(advice)
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .accessibilityElement(children: .combine)
            if let error = problem.error {
                ErrorDetails(error: error)
            }
        }
        .padding(.vertical, 2)
    }
}

#if DEBUG
    #Preview {
        Form {
            ProblemRow(
                problem: Problem(
                    .Unreachable(
                        detail: ErrorDetail(
                            code: "store.unreachable", retryable: true, path: nil, message: "connection timed out"))))
            ProblemRow(
                problem: Problem("That password does not open this vault.", advice: "Check the keyboard and try again.")
            )
        }
    }
#endif
