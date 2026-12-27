import FerryCore
import Foundation

#if DEBUG
    /// The stand-in's line comparison: two sample versions of the file in
    /// conflict, compared by `LineDiff`. What the conflict's screen is built
    /// and tested against until the live core's call is adopted.
    extension PreviewCore {
        func compareConflict(_ conflict: ConflictRecord) async throws -> LineComparison {
            guard conflict.isComparableText else {
                throw FerryError.Unsupported(
                    detail: ErrorDetail(
                        code: "compare.not-text", retryable: false, path: conflict.path,
                        message: "not a text file on both sides"))
            }
            let versions = PreviewVersions.of(conflict)
            return LineDiff.compare(hub: versions.hub, target: versions.target)
        }
    }

    /// Two versions of a sample file, as two people would have left them.
    enum PreviewVersions {
        static func of(_ conflict: ConflictRecord) -> (hub: String, target: String) {
            let name = FileNames.name(of: conflict.path)
            let both = name.hasSuffix(".csv") ? budget : itinerary
            return (conflict.hub.size == 0 ? "" : both.hub, conflict.target.size == 0 ? "" : both.target)
        }

        private static let itinerary = (
            hub: """
            # Itinerary

            ## Monday
            - 07:40 ferry from the north quay
            - 09:15 arrive, coffee at the harbour
            - 11:00 the lighthouse walk

            ## Tuesday
            - 08:30 market
            - 13:00 lunch with Edda
            - 16:20 ferry home

            Bring: tickets, waterproofs, the good camera.
            """,
            target: """
            # Itinerary

            ## Monday
            - 07:40 ferry from the north quay
            - 09:15 arrive, coffee at the harbour
            - 11:30 the lighthouse walk (tide is late)

            ## Tuesday
            - 08:30 market
            - 13:00 lunch with Edda
            - 17:05 ferry home

            Bring: tickets, waterproofs, the good camera.
            Ask about the Wednesday sailing.
            """
        )

        private static let budget = (
            hub: """
            item,amount
            ferry,48.00
            rooms,212.50
            food,96.20
            lighthouse,12.00
            """,
            target: """
            item,amount
            ferry,48.00
            rooms,198.00
            food,96.20
            lighthouse,12.00
            bicycles,30.00
            """
        )
    }
#endif
