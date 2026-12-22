-- Migration 1: the whole data model of ARCHITECTURE §8.
--
-- Every table is here from the start, including the ones later phases use,
-- so later work never waits on a migration.
--
-- Conventions (ARCHITECTURE §8 states them; this file keeps them):
--   * Times are Unix milliseconds, UTC, as INTEGER.
--   * Paths are relative to their location's root, '/'-separated, with no
--     leading or trailing slash. The root itself is ''.
--   * Enumerations are short lower-case text. They carry no CHECK
--     constraint: adding a value must not need a table rebuild. The Rust
--     types refuse a value they do not know.
--   * JSON columns are TEXT holding one JSON value.
--   * Sizes are bytes.
--   * `secret_ref` is the NAME of a Keychain or Keystore item. No secret is
--     ever stored in this file (SPEC §14.2).
--   * Every table is STRICT.
--   * Deleting a definition that something else is built on is refused
--     (ON DELETE RESTRICT). Deleting a sync or a pair removes its snapshot
--     and history with it (ON DELETE CASCADE): SPEC §6.18.

-- ---------------------------------------------------------------- identity

CREATE TABLE meta (
    key   TEXT NOT NULL PRIMARY KEY,
    value TEXT NOT NULL
) STRICT, WITHOUT ROWID;

INSERT INTO meta (key, value) VALUES
    ('device_id',  lower(hex(randomblob(16)))),
    ('created_at', CAST(CAST(unixepoch('subsec') * 1000 AS INTEGER) AS TEXT));

CREATE TABLE setting (
    key        TEXT    NOT NULL PRIMARY KEY,
    value      TEXT    NOT NULL,          -- JSON
    updated_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- ------------------------------------------------- accounts and connections

CREATE TABLE account (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    kind         TEXT    NOT NULL,        -- google | github
    display_name TEXT    NOT NULL,
    login        TEXT,                    -- the account's own name for itself: an address or a user name
    secret_ref   TEXT,
    scopes       TEXT    NOT NULL DEFAULT '[]',   -- JSON array of strings
    state        TEXT    NOT NULL DEFAULT 'ok',   -- ok | needs_sign_in
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
) STRICT;

CREATE TABLE connection (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    kind            TEXT    NOT NULL,     -- smb | s3 | google_drive | webdav | icloud
    name            TEXT    NOT NULL,
    settings        TEXT    NOT NULL DEFAULT '{}',  -- JSON object; never a secret
    secret_ref      TEXT,
    account_id      INTEGER REFERENCES account (id) ON DELETE RESTRICT,
    home_address    TEXT,
    away_address    TEXT,
    last_success_at INTEGER,
    state           TEXT    NOT NULL DEFAULT 'unknown', -- unknown | ok | unreachable | needs_sign_in
    state_detail    TEXT,                 -- an error code, never library text
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
) STRICT;

CREATE INDEX connection_account ON connection (account_id) WHERE account_id IS NOT NULL;

-- ----------------------------------------------------- locations and vaults

CREATE TABLE location (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    kind          TEXT    NOT NULL,       -- device | icloud | remote | vault
    name          TEXT    NOT NULL,
    connection_id INTEGER REFERENCES connection (id) ON DELETE RESTRICT,
    root_path     TEXT    NOT NULL DEFAULT '',
    bookmark      BLOB,                   -- the platform's handle to a picked folder
    vault_id      INTEGER REFERENCES vault (id) ON DELETE CASCADE,  -- set when this location is the inside of a vault
    abilities     TEXT,                   -- JSON: what probe() found; NULL until probed
    probed_at     INTEGER,
    marker_kind   TEXT,                   -- file | store_id; NULL when the root carries no marker (SPEC §6.19)
    marker        TEXT,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;

CREATE INDEX location_connection ON location (connection_id) WHERE connection_id IS NOT NULL;
CREATE INDEX location_vault      ON location (vault_id)      WHERE vault_id IS NOT NULL;

CREATE TABLE vault (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    location_id      INTEGER NOT NULL REFERENCES location (id) ON DELETE RESTRICT, -- where the encrypted files are
    name             TEXT    NOT NULL,
    lock_after_secs  INTEGER,             -- NULL: the global setting
    keep_password    INTEGER NOT NULL DEFAULT 0,  -- behind biometrics (SPEC §10.5)
    unattended       INTEGER NOT NULL DEFAULT 0,  -- password available to background runs
    secret_ref       TEXT,                -- set only while the password is kept
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
) STRICT;

CREATE INDEX vault_location ON vault (location_id);

-- -------------------------------------------------------------------- syncs

CREATE TABLE sync (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    name             TEXT    NOT NULL,
    hub_location_id  INTEGER NOT NULL REFERENCES location (id) ON DELETE RESTRICT,
    mode             TEXT    NOT NULL,    -- mirror | two_way | add_only
    conflict_rule    TEXT    NOT NULL,    -- keep_both | newest_wins | hub_wins | target_wins
    triggers         TEXT    NOT NULL DEFAULT '[]',  -- JSON, owned by the engine (SPEC §5.3)
    conditions       TEXT,                -- JSON (SPEC §5.4); NULL: the global default
    filter_text      TEXT    NOT NULL DEFAULT '',
    include_git      INTEGER NOT NULL DEFAULT 0,
    max_file_size    INTEGER,
    oldest_modified  INTEGER,
    mobile_max_size  INTEGER,
    guard_percent    INTEGER NOT NULL DEFAULT 25,
    trash_days       INTEGER NOT NULL DEFAULT 30,
    use_trash        INTEGER NOT NULL DEFAULT 1,
    enabled          INTEGER NOT NULL DEFAULT 1,
    needs_preview    INTEGER NOT NULL DEFAULT 1,  -- the next run shows its plan (SPEC §6.10, §6.18)
    position         INTEGER NOT NULL DEFAULT 0,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
) STRICT;

CREATE INDEX sync_hub ON sync (hub_location_id);

CREATE TABLE sync_pair (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    sync_id             INTEGER NOT NULL REFERENCES sync (id) ON DELETE CASCADE,
    target_location_id  INTEGER NOT NULL REFERENCES location (id) ON DELETE RESTRICT,
    position            INTEGER NOT NULL DEFAULT 0,
    enabled             INTEGER NOT NULL DEFAULT 1,
    -- The snapshot's standing. NULL means there is no trustworthy snapshot
    -- and the next run is a first run (SPEC §6.10).
    snapshot_since      INTEGER,
    -- The identity markers the snapshot was taken against (SPEC §6.19).
    hub_marker          TEXT,
    target_marker       TEXT,
    last_run_id         INTEGER REFERENCES run (id) ON DELETE SET NULL,
    last_run_at         INTEGER,
    last_result         TEXT,             -- a run result, for this pair alone
    last_detail         TEXT,             -- an error code or the unmet condition
    last_success_at     INTEGER,
    created_at          INTEGER NOT NULL,
    UNIQUE (sync_id, target_location_id)
) STRICT;

CREATE INDEX sync_pair_target   ON sync_pair (target_location_id);
CREATE INDEX sync_pair_last_run ON sync_pair (last_run_id) WHERE last_run_id IS NOT NULL;

-- One row per file or folder per pair. Clustered on (pair, path), so a whole
-- pair loads as one range scan in path order and a subtree is a sub-range.
CREATE TABLE snapshot_entry (
    pair_id          INTEGER NOT NULL REFERENCES sync_pair (id) ON DELETE CASCADE,
    path             TEXT    NOT NULL,
    kind             TEXT    NOT NULL,    -- file | folder
    hub_size         INTEGER,
    hub_modified     INTEGER,
    hub_version      TEXT,
    hub_store_id     TEXT,
    target_size      INTEGER,
    target_modified  INTEGER,
    target_version   TEXT,
    target_store_id  TEXT,
    hash_kind        TEXT,                -- md5 | sha1 | sha256 | ...; NULL with hash
    hash             BLOB,
    synced_at        INTEGER NOT NULL,
    PRIMARY KEY (pair_id, path)
) STRICT, WITHOUT ROWID;

-- ------------------------------------------------------------ runs, journal

CREATE TABLE run (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    sync_id          INTEGER NOT NULL REFERENCES sync (id) ON DELETE CASCADE,
    trigger          TEXT    NOT NULL,    -- manual | on_open | on_change | scheduled | automation
    started_at       INTEGER NOT NULL,
    ended_at         INTEGER,             -- NULL while the run is open
    result           TEXT,                -- NULL while open; done | done_with_issues | waiting | stopped_by_guard | failed
    detail           TEXT,                -- the unmet condition or the guard that tripped
    error_code       TEXT,
    files_to_target  INTEGER NOT NULL DEFAULT 0,
    files_to_hub     INTEGER NOT NULL DEFAULT 0,
    trashed          INTEGER NOT NULL DEFAULT 0,
    renamed          INTEGER NOT NULL DEFAULT 0,
    conflicts        INTEGER NOT NULL DEFAULT 0,
    skipped          INTEGER NOT NULL DEFAULT 0,
    failed           INTEGER NOT NULL DEFAULT 0,
    bytes_to_target  INTEGER NOT NULL DEFAULT 0,
    bytes_to_hub     INTEGER NOT NULL DEFAULT 0,
    items_pruned     INTEGER NOT NULL DEFAULT 0   -- 1 once retention removed the per-file detail
) STRICT;

CREATE INDEX run_sync ON run (sync_id, id);
CREATE INDEX run_open ON run (sync_id) WHERE ended_at IS NULL;

CREATE TABLE run_item (
    id            INTEGER PRIMARY KEY,
    run_id        INTEGER NOT NULL REFERENCES run (id) ON DELETE CASCADE,
    pair_id       INTEGER NOT NULL REFERENCES sync_pair (id) ON DELETE CASCADE,
    seq           INTEGER NOT NULL,       -- the order of the plan within the run
    path          TEXT    NOT NULL,
    from_path     TEXT,                   -- a rename's old path
    action        TEXT    NOT NULL,
    side          TEXT,                   -- hub | target: the side the action writes to
    state         TEXT    NOT NULL DEFAULT 'planned', -- planned | running | done | failed | skipped
    bytes         INTEGER NOT NULL DEFAULT 0,
    bytes_done    INTEGER NOT NULL DEFAULT 0,
    attempts      INTEGER NOT NULL DEFAULT 0,
    error_code    TEXT,
    detail        TEXT,                   -- a reason code for a skip or a conflict kind
    temp_name     TEXT,                   -- the temporary file while it exists (SPEC §6.6)
    started_at    INTEGER,
    finished_at   INTEGER,
    UNIQUE (run_id, seq)
) STRICT;

CREATE INDEX run_item_state ON run_item (run_id, state, seq);
CREATE INDEX run_item_pair  ON run_item (pair_id);

-- Files a sync cannot handle (SPEC §6.5). Each appears once in the sync's
-- Issues list however many runs meet it.
CREATE TABLE sync_issue (
    id            INTEGER PRIMARY KEY,
    pair_id       INTEGER NOT NULL REFERENCES sync_pair (id) ON DELETE CASCADE,
    path          TEXT    NOT NULL,
    code          TEXT    NOT NULL,       -- a reason code the apps turn into words
    side          TEXT,
    detail        TEXT,
    first_seen_at INTEGER NOT NULL,
    last_seen_at  INTEGER NOT NULL,
    last_run_id   INTEGER REFERENCES run (id) ON DELETE SET NULL,
    UNIQUE (pair_id, path, code)
) STRICT;

CREATE INDEX sync_issue_run ON sync_issue (last_run_id) WHERE last_run_id IS NOT NULL;

CREATE TABLE conflict (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    pair_id          INTEGER NOT NULL REFERENCES sync_pair (id) ON DELETE CASCADE,
    path             TEXT    NOT NULL,
    kind             TEXT    NOT NULL,    -- both_changed | unknown_in_mirror | empty_replacement | type_changed
    entry_kind       TEXT    NOT NULL DEFAULT 'file',
    hub_size         INTEGER,
    hub_modified     INTEGER,
    hub_version      TEXT,
    hub_store_id     TEXT,
    target_size      INTEGER,
    target_modified  INTEGER,
    target_version   TEXT,
    target_store_id  TEXT,
    kept_copy        TEXT,                -- path of the conflict copy, when both were kept (SPEC §6.7)
    state            TEXT    NOT NULL DEFAULT 'open',  -- open | resolved
    resolution       TEXT,                -- keep_hub | keep_target | keep_both | gone
    run_id           INTEGER REFERENCES run (id) ON DELETE SET NULL,
    raised_at        INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    resolved_at      INTEGER
) STRICT;

-- At most one open conflict for a path in a pair: raising it again updates it.
CREATE UNIQUE INDEX conflict_open  ON conflict (pair_id, path) WHERE state = 'open';
CREATE INDEX conflict_state        ON conflict (state, resolved_at);
CREATE INDEX conflict_pair         ON conflict (pair_id, id);
CREATE INDEX conflict_run          ON conflict (run_id) WHERE run_id IS NOT NULL;

CREATE TABLE trash_entry (
    id             INTEGER PRIMARY KEY,
    pair_id        INTEGER NOT NULL REFERENCES sync_pair (id) ON DELETE CASCADE,
    side           TEXT    NOT NULL,      -- hub | target
    original_path  TEXT    NOT NULL,
    trash_path     TEXT    NOT NULL,      -- relative to that side's root; a store's own trash ID on Drive
    kind           TEXT    NOT NULL DEFAULT 'file',
    size           INTEGER,
    run_id         INTEGER REFERENCES run (id) ON DELETE SET NULL,
    trashed_at     INTEGER NOT NULL,
    expires_at     INTEGER NOT NULL
) STRICT;

CREATE INDEX trash_expiry ON trash_entry (expires_at);
CREATE INDEX trash_pair   ON trash_entry (pair_id, side, trashed_at);
CREATE INDEX trash_run    ON trash_entry (run_id) WHERE run_id IS NOT NULL;

CREATE TABLE exclusion (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    sync_id      INTEGER NOT NULL REFERENCES sync (id) ON DELETE CASCADE,
    pair_id      INTEGER REFERENCES sync_pair (id) ON DELETE CASCADE,  -- NULL: every pair of the sync
    path         TEXT    NOT NULL,        -- in the hub
    kind         TEXT    NOT NULL,        -- file | folder
    store_id     TEXT,                    -- the hub item's stable ID, where the store has one
    kept_copies  INTEGER NOT NULL DEFAULT 0,
    created_at   INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX exclusion_item ON exclusion (sync_id, ifnull(pair_id, 0), path);
CREATE INDEX exclusion_pair        ON exclusion (pair_id) WHERE pair_id IS NOT NULL;

-- ------------------------------------------------------ manual operations

CREATE TABLE transfer (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    kind             TEXT    NOT NULL,    -- copy | move | delete | compress | extract | verify | download | upload
    source_location  INTEGER REFERENCES location (id) ON DELETE CASCADE,
    source_paths     TEXT    NOT NULL DEFAULT '[]',  -- JSON array of paths
    dest_location    INTEGER REFERENCES location (id) ON DELETE CASCADE,
    dest_path        TEXT,
    state            TEXT    NOT NULL DEFAULT 'queued', -- queued | running | paused | interrupted | done | failed | cancelled
    clash            TEXT    NOT NULL DEFAULT 'ask',    -- ask | replace | keep_both | skip
    bytes_done       INTEGER NOT NULL DEFAULT 0,
    bytes_total      INTEGER,
    files_done       INTEGER NOT NULL DEFAULT 0,
    files_total      INTEGER,
    error_code       TEXT,
    error_path       TEXT,
    created_at       INTEGER NOT NULL,
    started_at       INTEGER,
    finished_at      INTEGER
) STRICT;

CREATE INDEX transfer_state  ON transfer (state, id);
CREATE INDEX transfer_source ON transfer (source_location) WHERE source_location IS NOT NULL;
CREATE INDEX transfer_dest   ON transfer (dest_location)   WHERE dest_location IS NOT NULL;

-- ---------------------------------------------------------------------- git

CREATE TABLE repo (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    location_id   INTEGER NOT NULL UNIQUE REFERENCES location (id) ON DELETE CASCADE,
    remote_url    TEXT    NOT NULL,       -- never holds a user name or token
    account_id    INTEGER REFERENCES account (id) ON DELETE SET NULL,
    secret_ref    TEXT,                   -- a token for a host that is not a signed-in account
    branch        TEXT    NOT NULL,
    auto_sync     TEXT    NOT NULL DEFAULT 'off',  -- off | on_change | scheduled
    schedule      TEXT,                   -- JSON, in the sync trigger form
    author_name   TEXT,
    author_email  TEXT,
    commit_message TEXT,
    state         TEXT    NOT NULL DEFAULT 'ok',   -- ok | needs_attention
    last_sync_at  INTEGER,
    last_result   TEXT,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;

CREATE INDEX repo_account ON repo (account_id) WHERE account_id IS NOT NULL;

-- ------------------------------------------------------------------- server

CREATE TABLE share (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    location_id   INTEGER NOT NULL REFERENCES location (id) ON DELETE CASCADE,
    path          TEXT    NOT NULL DEFAULT '',
    is_file       INTEGER NOT NULL DEFAULT 0,
    name          TEXT    NOT NULL UNIQUE COLLATE NOCASE,   -- the name in the address
    kind          TEXT    NOT NULL DEFAULT 'listing',   -- listing | site
    access        TEXT    NOT NULL DEFAULT 'password',  -- open | password | secret_link
    secret_ref    TEXT,                   -- the password or the link token, by name
    allow_upload  INTEGER NOT NULL DEFAULT 0,
    webdav        INTEGER NOT NULL DEFAULT 0,
    hidden_files  INTEGER NOT NULL DEFAULT 0,
    is_home       INTEGER NOT NULL DEFAULT 0,
    enabled       INTEGER NOT NULL DEFAULT 1,
    expires_at    INTEGER,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;

CREATE INDEX share_location ON share (location_id);

CREATE TABLE server_log (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    at           INTEGER NOT NULL,
    remote_addr  TEXT    NOT NULL,
    share_id     INTEGER REFERENCES share (id) ON DELETE SET NULL,
    share_name   TEXT,                    -- kept as text so the line outlives the share
    method       TEXT    NOT NULL,
    path         TEXT    NOT NULL,
    status       INTEGER NOT NULL,
    bytes        INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX server_log_share ON server_log (share_id) WHERE share_id IS NOT NULL;

-- ------------------------------------------------------------------- browse

CREATE TABLE favourite (
    id           INTEGER PRIMARY KEY,
    location_id  INTEGER NOT NULL REFERENCES location (id) ON DELETE CASCADE,
    path         TEXT    NOT NULL,
    kind         TEXT    NOT NULL,        -- file | folder
    name         TEXT    NOT NULL,
    position     INTEGER NOT NULL DEFAULT 0,
    created_at   INTEGER NOT NULL,
    UNIQUE (location_id, path)
) STRICT;

CREATE TABLE recent (
    id           INTEGER PRIMARY KEY,
    location_id  INTEGER NOT NULL REFERENCES location (id) ON DELETE CASCADE,
    path         TEXT    NOT NULL,
    kind         TEXT    NOT NULL,        -- file | folder
    opened_at    INTEGER NOT NULL,
    UNIQUE (location_id, path)
) STRICT;

CREATE INDEX recent_time ON recent (kind, opened_at DESC);

CREATE TABLE folder_view (
    location_id    INTEGER NOT NULL REFERENCES location (id) ON DELETE CASCADE,
    path           TEXT    NOT NULL,
    view           TEXT,                  -- list | icons | tree | slideshow; NULL: the default
    sort_key       TEXT,                  -- name | date | size | kind
    sort_descending INTEGER,
    folders_first  INTEGER,
    icon_size      TEXT,                  -- small | medium | large
    show_hidden    INTEGER,               -- kept on the root row: one switch per location (SPEC §17.4)
    updated_at     INTEGER NOT NULL,
    PRIMARY KEY (location_id, path)
) STRICT, WITHOUT ROWID;

CREATE TABLE listing_cache (
    location_id  INTEGER NOT NULL REFERENCES location (id) ON DELETE CASCADE,
    path         TEXT    NOT NULL,
    listed_at    INTEGER NOT NULL,
    used_at      INTEGER NOT NULL,
    entry_count  INTEGER NOT NULL,
    entries      BLOB    NOT NULL,        -- encoded by the caller; this crate does not read it
    PRIMARY KEY (location_id, path)
) STRICT, WITHOUT ROWID;

CREATE INDEX listing_cache_used ON listing_cache (used_at);

CREATE TABLE thumb (
    id            INTEGER PRIMARY KEY,
    location_id   INTEGER NOT NULL REFERENCES location (id) ON DELETE CASCADE,
    path          TEXT    NOT NULL,
    version       TEXT    NOT NULL,       -- the source's version tag, or its size and modified time
    size_class    INTEGER NOT NULL,       -- 256 | 1024 (SPEC §9.6)
    file_name     TEXT    NOT NULL UNIQUE,-- in the thumbnail folder
    bytes         INTEGER NOT NULL DEFAULT 0,
    last_used_at  INTEGER NOT NULL,
    UNIQUE (location_id, path, size_class)
) STRICT;

CREATE INDEX thumb_used ON thumb (last_used_at);

CREATE TABLE change_cursor (
    location_id  INTEGER NOT NULL PRIMARY KEY REFERENCES location (id) ON DELETE CASCADE,
    cursor       TEXT    NOT NULL,
    updated_at   INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
