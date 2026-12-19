-- Append-only is enforced here, by triggers, not by caller discipline.

CREATE TABLE executions (
  id          INTEGER PRIMARY KEY,
  run_id      TEXT,
  code        TEXT NOT NULL,
  code_hash   TEXT NOT NULL,
  status      TEXT NOT NULL CHECK (status IN ('running', 'parked', 'done', 'failed', 'diverged')),
  origin      TEXT NOT NULL CHECK (origin IN ('waking', 'dream', 'gate')),
  plank_set   TEXT NOT NULL CHECK (json_valid(plank_set)),
  role        TEXT NOT NULL CHECK (role <> 'captain'),
  model       TEXT,
  started_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  ended_at    TEXT,
  outcome     TEXT CHECK (outcome IS NULL OR json_valid(outcome))
);

CREATE TRIGGER executions_frozen BEFORE UPDATE ON executions
WHEN NEW.id IS NOT OLD.id OR NEW.run_id IS NOT OLD.run_id OR NEW.code IS NOT OLD.code
  OR NEW.code_hash IS NOT OLD.code_hash OR NEW.origin IS NOT OLD.origin
  OR NEW.plank_set IS NOT OLD.plank_set OR NEW.role IS NOT OLD.role
  OR NEW.model IS NOT OLD.model OR NEW.started_at IS NOT OLD.started_at
BEGIN SELECT RAISE(ABORT, 'executions: only status, ended_at and outcome may change'); END;

CREATE TRIGGER executions_final BEFORE UPDATE ON executions
WHEN OLD.status IN ('done', 'failed', 'diverged')
BEGIN SELECT RAISE(ABORT, 'executions: a finished execution is final'); END;

CREATE TRIGGER executions_no_delete BEFORE DELETE ON executions
BEGIN SELECT RAISE(ABORT, 'executions: append-only'); END;

CREATE TABLE journal (
  execution_id INTEGER NOT NULL REFERENCES executions (id),
  seq          INTEGER NOT NULL CHECK (seq >= 1),
  fn           TEXT NOT NULL,
  args_hash    TEXT NOT NULL,
  grade        TEXT NOT NULL CHECK (grade IN ('pure', 'safe', 'once', 'park')),
  state        TEXT NOT NULL CHECK (state IN ('intent', 'done')),
  result       TEXT CHECK (result IS NULL OR json_valid(result)),
  at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  PRIMARY KEY (execution_id, seq),
  CHECK ((state = 'done') = (result IS NOT NULL))
);

CREATE TRIGGER journal_done_is_final BEFORE UPDATE ON journal
WHEN OLD.state = 'done'
BEGIN SELECT RAISE(ABORT, 'journal: a done entry is immutable'); END;

CREATE TRIGGER journal_intent_only_completes BEFORE UPDATE ON journal
WHEN NEW.execution_id IS NOT OLD.execution_id OR NEW.seq IS NOT OLD.seq OR NEW.fn IS NOT OLD.fn
  OR NEW.args_hash IS NOT OLD.args_hash OR NEW.grade IS NOT OLD.grade OR NEW.at IS NOT OLD.at
  OR NEW.state <> 'done'
BEGIN SELECT RAISE(ABORT, 'journal: an intent may only become done'); END;

CREATE TRIGGER journal_no_delete BEFORE DELETE ON journal
BEGIN SELECT RAISE(ABORT, 'journal: append-only'); END;

CREATE TABLE petitions (
  id           INTEGER PRIMARY KEY,
  execution_id INTEGER NOT NULL REFERENCES executions (id),
  seq          INTEGER NOT NULL,
  question     TEXT NOT NULL,
  answer       TEXT,
  answered_at  TEXT,
  UNIQUE (execution_id, seq),
  CHECK ((answer IS NULL) = (answered_at IS NULL))
);

CREATE TRIGGER petitions_answered_once BEFORE UPDATE ON petitions
WHEN OLD.answer IS NOT NULL OR NEW.id IS NOT OLD.id OR NEW.execution_id IS NOT OLD.execution_id
  OR NEW.seq IS NOT OLD.seq OR NEW.question IS NOT OLD.question
BEGIN SELECT RAISE(ABORT, 'petitions: only an unanswered petition may be answered, once'); END;

CREATE TRIGGER petitions_no_delete BEFORE DELETE ON petitions
BEGIN SELECT RAISE(ABORT, 'petitions: append-only'); END;

-- Every memo.set is a row; memo.get reads the newest row for the key.
-- (execution_id, seq) is the idempotency key of the safe call that wrote it.
CREATE TABLE memo (
  key          TEXT NOT NULL,
  value        TEXT NOT NULL CHECK (json_valid(value)),
  execution_id INTEGER NOT NULL REFERENCES executions (id),
  seq          INTEGER NOT NULL,
  at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  PRIMARY KEY (execution_id, seq)
);
CREATE INDEX memo_by_key ON memo (key);

CREATE TRIGGER memo_no_update BEFORE UPDATE ON memo
BEGIN SELECT RAISE(ABORT, 'memo: append-only'); END;

CREATE TRIGGER memo_no_delete BEFORE DELETE ON memo
BEGIN SELECT RAISE(ABORT, 'memo: append-only'); END;

CREATE TABLE logbook (
  id           INTEGER PRIMARY KEY,
  at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  watch        TEXT NOT NULL CHECK (watch IN ('day', 'night')),
  kind         TEXT NOT NULL,
  text         TEXT NOT NULL CHECK (length(text) > 0),
  cites        TEXT NOT NULL CHECK (json_valid(cites) AND json_array_length(cites) > 0),
  signer       TEXT NOT NULL,
  dream        INTEGER NOT NULL CHECK (dream IN (0, 1)),
  corrects     INTEGER REFERENCES logbook (id),
  execution_id INTEGER NOT NULL REFERENCES executions (id),
  seq          INTEGER NOT NULL,
  UNIQUE (execution_id, seq)
);

CREATE TRIGGER logbook_no_update BEFORE UPDATE ON logbook
BEGIN SELECT RAISE(ABORT, 'logbook: entries are never changed; append a correction'); END;

CREATE TRIGGER logbook_no_delete BEFORE DELETE ON logbook
BEGIN SELECT RAISE(ABORT, 'logbook: entries are never deleted; append a correction'); END;
