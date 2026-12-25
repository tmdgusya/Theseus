-- Version 12: pictures that go with a message (spec/Pictures.tla). A picture leaves the machine, so
-- the ledger keeps the very bytes, once by their hash, and what became of them. A ledger from
-- before has no pictures, and nothing in it changes.

-- The bytes that are sent: not the file they came from, whose metadata stays where it is.
CREATE TABLE images (
  hash        TEXT PRIMARY KEY CHECK (length(hash) = 64),
  media_type  TEXT NOT NULL CHECK (media_type IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp')),
  width       INTEGER NOT NULL CHECK (width > 0),
  height      INTEGER NOT NULL CHECK (height > 0),
  bytes       BLOB NOT NULL CHECK (length(bytes) > 0),
  at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TRIGGER images_no_update BEFORE UPDATE ON images
BEGIN SELECT RAISE(ABORT, 'images: append-only'); END;

CREATE TRIGGER images_no_delete BEFORE DELETE ON images
BEGIN SELECT RAISE(ABORT, 'images: append-only'); END;

-- Which picture went with which message. `number` and `name` are what its tag in the message says.
-- `path`: the file it was read from, NULL for one from the clipboard. `original`: what was read, as
-- JSON: its hash, media type, size in bytes, width and height.
CREATE TABLE attachments (
  id        INTEGER PRIMARY KEY,
  message   INTEGER NOT NULL REFERENCES talk (id),
  number    INTEGER NOT NULL CHECK (number >= 1),
  name      TEXT NOT NULL CHECK (length(name) > 0),
  image     TEXT NOT NULL REFERENCES images (hash),
  path      TEXT,
  original  TEXT NOT NULL CHECK (json_valid(original)),
  UNIQUE (message, number)
);

CREATE TRIGGER attachments_no_update BEFORE UPDATE ON attachments
BEGIN SELECT RAISE(ABORT, 'attachments: append-only'); END;

CREATE TRIGGER attachments_no_delete BEFORE DELETE ON attachments
BEGIN SELECT RAISE(ABORT, 'attachments: append-only'); END;

-- Pictures.tla Say: they are there before the message is taken up, and none joins it later.
CREATE TRIGGER attachments_with_the_message BEFORE INSERT ON attachments
WHEN NOT EXISTS (SELECT 1 FROM talk WHERE id = NEW.message AND kind = 'said')
  OR EXISTS (SELECT 1 FROM talk WHERE id > NEW.message)
  OR EXISTS (SELECT 1 FROM replies WHERE message = NEW.message)
BEGIN SELECT RAISE(ABORT, 'attachments: a picture is said together with its message'); END;

-- The model the sovereign picked for one message, in place of the role's (Pictures.tla SayToAnother).
CREATE TABLE message_models (
  message  INTEGER PRIMARY KEY REFERENCES talk (id),
  model    TEXT NOT NULL CHECK (length(model) > 0)
);

CREATE TRIGGER message_models_no_update BEFORE UPDATE ON message_models
BEGIN SELECT RAISE(ABORT, 'message_models: append-only'); END;

CREATE TRIGGER message_models_no_delete BEFORE DELETE ON message_models
BEGIN SELECT RAISE(ABORT, 'message_models: append-only'); END;

-- The message a run answers, itself or as a retry of the run that first took it up.
CREATE VIEW run_messages (run_id, message) AS
  WITH RECURSIVE line (run_id, message) AS (
    SELECT run_id, message FROM replies
    UNION SELECT r.id, l.message FROM runs r JOIN line l ON r.retry_of = l.run_id)
  SELECT run_id, message FROM line;

-- What each run was going to show its model, written before its first request: every picture it
-- carries, and every one it leaves out, with why. The run says which model that was, and when.
CREATE TABLE image_sends (
  run_id      INTEGER NOT NULL REFERENCES runs (id),
  attachment  INTEGER NOT NULL REFERENCES attachments (id),
  left_out    TEXT CHECK (left_out IS NULL OR length(left_out) > 0),
  at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  PRIMARY KEY (run_id, attachment)
);

CREATE TRIGGER image_sends_no_update BEFORE UPDATE ON image_sends
BEGIN SELECT RAISE(ABORT, 'image_sends: append-only'); END;

CREATE TRIGGER image_sends_no_delete BEFORE DELETE ON image_sends
BEGIN SELECT RAISE(ABORT, 'image_sends: append-only'); END;

-- Pictures.tla CarriedByItsMessage.
CREATE TRIGGER image_sends_own BEFORE INSERT ON image_sends
WHEN NEW.left_out IS NOT NULL AND EXISTS (
  SELECT 1 FROM run_messages m JOIN attachments a ON a.message = m.message
  WHERE m.run_id = NEW.run_id AND a.id = NEW.attachment)
BEGIN SELECT RAISE(ABORT, 'image_sends: a message is not answered without its own pictures'); END;
