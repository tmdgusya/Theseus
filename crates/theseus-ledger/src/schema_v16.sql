-- Version 16: rules the user keeps.
--
-- What of a message was pasted into the box and not typed. A long piece, or one with line breaks, is
-- likely somebody else's text: it counts as read, and nobody may quote it as the user's own words
-- (brief.rs, `is_own`). A message from before, or one said on the command line, has none.
CREATE TABLE pasted (
  id      INTEGER PRIMARY KEY,
  message INTEGER NOT NULL REFERENCES talk (id),
  words   TEXT NOT NULL CHECK (length(words) > 0)
);
CREATE INDEX pasted_by_message ON pasted (message);

CREATE TRIGGER pasted_no_update BEFORE UPDATE ON pasted
BEGIN SELECT RAISE(ABORT, 'pasted: append-only'); END;

CREATE TRIGGER pasted_no_delete BEFORE DELETE ON pasted
BEGIN SELECT RAISE(ABORT, 'pasted: append-only'); END;

-- What a run was held to when it was told its work: the commit the World stood at, and each rule in
-- force with the message that taught it, so that the reason for what the run did can name them.
CREATE TABLE run_worlds (
  run_id    INTEGER PRIMARY KEY REFERENCES runs (id),
  commit_id TEXT,
  rules     TEXT NOT NULL CHECK (json_valid(rules))
);

CREATE TRIGGER run_worlds_no_update BEFORE UPDATE ON run_worlds
BEGIN SELECT RAISE(ABORT, 'run_worlds: append-only'); END;

CREATE TRIGGER run_worlds_no_delete BEFORE DELETE ON run_worlds
BEGIN SELECT RAISE(ABORT, 'run_worlds: append-only'); END;
