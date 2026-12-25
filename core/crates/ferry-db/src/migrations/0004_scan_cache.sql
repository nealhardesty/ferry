-- Migration 4: the last listing of a location that has a change feed.
--
-- Additive only: two new tables. Nothing that exists is touched.
--
-- A store with a change feed (Google Drive) can say what changed since a
-- cursor, which is far cheaper than listing every folder again. That is
-- only useful with something to apply the changes to: the listing as it
-- was at the cursor. These tables hold it (SPEC §6.23).
--
--   * `scan_entry` one row for each file and folder of the location, as
--     the store listed it: the entry as JSON, and its stable ID beside it
--     so that a change that names only an ID can be found.
--   * `scan_state` the cursor the listing is current to, when the location
--     was last listed in full, and how many times the feed has been used
--     since. The listing and the cursor change in one transaction.
--
-- Only remote locations are kept here. The inside of a vault never is: no
-- name from a vault is written outside its sync's snapshot (SPEC §10.5).
-- Both tables go with their location.

CREATE TABLE scan_entry (
    location_id INTEGER NOT NULL REFERENCES location(id) ON DELETE CASCADE,
    path        TEXT NOT NULL,
    store_id    TEXT,
    entry       TEXT NOT NULL,
    PRIMARY KEY (location_id, path)
) STRICT, WITHOUT ROWID;

CREATE INDEX scan_entry_store_id ON scan_entry (location_id, store_id) WHERE store_id IS NOT NULL;

CREATE TABLE scan_state (
    location_id INTEGER NOT NULL PRIMARY KEY REFERENCES location(id) ON DELETE CASCADE,
    cursor      TEXT NOT NULL,
    full_at     INTEGER NOT NULL,
    feed_scans  INTEGER NOT NULL DEFAULT 0
) STRICT, WITHOUT ROWID;
