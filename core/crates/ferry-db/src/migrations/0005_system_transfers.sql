-- Migration 5: files handed to the system to transfer (ARCHITECTURE §9.4).
--
-- Additive only: one new table. Nothing that exists is touched.
--
-- On iOS a file can be handed to the system, which moves it while Ferry is
-- suspended and tells Ferry when it is done. A row is the core's record
-- that one file of one sync is in the system's hands, and of how that
-- ended:
--
--   prepared  -> handed  -> done        the file arrived and was verified;
--                                       its snapshot row was written in the
--                                       same transaction as this state
--                        -> failed      it did not arrive, or what arrived
--                                       could not be verified
--             -> withdrawn              a run of the sync was about to
--                                       start, or the user cancelled
--
-- A row never leaves an ended state, which is what makes "the system
-- reported it twice" harmless. One file has at most one row that has not
-- ended.
--
-- **What is not here:** the request itself. An address or a header of a
-- system transfer is a permission (a signature, a session, a token), and
-- goes from the store to the system through memory only. Nor is any name
-- from inside a vault: such a file is never handed over.

CREATE TABLE system_transfer (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    sync_id         INTEGER NOT NULL REFERENCES sync (id) ON DELETE CASCADE,
    pair_id         INTEGER NOT NULL REFERENCES sync_pair (id) ON DELETE CASCADE,
    snapshot_key    TEXT    NOT NULL,   -- the path as the snapshot keys it
    source_path     TEXT    NOT NULL,
    dest_path       TEXT    NOT NULL,
    to_side         TEXT    NOT NULL,   -- hub | target: the side written to
    size            INTEGER NOT NULL,
    source_modified INTEGER,            -- the source as planned: what must
    source_version  TEXT,               -- still be true when it is verified
    state           TEXT    NOT NULL DEFAULT 'prepared',
    bytes_done      INTEGER NOT NULL DEFAULT 0,
    error_code      TEXT,
    good_until      INTEGER NOT NULL,   -- when the request stops working
    created_at      INTEGER NOT NULL,
    finished_at     INTEGER
) STRICT;

CREATE INDEX system_transfer_sync  ON system_transfer (sync_id, id);
CREATE INDEX system_transfer_pair  ON system_transfer (pair_id);
CREATE INDEX system_transfer_state ON system_transfer (state, id);
CREATE UNIQUE INDEX system_transfer_live ON system_transfer (pair_id, snapshot_key)
    WHERE state IN ('prepared', 'handed');
