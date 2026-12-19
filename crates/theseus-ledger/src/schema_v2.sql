-- Version 2: the thread (tasks, runs), the loop's transcript, proposals, and captain entries.
-- Applied on top of version 1, to a fresh ledger as well as an existing one.

-- A Task is operational work. It serves a Canon concept (a Goal, or the Vision itself); `parent`
-- is the Task it was split from. A Task proposed by a script records the call that proposed it,
-- which is also the call's idempotency key.
CREATE TABLE tasks (
  id                   INTEGER PRIMARY KEY,
  title                TEXT NOT NULL CHECK (length(title) > 0),
  serves               TEXT NOT NULL CHECK (length(serves) > 0),
  status               TEXT NOT NULL CHECK (status IN ('proposed', 'active', 'done', 'partial', 'blocked', 'failed')),
  parent               INTEGER REFERENCES tasks (id),
  created_by_execution INTEGER REFERENCES executions (id),
  created_by_seq       INTEGER,
  created_at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  UNIQUE (created_by_execution, created_by_seq),
  CHECK ((created_by_execution IS NULL) = (created_by_seq IS NULL))
);

CREATE TRIGGER tasks_frozen BEFORE UPDATE ON tasks
WHEN NEW.id IS NOT OLD.id OR NEW.title IS NOT OLD.title OR NEW.serves IS NOT OLD.serves
  OR NEW.parent IS NOT OLD.parent OR NEW.created_by_execution IS NOT OLD.created_by_execution
  OR NEW.created_by_seq IS NOT OLD.created_by_seq OR NEW.created_at IS NOT OLD.created_at
BEGIN SELECT RAISE(ABORT, 'tasks: only status may change'); END;

CREATE TRIGGER tasks_no_delete BEFORE DELETE ON tasks
BEGIN SELECT RAISE(ABORT, 'tasks: append-only'); END;

-- A Run is one agent loop serving one Task. Its end is written by its transcript (see below).
CREATE TABLE runs (
  id          INTEGER PRIMARY KEY,
  task_id     INTEGER NOT NULL REFERENCES tasks (id),
  origin      TEXT NOT NULL CHECK (origin IN ('waking', 'dream', 'gate')),
  role        TEXT NOT NULL CHECK (role <> 'captain'),
  model       TEXT NOT NULL,
  plank_set   TEXT NOT NULL CHECK (json_valid(plank_set)),
  world       TEXT,
  status      TEXT NOT NULL CHECK (status IN ('running', 'ended')),
  stop        TEXT CHECK (stop IS NULL OR json_valid(stop)),
  started_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  ended_at    TEXT,
  CHECK ((status = 'ended') = (stop IS NOT NULL))
);

CREATE TRIGGER runs_frozen BEFORE UPDATE ON runs
WHEN NEW.id IS NOT OLD.id OR NEW.task_id IS NOT OLD.task_id OR NEW.origin IS NOT OLD.origin
  OR NEW.role IS NOT OLD.role OR NEW.model IS NOT OLD.model OR NEW.plank_set IS NOT OLD.plank_set
  OR NEW.world IS NOT OLD.world OR NEW.started_at IS NOT OLD.started_at
BEGIN SELECT RAISE(ABORT, 'runs: only status, stop and ended_at may change'); END;

CREATE TRIGGER runs_final BEFORE UPDATE ON runs
WHEN OLD.status = 'ended'
BEGIN SELECT RAISE(ABORT, 'runs: an ended run is final'); END;

CREATE TRIGGER runs_no_delete BEFORE DELETE ON runs
BEGIN SELECT RAISE(ABORT, 'runs: append-only'); END;

-- Which execution answers which `run` tool call. Inserted with the execution, in one transaction,
-- so a call never has two executions.
CREATE TABLE run_calls (
  run_id       INTEGER NOT NULL REFERENCES runs (id),
  call_id      TEXT NOT NULL,
  execution_id INTEGER NOT NULL UNIQUE REFERENCES executions (id),
  PRIMARY KEY (run_id, call_id)
);

CREATE TRIGGER run_calls_no_update BEFORE UPDATE ON run_calls
BEGIN SELECT RAISE(ABORT, 'run_calls: append-only'); END;

CREATE TRIGGER run_calls_no_delete BEFORE DELETE ON run_calls
BEGIN SELECT RAISE(ABORT, 'run_calls: append-only'); END;

-- A run's transcript: an append-only chain of entries, each pointing at the one before it.
-- An `end` entry closes the run; nothing may follow it, and it ends the run row in the same
-- transaction.
CREATE TABLE session_entries (
  id      INTEGER PRIMARY KEY,
  run_id  INTEGER NOT NULL REFERENCES runs (id),
  parent  INTEGER REFERENCES session_entries (id),
  kind    TEXT NOT NULL CHECK (kind IN ('message', 'end')),
  body    TEXT NOT NULL CHECK (json_valid(body)),
  at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX session_by_run ON session_entries (run_id, id);

CREATE TRIGGER session_after_end BEFORE INSERT ON session_entries
WHEN EXISTS (SELECT 1 FROM session_entries WHERE run_id = NEW.run_id AND kind = 'end')
BEGIN SELECT RAISE(ABORT, 'session_entries: the run has ended'); END;

CREATE TRIGGER session_parent_is_last BEFORE INSERT ON session_entries
WHEN NEW.parent IS NOT (SELECT max(id) FROM session_entries WHERE run_id = NEW.run_id)
BEGIN SELECT RAISE(ABORT, 'session_entries: an entry follows the last entry of its run'); END;

CREATE TRIGGER session_end_ends_run AFTER INSERT ON session_entries
WHEN NEW.kind = 'end'
BEGIN
  UPDATE runs SET status = 'ended', stop = NEW.body, ended_at = NEW.at WHERE id = NEW.run_id;
END;

CREATE TRIGGER session_no_update BEFORE UPDATE ON session_entries
BEGIN SELECT RAISE(ABORT, 'session_entries: append-only'); END;

CREATE TRIGGER session_no_delete BEFORE DELETE ON session_entries
BEGIN SELECT RAISE(ABORT, 'session_entries: append-only'); END;

-- Canon change proposals made by scripts. The Canon is written only by Inscribe; until then a
-- proposal waits here. (execution_id, seq) is the proposing call and its idempotency key.
CREATE TABLE proposals (
  id           INTEGER PRIMARY KEY,
  execution_id INTEGER NOT NULL REFERENCES executions (id),
  seq          INTEGER NOT NULL,
  target       TEXT NOT NULL,
  change       TEXT NOT NULL CHECK (json_valid(change)),
  rationale    TEXT NOT NULL,
  sovereign    INTEGER NOT NULL CHECK (sovereign IN (0, 1)),
  at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  UNIQUE (execution_id, seq)
);

CREATE TRIGGER proposals_no_update BEFORE UPDATE ON proposals
BEGIN SELECT RAISE(ABORT, 'proposals: append-only'); END;

CREATE TRIGGER proposals_no_delete BEFORE DELETE ON proposals
BEGIN SELECT RAISE(ABORT, 'proposals: append-only'); END;

-- The logbook gains captain entries. A crew entry is written by a host call (execution_id, seq)
-- and is signed by the execution's role, which can never be 'captain'. A captain entry is written
-- by the engine when the sovereign answers, has no call, and cites only answered petitions
-- (Logbook.tla CaptainNotForged). `template` keeps the text as written when the engine filled
-- `{ref.field}` placeholders in it.
ALTER TABLE logbook RENAME TO logbook_v1;

CREATE TABLE logbook (
  id           INTEGER PRIMARY KEY,
  at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  watch        TEXT NOT NULL CHECK (watch IN ('day', 'night')),
  kind         TEXT NOT NULL,
  text         TEXT NOT NULL CHECK (length(text) > 0),
  template     TEXT,
  cites        TEXT NOT NULL CHECK (json_valid(cites) AND json_array_length(cites) > 0),
  signer       TEXT NOT NULL,
  dream        INTEGER NOT NULL CHECK (dream IN (0, 1)),
  corrects     INTEGER REFERENCES logbook (id),
  execution_id INTEGER REFERENCES executions (id),
  seq          INTEGER,
  UNIQUE (execution_id, seq),
  CHECK ((execution_id IS NULL) = (seq IS NULL)),
  CHECK ((signer = 'captain') = (execution_id IS NULL))
);

INSERT INTO logbook (id, at, watch, kind, text, cites, signer, dream, corrects, execution_id, seq)
SELECT id, at, watch, kind, text, cites, signer, dream, corrects, execution_id, seq FROM logbook_v1;

DROP TABLE logbook_v1;

CREATE TRIGGER logbook_no_update BEFORE UPDATE ON logbook
BEGIN SELECT RAISE(ABORT, 'logbook: entries are never changed; append a correction'); END;

CREATE TRIGGER logbook_no_delete BEFORE DELETE ON logbook
BEGIN SELECT RAISE(ABORT, 'logbook: entries are never deleted; append a correction'); END;

CREATE TRIGGER logbook_captain_cites_answers BEFORE INSERT ON logbook
WHEN NEW.signer = 'captain' AND EXISTS (
  SELECT 1 FROM json_each(NEW.cites) c
  WHERE NOT EXISTS (SELECT 1 FROM petitions p WHERE c.value = 'petition/' || p.id AND p.answer IS NOT NULL)
)
BEGIN SELECT RAISE(ABORT, 'logbook: a captain entry cites only answered petitions'); END;
