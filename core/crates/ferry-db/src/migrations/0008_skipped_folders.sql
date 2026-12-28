-- Migration 8: the folders a sync skips because of a `.syncignore` file.
--
-- Additive only: one new table. Nothing that exists is touched, and the
-- exclusions made before stay as they are.
--
-- The files are what counts (SPEC §6.14); this is what the last plan of a
-- pair found, so that the list of what is not synced and the marks in
-- Browse need no store. It has one further use: a folder that is gone from
-- the side whose file skipped it is known by its row, and is not brought
-- back from the other side.
--
--   * `side`   hub | target: whose file it is.
--   * `path`   the folder, as that side spells it. `` is the side's top.
--   * `gone`   1: the folder is not on that side any more, file and all.

CREATE TABLE skipped_folder (
    pair_id INTEGER NOT NULL REFERENCES sync_pair (id) ON DELETE CASCADE,
    side    TEXT    NOT NULL,
    path    TEXT    NOT NULL,
    gone    INTEGER NOT NULL DEFAULT 0,
    since   INTEGER NOT NULL,
    PRIMARY KEY (pair_id, side, path)
) STRICT;
