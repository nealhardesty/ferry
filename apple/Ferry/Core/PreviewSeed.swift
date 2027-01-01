#if DEBUG
    import FerryCore
    import Foundation

    /// The made-up files `PreviewWorld` starts with: enough of every kind that
    /// each viewer, each state of a list and each mark has something to show.
    enum PreviewSeed {
        static func name(of location: Int64) -> String {
            switch location {
            case 1: PreviewData.deviceFolder
            case 2: "NAS"
            case 3: "Papers"
            case 4: "Archive"
            case 5: "Nextcloud"
            case 6: "Scans"
            case 7: "Travel"
            case 8: "Office"
            case 9: "Workshop"
            case 10: "Google Drive"
            default: "Location \(location)"
            }
        }

        /// What a zip in the preview holds, whichever zip it is.
        static let archiveEntries: [ArchiveEntry] = [
            ArchiveEntry(
                path: "Readme.md", name: "Readme.md", isFolder: false, size: 1_204, modifiedMs: PreviewData.now),
            ArchiveEntry(path: "Charts", name: "Charts", isFolder: true, size: nil, modifiedMs: PreviewData.now),
            ArchiveEntry(
                path: "Charts/Harbour.png", name: "Harbour.png", isFolder: false, size: 482_113,
                modifiedMs: PreviewData.now),
            ArchiveEntry(
                path: "Charts/Tides.csv", name: "Tides.csv", isFolder: false, size: 18_220, modifiedMs: PreviewData.now),
            ArchiveEntry(
                path: "Manifest.txt", name: "Manifest.txt", isFolder: false, size: 640, modifiedMs: PreviewData.now),
        ]

        /// All of a server's shares (SPEC §8.11): the ones the account can
        /// open, one of them hidden. "payroll" is offered and not here.
        static func fillShares(_ state: inout PreviewWorld.State, location: Int64) {
            state.files[location] = [:]
            func add(_ path: String, _ size: UInt64? = nil) {
                for crumb in FileNames.crumbs(of: FileNames.parent(of: path))
                where state.files[location]?[crumb.path] == nil {
                    state.files[location]?[crumb.path] = PreviewWorld.Node(
                        kind: .folder, size: nil, modifiedMs: PreviewData.now)
                }
                state.files[location]?[path] = PreviewWorld.Node(
                    kind: size == nil ? .folder : .file, size: size, modifiedMs: PreviewData.now)
            }
            add("home/Letters/Harbour board.docx", 41_002)
            add("home/Timetable.pdf", 310_400)
            add("media/Films/Night Crossing.mp4", 2_301_004_112)
            add("media/Photos/Slipway.png", 2_904_112)
            add("media/Photos/Winch.png", 3_310_400)
            add("backups/Laptop 2026-12-01.zip", 12_110_400_210)
            add("C$/Windows")
        }

        /// The top of a connection to one share: that share's own files.
        static func fillOneShare(_ state: inout PreviewWorld.State, location: Int64) {
            let now = PreviewData.now
            state.files[location] = [
                "Drawings": PreviewWorld.Node(kind: .folder, size: nil, modifiedMs: now),
                "Drawings/Hull.pdf": PreviewWorld.Node(kind: .file, size: 1_210_400, modifiedMs: now),
                "Parts list.csv": PreviewWorld.Node(kind: .file, size: 18_220, modifiedMs: now),
            ]
        }

        /// A Google Drive: a folder, a file, a Google document and a
        /// shortcut, neither of which has content of its own (SPEC §8.5).
        static func fillDrive(_ state: inout PreviewWorld.State, location: Int64) {
            func node(_ kind: ItemKind, _ id: String, size: UInt64? = nil) -> PreviewWorld.Node {
                PreviewWorld.Node(kind: kind, size: size, modifiedMs: PreviewData.now, storeId: id)
            }
            state.files[location] = [
                "Plans": node(.folder, "sample-folder"),
                "Harbour plan": node(.other, "sample-document"),
                "Budget shortcut": node(.link, "sample-shortcut"),
                "Berths.pdf": node(.file, "sample-file", size: 210_400),
                "Moorings.pdf": node(.file, "sample-file-2", size: 180_400),
            ]
        }

        static func fill(_ state: inout PreviewWorld.State) {
            // Seen only with the drive scenario, which has its location.
            fillDrive(&state, location: 10)
            // Seen only with the all-shares scenario, which has their locations.
            fillShares(&state, location: 8)
            state.shareTops.insert(9)
            state.faults[ItemPlace(locationId: 9, path: "")] = PreviewSetup.sharesNotListed

            var age: Int64 = 0
            func add(_ location: Int64, _ path: String, _ size: UInt64? = nil, content: String? = nil) {
                // Each file is a little older than the one before, so sorting by
                // date has something to do.
                age += 5_400_000
                for crumb in FileNames.crumbs(of: FileNames.parent(of: path))
                where state.files[location]?[crumb.path] == nil {
                    state.files[location, default: [:]][crumb.path] = PreviewWorld.Node(
                        kind: .folder, size: nil, modifiedMs: PreviewData.now - age)
                }
                let data = content.map { Data($0.utf8) }
                state.files[location, default: [:]][path] = PreviewWorld.Node(
                    kind: size == nil && content == nil ? .folder : .file,
                    size: data.map { UInt64($0.count) } ?? size, modifiedMs: PreviewData.now - age, content: data)
            }

            // On My iPhone: a person's everyday files.
            add(1, "Notes/Packing list.md", content: PreviewContent.markdown)
            add(1, "Notes/Ideas.txt", content: PreviewContent.plainText)
            add(1, "Notes/Tide tables.csv", content: PreviewContent.csv)
            add(1, "Notes/Empty")
            add(1, "Photos/Harbour at dawn.png", 2_904_112)
            add(1, "Photos/Lighthouse.png", 3_310_400)
            add(1, "Photos/Gulls.png", 1_810_233)
            add(1, "Photos/Ferry deck.png", 2_200_871)
            add(1, "Photos/Old pier.png", 2_650_030)
            add(1, "Photos/Fog.png", 1_204_556)
            add(1, "Photos/Nets.png", 2_045_101)
            add(1, "Photos/Buoy 7.png", 1_930_442)
            add(1, "Photos/Buoy 12.png", 1_990_442)
            add(1, "Projects/ferry/README.md", content: PreviewContent.markdown)
            add(1, "Projects/ferry/Package.swift", content: PreviewContent.swift)
            add(1, "Projects/ferry/Sources/Manifest.swift", content: PreviewContent.swift)
            add(1, "Projects/ferry/config.json", content: PreviewContent.json)
            add(1, "Projects/ferry/.gitignore", content: "build/\n.DS_Store\n")
            add(1, "Projects/site/index.html", content: PreviewContent.html)
            add(
                1, "Projects/site/logo.svg",
                content: """
                    <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 80">
                      <path d="M10 50 h100 l-14 20 h-72 z" fill="#1f56c4"/>
                      <rect x="38" y="28" width="44" height="22" fill="#8fb8ff"/>
                      <rect x="56" y="12" width="8" height="16" fill="#b3261e"/>
                    </svg>

                    """)
            add(1, "Projects/site/wake.gif", 48_210)
            add(1, "Projects/site/pier.png", 31_870)
            add(1, "Music/Harbour bell.wav", 264_644)
            add(1, "Music/Engine room.wav", 264_644)
            add(1, "Timetable 2026.pdf", 310_400)
            add(1, "Crossing log.md", content: PreviewContent.markdown)
            add(1, "Shopping.txt", content: "Rope, 20 m\nBrass polish\nTea\n")
            add(1, "Charts.zip", 1_482_113)
            add(1, "Scans.zip", 8_120_400)
            add(1, ".tidewatch", content: "hidden=true\n")
            // A sync's trash: never listed (OwnFiles).
            add(1, "Music/.sync-trash/2026-12-21/Old tune.wav", 48_000)

            // NAS: big things on a server.
            add(2, "Films/The Crossing (1962).mp4", 4_812_113_004)
            add(2, "Films/Harbour Lights.mkv", 2_301_004_112)
            add(2, "Films/Trailer.mov", 48_112_004)
            add(2, "Backups/iPhone 2026-12-01.zip", 12_110_400_210)
            add(2, "Backups/iPhone 2026-11-01.zip", 11_870_112_004)
            add(2, "Documents/Lease 2026.pdf", 310_400)
            add(2, "Documents/Insurance.pdf", 1_210_400)
            add(2, "Documents/Budget.xlsx", 88_230)
            add(2, "Documents/Letter.docx", 41_002)
            add(2, "Documents/Notes.txt", content: PreviewContent.plainText)
            add(2, "Music/Sea shanties/Leave Her Johnny.wav", 264_644)
            add(2, "Music/Sea shanties/Wellerman.wav", 264_644)
            add(2, "Photos/2026/Regatta.png", 5_204_556)
            add(2, "Photos/2026/Storm.png", 4_904_556)
            add(2, "Shared")

            // Archive: a bucket. Nextcloud: a server that is not answering,
            // whose folders are shown from the cache. Scans: a long folder.
            add(4, "2025/Photos 2025.zip", 48_110_400_210)
            add(4, "2025/Documents 2025.zip", 1_870_112_004)
            add(4, "2026/Photos 2026.zip", 51_870_112_004)
            add(4, "Readme.txt", content: "Yearly archives. Nothing here changes.\n")
            add(5, "Calendar/Tides.ics", 12_400)
            add(5, "Notes/Meeting.md", content: PreviewContent.markdown)
            add(5, "Notes/Todo.txt", content: "Call the harbour master\n")
            add(5, "Shared with me")
            state.offline = [5]
            for index in 1...60 {
                add(6, "Receipt \(index).pdf", UInt64(80_000 + index * 913))
            }

            // `-FerryPreviewExtras YES`: what the interface tests of damaged
            // files and of placeholder folders look at. Not in every launch,
            // so that no other test's folder gains a row.
            if LaunchArguments.bool("FerryPreviewExtras") {
                add(7, "Torn ticket.pdf", 9_000)
                state.damaged.insert(ItemPlace(locationId: 7, path: "Torn ticket.pdf"))
                add(1, "Old films")
                // For the reader (PreviewPDF).
                for name in ["Long book", "Locked", "Scripted", "Damaged", "Wide margins", "Scanned", "Thousand pages"]
                {
                    add(1, "Books/\(name).pdf", 2_310_400)
                }
                add(1, "Books/Zebra.png", 1_930_442)
                add(1, "Books/A picture.png", 1_930_442)
                add(7, "Long book.pdf", 2_310_400)
                state.placeholders[ItemPlace(locationId: 1, path: "Old films")] = PreviewWorld.Placeholder(
                    mark: .notOnThisDevice, source: ItemPlace(locationId: 2, path: "Films"))
            }

            // `-FerryPreviewRoll YES`: a folder for swiping through.
            if LaunchArguments.bool("FerryPreviewRoll") {
                for number in 1...100 {
                    add(1, "Roll/Photo \(String(format: "%03d", number)).png", 1_930_442)
                }
                add(1, "Mixed/A picture.png", 1_930_442)
                add(1, "Mixed/B tone.wav", 210_400)
                add(1, "Mixed/C notes.txt", content: PreviewContent.plainText)
                add(1, "Mixed/D picture.png", 1_930_442)
            }

            // `-FerryPreviewFilm YES`: one film anybody may see, two in one
            // folder for two panes, and one in a vault (PreviewFilm).
            if LaunchArguments.bool("FerryPreviewFilm") {
                add(1, "Reels/Crossing.mp4", 1_204_224)
                add(1, "Reels/Landing.mp4", 1_204_224)
                add(7, "Crossing.mp4", 1_204_224)
            }

            // Travel: a second vault, unlocked.
            add(7, "Tickets/Ferry 14 March.pdf", 210_400)
            add(7, "Tickets/Train.pdf", 180_400)
            add(7, "Itinerary.md", content: PreviewContent.markdown)
            add(7, "Passport scan.png", 2_204_556)

            // Papers: the inside of a vault.
            add(3, "Passport.pdf", 1_482_113)
            add(3, "Taxes/2025 return.pdf", 610_400)
            add(
                3, "Taxes/2026 estimate.txt",
                content: "Estimate for 2026\n\nIncome ........ 48,200\nOwed .......... 6,110\n")
            add(3, "Deed.pdf", 2_310_400)
            add(3, "Recovery codes.txt", content: "A1B2-C3D4\nE5F6-G7H8\n")

            state.favourites = [
                FavouritePlace(id: 1, locationId: 1, path: "Photos", isFolder: true, name: "Photos"),
                FavouritePlace(id: 2, locationId: 2, path: "Documents", isFolder: true, name: "Documents"),
                FavouritePlace(
                    id: 3, locationId: 1, path: "Timetable 2026.pdf", isFolder: false, name: "Timetable 2026.pdf"),
            ]
            state.recents = [
                RecentPlace(
                    locationId: 1, path: "Crossing log.md", isFolder: false, openedMs: PreviewData.now - 600_000),
                RecentPlace(locationId: 1, path: "Photos", isFolder: true, openedMs: PreviewData.now - 1_800_000),
                RecentPlace(
                    locationId: 1, path: "Photos/Lighthouse.png", isFolder: false, openedMs: PreviewData.now - 4_000_000
                ),
                RecentPlace(locationId: 2, path: "Documents", isFolder: true, openedMs: PreviewData.now - 90_000_000),
                RecentPlace(
                    locationId: 2, path: "Documents/Lease 2026.pdf", isFolder: false,
                    openedMs: PreviewData.now - 100_000_000),
                RecentPlace(
                    locationId: 1, path: "Projects/ferry", isFolder: true, openedMs: PreviewData.now - 260_000_000),
            ]

            // Far down a long folder, for Show in Folder and the next file.
            if LaunchArguments.bool("FerryPreviewRoll") {
                state.recents.insert(
                    RecentPlace(
                        locationId: 1, path: "Roll/Photo 080.png", isFolder: false, openedMs: PreviewData.now - 60_000),
                    at: 0)
                state.favourites.append(
                    FavouritePlace(
                        id: 4, locationId: 1, path: "Roll/Photo 060.png", isFolder: false, name: "Photo 060.png"))
            }

            // Two finished jobs, so Transfers has a history to show: one that
            // went well and one that did not.
            var done = PreviewWorld.Draft(
                id: 11, kind: .copy, sourceLocationId: 1, sourcePaths: ["Photos"], destLocationId: 2,
                destPath: "Photos/2026", createdMs: PreviewData.now - 7_200_000)
            done.state = .done
            done.bytesDone = 20_046_187
            done.bytesTotal = 20_046_187
            done.filesDone = 9
            done.filesTotal = 9
            done.startedMs = PreviewData.now - 7_200_000
            done.finishedMs = PreviewData.now - 7_100_000
            var failed = PreviewWorld.Draft(
                id: 12, kind: .move, sourceLocationId: 6, sourcePaths: ["Receipts"], destLocationId: 1, destPath: "",
                createdMs: PreviewData.now - 3_600_000)
            failed.state = .failed
            failed.bytesDone = 4_100_000
            failed.bytesTotal = 6_471_000
            failed.filesDone = 58
            failed.filesTotal = 60
            failed.errorCode = "store.unreachable"
            failed.errorPath = "Receipt 14.pdf"
            failed.startedMs = PreviewData.now - 3_600_000
            failed.finishedMs = PreviewData.now - 3_400_000
            failed.canResume = true
            state.jobs[11] = PreviewWorld.Job(record: done, rule: .keepBoth)
            state.jobs[12] = PreviewWorld.Job(record: failed, rule: .ask)
            state.reports[12] = TransferReport(
                handled: 58, skipped: 0, failureCount: 2,
                failures: [
                    TransferFailure(path: "Receipt 14.pdf", error: .previewUnreachable),
                    TransferFailure(
                        path: "Receipt 15.pdf",
                        error: .Permission(
                            detail: ErrorDetail(
                                code: "store.permission", retryable: false, path: "Receipt 15.pdf",
                                message: "STATUS_ACCESS_DENIED"))),
                ],
                differenceCount: 0, differences: [], same: 0, created: nil)
        }
    }
#endif
