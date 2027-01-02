-- A configuration that is brought back from a backup (SPEC §13).

-- A device folder that came from a backup and was not picked on this device
-- yet: where it was, for the person who picks it. Its root_path is one that
-- cannot exist (`unpicked_root`) and nothing opens it. NULL once it is
-- picked, and for every other location.
ALTER TABLE location ADD COLUMN waits_for TEXT;

-- What a device folder that came from a backup is recognized by when the
-- same backup, or a later one, is used again: who made it, and its number
-- there. NULL for a folder that was added here.
ALTER TABLE location ADD COLUMN origin TEXT;
