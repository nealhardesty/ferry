-- Migration 11: reading on (SPEC §22.10): what Continue Reading, the time
-- that is left, and the paper need.
--
-- Additive only: columns with defaults on `reading_place`, and one setting
-- that begins as another says.
--
--   * `pages`       how many the document has; 0 for a place kept before
--                   this step, until it is read again.
--   * `last_seen`   the last page that was on screen with `page`, counted
--                   from 0: the document is finished when it is its last.
--   * `as_text`     its words are shown instead of its pages.
--   * `listed`      0 once the person took it out of Continue Reading, until
--                   it is read again.
--   * `pace_ms`,    the time spent on `pace_pages` pages, for a guess at what
--     `pace_pages`  is left. The older half is forgotten again and again: it
--                   is a pace, not a record of anyone's reading.

ALTER TABLE reading_place ADD COLUMN pages INTEGER NOT NULL DEFAULT 0;
ALTER TABLE reading_place ADD COLUMN last_seen INTEGER NOT NULL DEFAULT 0;
ALTER TABLE reading_place ADD COLUMN as_text INTEGER NOT NULL DEFAULT 0;
ALTER TABLE reading_place ADD COLUMN listed INTEGER NOT NULL DEFAULT 1;
ALTER TABLE reading_place ADD COLUMN pace_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE reading_place ADD COLUMN pace_pages INTEGER NOT NULL DEFAULT 0;

-- Dark pages are black paper. The old switch stays for the app that still
-- has it (Android).
INSERT OR IGNORE INTO setting (key, value, updated_at)
    SELECT 'reading.paper', '"black"', updated_at FROM setting
    WHERE key = 'reading.dark_pages' AND value = 'true';
