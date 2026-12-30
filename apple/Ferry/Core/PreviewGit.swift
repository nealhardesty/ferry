#if DEBUG
    import FerryCore
    import Foundation
    import Synchronization

    /// The repositories behind `PreviewCore`: commits, a staging area and a
    /// remote, all in memory. The working copies are ordinary files of
    /// `PreviewWorld`, so a file edited in the stand-in's editor shows as
    /// changed here, as it would in the app.
    ///
    /// `-FerryPreviewScenario git` starts with three repositories and a
    /// GitHub account signed in; every other scenario starts with none.
    final class PreviewGit: Sendable {
        /// The one token the sample GitHub refuses.
        static let refusedToken = "wrong"
        static let login = "sam-example"

        /// What the remote gained that this copy does not have yet.
        struct Incoming: Sendable {
            var summary: String
            var files: [String: String]
        }

        struct Commit: Sendable {
            var commit: GitCommit
            /// The tracked text files after it.
            var tree: [String: String]
        }

        struct Repository: Sendable {
            var record: GitRepository
            /// Newest first, by branch.
            var branches: [String: [Commit]]
            var remoteBranches: Set<String>
            /// What is staged: the whole tree the next commit would have.
            var index: [String: String]
            var incoming: [Incoming] = []
            var refusesSignIn = false
            /// What was discarded, newest first: the kept texts by path.
            var discarded: [(record: GitDiscarded, texts: [String: String])] = []

            var head: [Commit] {
                get { branches[record.branch] ?? [] }
                set { branches[record.branch] = newValue }
            }
            var tree: [String: String] { head.first?.tree ?? [:] }
        }

        struct State: Sendable {
            var nextId: Int64 = 100
            var nextCommit = 1
            var repositories: [Repository] = []
            var account: GitHubAccount?
            var offersCode = true
            var requests: [Int64: [GitPullRequestDetail]] = [:]
            var stopped: Set<Int64> = []
            /// Repositories in the middle of a long run.
            var busy: Set<Int64> = []
        }

        let state: Mutex<State>
        /// How long each step of a clone or a sync takes.
        let pace: Mutex<Duration> = Mutex(.milliseconds(120))
        private let readers = Mutex<[UUID: AsyncStream<Int64>.Continuation]>([:])

        init() {
            state = Mutex(State())
            // `-FerryGitHubCode NO`: a build with no client ID.
            if LaunchArguments.string("FerryGitHubCode") == "NO" { state.withLock { $0.offersCode = false } }
        }

        /// Files another app saved while Ferry changed the folder
        /// (SPEC §11.2): `-FerryGitGivenBack one`, `beside`,
        /// `nameless`, `several` or `mixed`.
        static func givenBack(_ which: String?) -> [GitGivenBack] {
            let one = GitGivenBack(path: "README.md", nowAt: "README.md", atMs: PreviewData.now)
            let beside = GitGivenBack(
                path: "Notes/notes.md", nowAt: "Notes/notes (kept by Ferry).md", atMs: PreviewData.now)
            let nameless = GitGivenBack(path: "", nowAt: "File kept by Ferry", atMs: PreviewData.now)
            switch which {
            case "one": return [one]
            case "nameless": return [nameless]
            case "mixed": return [one, beside, nameless]
            case "beside": return [beside]
            case "several":
                return [one, beside, GitGivenBack(path: "config.json", nowAt: "config.json", atMs: PreviewData.now)]
            default: return []
            }
        }

        func read<T: Sendable>(_ body: (State) throws -> T) rethrows -> T { try state.withLock { try body($0) } }

        func change<T: Sendable>(_ id: Int64, _ body: (inout Repository, inout State) throws -> T) throws -> T {
            try state.withLock { state in
                guard let index = state.repositories.firstIndex(where: { $0.record.id == id }) else {
                    throw PreviewSetup.error(.notFound, "git.repo.missing")
                }
                var repository = state.repositories[index]
                let answer = try body(&repository, &state)
                state.repositories[index] = repository
                return answer
            }
        }

        func pause() async {
            let pace = pace.withLock { $0 }
            if pace > .zero { try? await Task.sleep(for: pace) }
        }

        func changes() -> AsyncStream<Int64> {
            let (stream, continuation) = AsyncStream.makeStream(of: Int64.self)
            let id = UUID()
            readers.withLock { $0[id] = continuation }
            continuation.onTermination = { [weak self] _ in _ = self?.readers.withLock { $0.removeValue(forKey: id) } }
            return stream
        }

        func announce(_ id: Int64) {
            for reader in readers.withLock({ Array($0.values) }) { reader.yield(id) }
        }

        // MARK: Working things out

        /// What differs between two trees.
        static func changes(from old: [String: String], to new: [String: String]) -> [GitFileChange] {
            Set(old.keys).union(new.keys).sorted().compactMap { path in
                switch (old[path], new[path]) {
                case (nil, let text?):
                    return GitFileChange(
                        path: path, oldPath: nil, kind: .added, added: LineDiff.lines(of: text).count, removed: 0)
                case (let text?, nil):
                    return GitFileChange(
                        path: path, oldPath: nil, kind: .deleted, added: 0, removed: LineDiff.lines(of: text).count)
                case (let before?, let after?) where before != after:
                    let lines = LineDiff.compare(hub: before, target: after).lines
                    return GitFileChange(
                        path: path, oldPath: nil, kind: .modified, added: lines.count { $0.kind == .onlyInTarget },
                        removed: lines.count { $0.kind == .onlyInHub })
                default: return nil
                }
            }
        }

        /// Two texts as hunks with three lines around each change.
        static func diff(from old: String?, to new: String?) -> GitDiff {
            if (old ?? new)?.hasPrefix(binaryPrefix) ?? false { return GitDiff(content: .binary) }
            let lines = LineDiff.compare(hub: old ?? "", target: new ?? "").lines
            let changed = lines.indices.filter { lines[$0].kind != .same }
            var hunks: [GitHunk] = []
            var range: ClosedRange<Int>?
            func close() {
                guard let range else { return }
                hunks.append(
                    GitHunk(
                        lines: lines[range].map { line in
                            let kind: GitLine.Kind =
                                switch line.kind {
                                case .same: .same
                                case .onlyInHub: .removed
                                case .onlyInTarget: .added
                                }
                            return GitLine(
                                kind: kind, old: line.hubNumber, new: line.targetNumber, text: line.text)
                        }))
            }
            for index in changed {
                let around = max(0, index - 3)...min(lines.count - 1, index + 3)
                if let open = range, around.lowerBound <= open.upperBound + 1 {
                    range = open.lowerBound...around.upperBound
                } else {
                    close()
                    range = around
                }
            }
            close()
            return GitDiff(content: .lines(hunks))
        }

        /// Marks a sample file that is not text.
        static let binaryPrefix = "\u{0}binary"

        static func commit(
            _ state: inout State, _ summary: String, body: String = "", author: String = "Sam Example",
            hoursAgo: Int64 = 0, pushed: Bool, tree: [String: String]
        ) -> Commit {
            state.nextCommit += 1
            let number = UInt64(state.nextCommit) &* 0x9E37_79B9_7F4A_7C15
            let id = String(format: "%016llx%016llx%08x", number, number.byteSwapped, state.nextCommit)
            return Commit(
                commit: GitCommit(
                    id: id, summary: summary, body: body, author: author,
                    email: "sam-example@users.noreply.github.com",
                    timeMs: PreviewData.now - hoursAgo * 3_600_000 + Int64(state.nextCommit), pushed: pushed),
                tree: tree)
        }
    }

    // MARK: Sample repositories

    extension PreviewGit {
        /// Puts the sample repositories in place: their locations, their
        /// files, their history.
        func seed(setup: PreviewSetup, world: PreviewWorld) {
            let readme = "# Tidewatch\n\nTide times for small harbors.\n\n## Use\n\nRun `tidewatch today`.\n"
            let source = """
                import Foundation

                struct Tide {
                    var time: Date
                    var height: Double
                }

                func next(after date: Date, in tides: [Tide]) -> Tide? {
                    tides.first { $0.time > date }
                }

                """
            let settings = "{\n  \"harbor\": \"Portree\",\n  \"units\": \"meters\"\n}\n"
            let base = [
                "README.md": readme, "Sources/Tide.swift": source, "config.json": settings, ".gitignore": "build/\n",
                "Old notes.txt": "Kept for reference.\n",
            ]
            var work = base
            work["README.md"] = readme.replacingOccurrences(
                of: "Run `tidewatch today`.", with: "Run `tidewatch today`, or `tidewatch week` for seven days.")
            work["Sources/Tide.swift"] = source.replacingOccurrences(
                of: "    tides.first { $0.time > date }",
                with:
                    "    // The list is in order, so the first one after the date is the next one, whatever the harbor.\n    tides.first { $0.time > date }"
            )
            work["Winter hours.md"] = "# Winter hours\n\n- Monday to Friday, 9 to 4\n- Closed at weekends\n"
            var staged = base
            staged["Sources/Tide.swift"] = work["Sources/Tide.swift"]

            let notes = ["Notes.md": "# Notes\n\nFirst line.\n", "Harbors/Portree.md": "Depth: 4 m\n"]
            var notesHere = notes
            notesHere["Harbors/Portree.md"] = "Depth: 5 m\n"

            let repositories: [Repository] = state.withLock { state in
                let first = [
                    Self.commit(&state, "Read the harbor from config.json", hoursAgo: 20, pushed: true, tree: base),
                    Self.commit(
                        &state, "Find the next tide", body: "Takes the first tide after a date.\n\nCloses #4.",
                        author: "Alex Example", hoursAgo: 46, pushed: true,
                        tree: base.filter { $0.key != "config.json" }),
                    Self.commit(
                        &state, "First commit", hoursAgo: 90, pushed: true,
                        tree: base.filter { $0.key == "README.md" || $0.key == ".gitignore" }),
                ]
                let second = [
                    Self.commit(&state, "Correct the depth at Portree", hoursAgo: 3, pushed: false, tree: notesHere),
                    Self.commit(&state, "Start the notes", hoursAgo: 70, pushed: true, tree: notes),
                ]
                let third = [Self.commit(&state, "Plans of the slip", hoursAgo: 400, pushed: true, tree: notes)]
                return [
                    Repository(
                        record: GitRepository(
                            id: 1, locationId: 21, name: "tidewatch",
                            remote: "https://github.com/sam-example/tidewatch.git",
                            webAddress: URL(string: "https://github.com/sam-example/tidewatch"),
                            gitHubName: "sam-example/tidewatch", branch: "main", defaultBranch: "main",
                            lastSyncMs: PreviewData.now - 3_600_000,
                            givenBack: Self.givenBack(LaunchArguments.string("FerryGitGivenBack"))),
                        branches: ["main": first, "week-view": Array(first.dropFirst())],
                        remoteBranches: ["main", "week-view", "release"], index: staged),
                    Repository(
                        record: GitRepository(
                            id: 2, locationId: 22, name: "harbor-notes",
                            remote: "https://github.com/sam-example/harbor-notes.git",
                            webAddress: URL(string: "https://github.com/sam-example/harbor-notes"),
                            gitHubName: "sam-example/harbor-notes", branch: "main", defaultBranch: "main"),
                        branches: ["main": second], remoteBranches: ["main"], index: notesHere,
                        incoming: [
                            Incoming(
                                summary: "Depth after dredging", files: ["Harbors/Portree.md": "Depth: 6 m\n"])
                        ]),
                    Repository(
                        record: GitRepository(
                            id: 3, locationId: 23, name: "boatyard", remote: "https://git.example.com/sam/boatyard.git",
                            branch: "main", defaultBranch: "main", unusual: .rebase),
                        branches: ["main": third], remoteBranches: ["main"], index: notes),
                ]
            }
            for (repository, files) in zip(repositories, [work, notesHere, notes]) {
                place(repository.record, files: files, setup: setup, world: world)
            }
            // `-FerryGitInside YES`, with the extras: one more, kept
            // inside the place “Work”.
            var inside: [Repository] = []
            if LaunchArguments.bool("FerryGitInside") {
                let start = state.withLock { Self.commit(&$0, "The moorings", hoursAgo: 60, pushed: true, tree: notes) }
                let record = GitRepository(
                    id: 4, locationId: 24, name: "moorings", remote: "https://git.example.com/sam/moorings.git",
                    branch: "main", defaultBranch: "main")
                place(record, in: ItemPlace(locationId: 30, path: ""), files: notes, setup: setup, world: world)
                inside = [
                    Repository(record: record, branches: ["main": [start]], remoteBranches: ["main"], index: notes)
                ]
            }
            state.withLock { state in
                state.repositories = repositories + inside
                state.account = Self.account
                state.requests[1] = Self.sampleRequests
            }
        }

        static let account = GitHubAccount(
            id: 41, login: login, name: "Sam Example", commitEmail: "1234+sam-example@users.noreply.github.com")

        /// Makes a repository's location and puts its files there.
        /// In a location of its own; inside another one it is hidden, as
        /// the core records it.
        func place(
            _ record: GitRepository, in parent: ItemPlace? = nil, files: [String: String], setup: PreviewSetup,
            world: PreviewWorld
        ) {
            setup.change { state in
                guard let parent, let above = state.locations.first(where: { $0.id == parent.locationId }) else {
                    state.locations.append(
                        PreviewData.location(
                            id: record.locationId, name: record.name, kind: .device,
                            path: setup.documents + "/Repositories/" + record.name))
                    return
                }
                let inside = parent.path.isEmpty ? record.name : parent.path + "/" + record.name
                state.locations.append(
                    LocationRecord(
                        id: record.locationId, name: record.name, kind: .device, connectionId: nil,
                        path: above.path + "/" + inside, vaultId: nil, hasBookmark: false, abilities: nil,
                        probedMs: nil, createdMs: 0, updatedMs: 0, hidden: true, parentLocationId: above.id,
                        parentPath: inside))
            }
            world.state.withLock { state in
                state.files[record.locationId] = [:]
                Self.write(files, to: record.locationId, in: &state)
            }
        }

        /// Writes text files, with the folders above them.
        static func write(_ files: [String: String], to location: Int64, in state: inout PreviewWorld.State) {
            for (path, text) in files {
                let now = PreviewWorld.tick(&state)
                for crumb in FileNames.crumbs(of: FileNames.parent(of: path))
                where state.files[location]?[crumb.path] == nil {
                    state.files[location, default: [:]][crumb.path] = PreviewWorld.Node(
                        kind: .folder, size: nil, modifiedMs: now)
                }
                state.files[location, default: [:]][path] = PreviewWorld.Node(
                    kind: .file, size: UInt64(text.utf8.count), modifiedMs: now, content: Data(text.utf8))
            }
        }

        static let gitHubRepositories: [GitHubRepository] = {
            let named: [(String, String?, Bool, UInt64)] = [
                ("sam-example/tidewatch", "Tide times for small harbors", false, 420),
                ("sam-example/harbor-notes", nil, true, 12),
                ("sam-example/timetable", "The winter and summer timetables", false, 96),
                ("example-org/charts", "Charts and soundings, large", true, 1_840_000),
                ("sam-example/dotfiles", nil, false, 20),
            ]
            let more = (1...30).map { ("sam-example/exercise-\($0)", String?.none, false, UInt64(8 + $0)) }
            return (named + more).enumerated().map { index, entry in
                GitHubRepository(
                    fullName: entry.0, summary: entry.1, address: "https://github.com/\(entry.0).git",
                    isPrivate: entry.2, isFork: false, updatedMs: PreviewData.now - Int64(index) * 86_400_000,
                    sizeKB: entry.3)
            }
        }()

        static let sampleRequests: [GitPullRequestDetail] = [
            GitPullRequestDetail(
                request: GitPullRequest(
                    number: 12, title: "Show a whole week", author: "alex-example", state: .open,
                    updatedMs: PreviewData.now - 7_200_000, head: "week-view", base: "main",
                    webAddress: URL(string: "https://github.com/sam-example/tidewatch/pull/12")),
                body: "Adds `tidewatch week`.\n\n- Seven days from today\n- The same columns as `today`",
                comments: [
                    GitPullRequestDetail.Comment(
                        id: 1, author: "sam-example", body: "Can the first column be the day's name?",
                        timeMs: PreviewData.now - 5_400_000, path: nil),
                    GitPullRequestDetail.Comment(
                        id: 2, author: "alex-example", body: "Yes, done.", timeMs: PreviewData.now - 3_600_000,
                        path: "Sources/Tide.swift"),
                ],
                checks: [
                    GitPullRequestDetail.Check(name: "build", state: .passed),
                    GitPullRequestDetail.Check(name: "test (macOS)", state: .running),
                    GitPullRequestDetail.Check(name: "lint", state: .failed),
                ],
                files: [
                    GitFileChange(path: "Sources/Tide.swift", oldPath: nil, kind: .modified, added: 2, removed: 1),
                    GitFileChange(path: "Sources/Week.swift", oldPath: nil, kind: .added, added: 24, removed: 0),
                ]),
            GitPullRequestDetail(
                request: GitPullRequest(
                    number: 9, title: "Read the harbor from config.json", author: "sam-example", state: .merged,
                    updatedMs: PreviewData.now - 72_000_000, head: "config", base: "main",
                    webAddress: URL(string: "https://github.com/sam-example/tidewatch/pull/9")),
                body: "", comments: [], checks: [], files: []),
        ]
    }
#endif
