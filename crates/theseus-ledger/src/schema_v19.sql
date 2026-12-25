-- Version 19: a file a command deleted leaves nothing to see in the folder, so the names in it are
-- taken before the command runs as well (spec/Changes.tla CommandRun). `gone`: those that were
-- there before and not after. NULL: a look from before deletions were noticed.
ALTER TABLE command_looks ADD COLUMN gone TEXT CHECK (gone IS NULL OR json_type(gone) = 'array');
