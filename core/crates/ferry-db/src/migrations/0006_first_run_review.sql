-- Migration 6: a first run asks only when it is risky (SPEC §6.10, D-19).
--
-- One new column, and one flag lowered on syncs that have never run.
--
-- Until now every first run stopped and waited for approval, and a new
-- sync was made with `needs_preview = 1` besides. From here on a first
-- run that only copies what a side lacks goes ahead, and a sync that
-- wants the old behaviour says so in `review_first_run`.
--
-- `needs_preview` keeps its other meaning: the mode or the targets of a
-- sync that has run were changed, or the sync was reset (SPEC §6.18). A
-- sync made by an earlier build and never run still carries the 1 it was
-- born with, and would ask once more for no reason. Such a sync is one
-- with no trusted snapshot on any pair and no run that ever finished; a
-- sync that was reset after running has such a run, and keeps its flag.

ALTER TABLE sync ADD COLUMN review_first_run INTEGER NOT NULL DEFAULT 0;  -- 1: every first run shows its plan and waits

UPDATE sync SET needs_preview = 0
 WHERE needs_preview = 1
   AND NOT EXISTS (SELECT 1 FROM sync_pair
                    WHERE sync_pair.sync_id = sync.id AND sync_pair.snapshot_since IS NOT NULL)
   AND NOT EXISTS (SELECT 1 FROM run
                    WHERE run.sync_id = sync.id AND run.result IN ('done', 'done_with_issues'));
