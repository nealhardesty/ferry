-- Migration 10: where a document was left, and its bookmarks (SPEC §22.10).
--
-- Additive only: two new tables. Nothing that exists is touched.
--
-- A document is known by its location and path. Neither table ever holds a
-- row for a location that is the inside of a vault (SPEC §10.5): the call
-- that writes checks it in the same transaction.
--
--   * `page`           counted from 0.
--   * `layout`         continuous | single | double | double_title
--   * `used_at`        when it was last read: the oldest go first.
--
-- Bookmarks are a table of their own because a person made them: they do
-- not go when the place is forgotten for its age.

CREATE TABLE reading_place (
    id            INTEGER PRIMARY KEY,
    location_id   INTEGER NOT NULL REFERENCES location (id) ON DELETE CASCADE,
    path          TEXT    NOT NULL,
    layout        TEXT    NOT NULL,
    page          INTEGER NOT NULL,
    right_to_left INTEGER NOT NULL DEFAULT 0,
    trim_margins  INTEGER NOT NULL DEFAULT 0,
    used_at       INTEGER NOT NULL,
    UNIQUE (location_id, path)
) STRICT;

CREATE INDEX reading_place_used ON reading_place (used_at);

CREATE TABLE reading_bookmark (
    id          INTEGER PRIMARY KEY,
    location_id INTEGER NOT NULL REFERENCES location (id) ON DELETE CASCADE,
    path        TEXT    NOT NULL,
    page        INTEGER NOT NULL,
    created_at  INTEGER NOT NULL,
    UNIQUE (location_id, path, page)
) STRICT;
