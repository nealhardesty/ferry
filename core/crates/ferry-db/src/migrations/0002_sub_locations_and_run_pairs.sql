-- Migration 2: folders inside a location as sync sides, and how a run went
-- for each target.
--
-- Additive only: three columns with defaults on `location`, and one new
-- table. No table is rebuilt and no row is rewritten, so a schema-1 file
-- opens unchanged in everything it already held.

-- ------------------------------------------------- folders inside a location
--
-- A sync joins locations (ARCHITECTURE §8). A side that is a folder below a
-- location's top, or a folder inside a vault, is a location of its own whose
-- root is that folder. Such a location is made for the sync and is not a
-- place the user added, so it is marked `hidden` and the apps leave it out
-- of Browse (SPEC §6.21).
--
--   * `hidden`              1: made by Ferry for a sync; not listed as a place.
--   * `parent_location_id`  the location the folder is in.
--   * `parent_path`         the folder's path inside that location.
--
-- Removing the parent removes its hidden folders with it, and is refused
-- (the sync's own ON DELETE RESTRICT) while a sync still uses one.

ALTER TABLE location ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
ALTER TABLE location ADD COLUMN parent_location_id INTEGER REFERENCES location (id) ON DELETE CASCADE;
ALTER TABLE location ADD COLUMN parent_path TEXT;

CREATE INDEX location_parent ON location (parent_location_id);

-- ------------------------------------------------------ a run, target by target
--
-- `run` holds one result for the whole run and `sync_pair` holds each
-- target's latest. This keeps every target's result for every run, with the
-- guards that stopped it, so a history line of a sync with several targets
-- can say which place waited and which was stopped (SPEC §6.11).

CREATE TABLE run_pair (
    run_id          INTEGER NOT NULL REFERENCES run (id) ON DELETE CASCADE,
    pair_id         INTEGER NOT NULL REFERENCES sync_pair (id) ON DELETE CASCADE,
    position        INTEGER NOT NULL DEFAULT 0,   -- the order of the sync's targets in the run
    result          TEXT    NOT NULL,             -- a run result, for this pair alone
    detail          TEXT,                         -- the unmet condition, or the guards, as codes
    guards          TEXT    NOT NULL DEFAULT '[]',  -- JSON, owned by the engine: the guards that stopped it
    summary         TEXT,                         -- JSON, owned by the engine: the numbers of its plan
    done            INTEGER NOT NULL DEFAULT 0,
    failed          INTEGER NOT NULL DEFAULT 0,
    skipped         INTEGER NOT NULL DEFAULT 0,
    conflicts       INTEGER NOT NULL DEFAULT 0,
    open_conflicts  INTEGER NOT NULL DEFAULT 0,
    issues          INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (run_id, pair_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX run_pair_pair ON run_pair (pair_id);
