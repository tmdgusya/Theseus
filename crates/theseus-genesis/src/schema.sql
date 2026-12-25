-- What was said on the way to the first goal (spec/Genesis.tla), kept in the ledger file. This
-- runs on every open, so every statement is idempotent. The state is the fold of the events.
CREATE TABLE IF NOT EXISTS genesis_events (
  id    INTEGER PRIMARY KEY AUTOINCREMENT,
  event TEXT NOT NULL CHECK (json_valid(event)),
  at    TEXT NOT NULL
);

CREATE TRIGGER IF NOT EXISTS genesis_events_no_update BEFORE UPDATE ON genesis_events
BEGIN SELECT RAISE(ABORT, 'genesis_events is append-only'); END;

CREATE TRIGGER IF NOT EXISTS genesis_events_no_delete BEFORE DELETE ON genesis_events
BEGIN SELECT RAISE(ABORT, 'genesis_events is append-only'); END;
