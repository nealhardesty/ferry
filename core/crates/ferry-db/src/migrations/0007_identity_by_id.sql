-- SPEC §6.19: a side of a sync is recognised by the stable ID of its top
-- folder, which the next run reads and remembers. What was remembered
-- before is dropped; the snapshots stay as they are.
UPDATE sync_pair SET hub_marker = NULL, target_marker = NULL;
UPDATE location SET marker_kind = NULL, marker = NULL;
