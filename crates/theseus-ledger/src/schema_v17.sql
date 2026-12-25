-- Version 17: what work changed (spec/Changes.tla). Before a call writes a file, the ledger keeps
-- what the file held and what the call puts there. What a command changed nobody sees, so the
-- files that changed while it ran are named. A ledger from before knows neither, and says so.

-- Texts of files, each once by its hash.
CREATE TABLE texts (
  hash  TEXT PRIMARY KEY CHECK (length(hash) = 64),
  text  TEXT NOT NULL
);

CREATE TRIGGER texts_no_update BEFORE UPDATE ON texts
BEGIN SELECT RAISE(ABORT, 'texts: append-only'); END;

CREATE TRIGGER texts_no_delete BEFORE DELETE ON texts
BEGIN SELECT RAISE(ABORT, 'texts: append-only'); END;

-- One fs.write or fs.edit. `path`: as seen from the folder the work is in, or whole when the file is
-- not in there. `was` is NULL when there was no file (`new`) or when the texts are left out, and
-- `left_out` says why: it may hold secrets, it is no text, it is big, or it could not be read.
-- Nothing is kept of a file that may hold secrets, not even a hash. Whether the call came to pass
-- is the journal's word.
CREATE TABLE file_changes (
  id            INTEGER PRIMARY KEY,
  execution_id  INTEGER NOT NULL,
  seq           INTEGER NOT NULL,
  path          TEXT NOT NULL CHECK (length(path) > 0),
  new           INTEGER NOT NULL CHECK (new IN (0, 1)),
  was           TEXT REFERENCES texts (hash),
  became        TEXT REFERENCES texts (hash),
  became_hash   TEXT,
  left_out      TEXT CHECK (left_out IN ('secret', 'binary', 'big', 'unread')),
  at            TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  UNIQUE (execution_id, seq),
  FOREIGN KEY (execution_id, seq) REFERENCES journal (execution_id, seq),
  CHECK ((left_out IS NULL) = (became IS NOT NULL)),
  CHECK (left_out IS NOT NULL OR (was IS NULL) = new),
  CHECK (left_out IS NOT 'secret' OR became_hash IS NULL)
);
CREATE INDEX file_changes_by_path ON file_changes (path);

-- Changes.tla ChangeRecord: before the effect, so while the call is only intended.
CREATE TRIGGER file_changes_first BEFORE INSERT ON file_changes
WHEN NOT EXISTS (SELECT 1 FROM journal WHERE execution_id = NEW.execution_id AND seq = NEW.seq
                 AND state = 'intent')
BEGIN SELECT RAISE(ABORT, 'file_changes: recorded before the call, not after'); END;

-- Changes.tla RecordStays.
CREATE TRIGGER file_changes_stay BEFORE UPDATE ON file_changes
WHEN NOT EXISTS (SELECT 1 FROM journal WHERE execution_id = OLD.execution_id AND seq = OLD.seq
                 AND state = 'intent')
BEGIN SELECT RAISE(ABORT, 'file_changes: a finished call is not told anew'); END;

CREATE TRIGGER file_changes_no_delete BEFORE DELETE ON file_changes
BEGIN SELECT RAISE(ABORT, 'file_changes: append-only'); END;

-- One command that came back (Changes.tla CommandBack): the files of the folder that changed while
-- it ran, by whom nobody saw. `more`: how many are not named here. `cut`: the folder was too large
-- to be looked over whole.
CREATE TABLE command_looks (
  execution_id  INTEGER NOT NULL,
  seq           INTEGER NOT NULL,
  files         TEXT NOT NULL CHECK (json_type(files) = 'array'),
  more          INTEGER NOT NULL CHECK (more >= 0),
  cut           INTEGER NOT NULL CHECK (cut IN (0, 1)),
  PRIMARY KEY (execution_id, seq),
  FOREIGN KEY (execution_id, seq) REFERENCES journal (execution_id, seq)
);

CREATE TRIGGER command_looks_stay BEFORE UPDATE ON command_looks
WHEN NOT EXISTS (SELECT 1 FROM journal WHERE execution_id = OLD.execution_id AND seq = OLD.seq
                 AND state = 'intent')
BEGIN SELECT RAISE(ABORT, 'command_looks: a finished call is not told anew'); END;

CREATE TRIGGER command_looks_no_delete BEFORE DELETE ON command_looks
BEGIN SELECT RAISE(ABORT, 'command_looks: append-only'); END;
