-- Migration 3: what the app should tell the user about, kept until it has.
--
-- Additive only: one new table. Nothing that exists is touched.
--
-- The core decides what deserves a notification (SPEC §21.4) at the moment
-- it happens, which is often while the app has no screen: a run in the
-- background that stopped at a guard, a nightly sync that was given no
-- time. The app shows a notice when it next can. A row is written once for
-- each thing worth saying and handed to the app once:
--
--   * `kind`      overdue | needs_approval | conflict | run_failed |
--                 needs_sign_in | locked_vault | run_finished
--   * `subject`   what it is about, spelt so that saying it twice is the
--                 same row: `sync:3:owed:1800000000000`, `run:41`,
--                 `vault:2:day:20833`. UNIQUE with `kind` is what makes
--                 "at most once" true across restarts.
--   * `detail`    a code: the waiting reason, the guard, the error code.
--                 Never a file name (SPEC §14.4).
--   * `count`     how many: conflicts raised, files moved.
--   * `taken_at`  NULL until the app took it. Taken rows are kept for a
--                 while so that the same subject is not raised again, then
--                 removed by retention.

CREATE TABLE notice (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    kind          TEXT    NOT NULL,
    subject       TEXT    NOT NULL,
    sync_id       INTEGER REFERENCES sync (id) ON DELETE CASCADE,
    -- No reference from these three: runs are pruned, and a notice about
    -- a connection or vault that has since gone is still true of its time.
    run_id        INTEGER,
    connection_id INTEGER,
    vault_id      INTEGER,
    detail        TEXT,
    count         INTEGER NOT NULL DEFAULT 0,
    raised_at     INTEGER NOT NULL,
    taken_at      INTEGER,
    UNIQUE (kind, subject)
) STRICT;

CREATE INDEX notice_waiting ON notice (id) WHERE taken_at IS NULL;
CREATE INDEX notice_sync    ON notice (sync_id);
