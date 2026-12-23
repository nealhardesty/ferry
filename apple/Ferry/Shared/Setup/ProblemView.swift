import FerryCore
import SwiftUI

/// Something that went wrong, in words (SPEC §22.4): what happened, what to
/// do next, and the code under Details. A screen that knows more than the
/// error's kind says it in its own words; otherwise the error's own are used.
struct Problem: Equatable, Sendable {
    var headline: LocalizedStringResource
    var advice: LocalizedStringResource?
    var error: FerryError?

    init(_ headline: LocalizedStringResource, advice: LocalizedStringResource? = nil, error: FerryError? = nil) {
        self.headline = headline
        self.advice = advice
        self.error = error
    }

    /// The error's own words.
    init(_ error: FerryError) {
        if error.isNotBuilt {
            self.init(
                "This is not in this build of Ferry yet.", advice: "It arrives in a later build.", error: error)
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

extension View {
    /// Shows a problem as an alert, for a failure with nowhere of its own on
    /// the screen.
    func problemAlert(_ problem: Binding<Problem?>) -> some View {
        alert(
            Text(problem.wrappedValue?.headline ?? "Something went wrong."),
            isPresented: Binding(
                get: { problem.wrappedValue != nil }, set: { if !$0 { problem.wrappedValue = nil } }),
            presenting: problem.wrappedValue
        ) { _ in
            Button("OK", role: .cancel) {}
        } message: { problem in
            VStack {
                if let advice = problem.advice { Text(advice) }
                if let code = problem.error?.detail().code { Text(verbatim: code) }
            }
        }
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
