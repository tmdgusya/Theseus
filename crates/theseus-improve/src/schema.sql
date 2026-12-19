-- theseus-improve version 1: self-improvement, in the ledger file beside the ledger's tables.
-- Every table is append-only. Which step may follow which lives in model.rs `check`; the schema
-- holds what must hold whatever code writes: provenance (Fantasy.tla MotivatedByReality,
-- FantasyNeverGates), auditor independence, plank versions, and append-only history
-- (SelfImprove.tla ChangesAppendOnly).

CREATE TABLE improvements (
  id           INTEGER PRIMARY KEY,
  layer        TEXT NOT NULL CHECK (layer IN ('rigging', 'hull', 'keel')),
  plank        TEXT NOT NULL CHECK (length(plank) > 0),
  title        TEXT NOT NULL CHECK (length(title) > 0),
  -- rigging: the plank's new text. hull and keel: a unified diff written on base_commit.
  change       TEXT NOT NULL,
  base_commit  TEXT,
  -- rigging: the plank version the text replaces; NULL for a new plank.
  base_version INTEGER,
  expected     TEXT NOT NULL,
  author       TEXT NOT NULL CHECK (instr(author, '/') > 1),
  at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  CHECK ((layer = 'rigging') = (base_commit IS NULL)),
  CHECK (layer = 'rigging' OR base_version IS NULL)
);

-- motivated_by: real executions. The store writes at least one with every improvement.
CREATE TABLE improvement_motives (
  improvement_id INTEGER NOT NULL REFERENCES improvements (id),
  execution_id   INTEGER NOT NULL REFERENCES executions (id),
  seq            INTEGER NOT NULL DEFAULT 0, -- 0: the execution as a whole
  PRIMARY KEY (improvement_id, execution_id, seq)
);

CREATE TRIGGER improvement_motives_are_real BEFORE INSERT ON improvement_motives
WHEN (SELECT origin FROM executions WHERE id = NEW.execution_id) IS NOT 'waking'
BEGIN SELECT RAISE(ABORT, 'improvement_motives: a motive is a waking execution'); END;

-- practice_evidence: the dream executions it was rehearsed on.
CREATE TABLE improvement_practice (
  improvement_id INTEGER NOT NULL REFERENCES improvements (id),
  execution_id   INTEGER NOT NULL REFERENCES executions (id),
  PRIMARY KEY (improvement_id, execution_id)
);

CREATE TRIGGER improvement_practice_is_dream BEFORE INSERT ON improvement_practice
WHEN (SELECT origin FROM executions WHERE id = NEW.execution_id) IS NOT 'dream'
BEGIN SELECT RAISE(ABORT, 'improvement_practice: practice evidence is a dream execution'); END;

-- Everything that happened to an improvement, in order. `body` is model.rs EventBody.
CREATE TABLE improvement_events (
  id             INTEGER PRIMARY KEY,
  improvement_id INTEGER NOT NULL REFERENCES improvements (id),
  kind           TEXT NOT NULL CHECK (kind IN ('gated', 'rejected', 'petitioned', 'approved',
                   'declined', 'applied', 'regressed', 'kept', 'rolled_back')),
  body           TEXT NOT NULL CHECK (json_valid(body) AND json_extract(body, '$.kind') = kind),
  at             TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX improvement_events_by_improvement ON improvement_events (improvement_id, id);

-- One sitting of the whole exam set (by content hash) on one plank set. Only these scalars
-- leave the gate.
CREATE TABLE exam_runs (
  id       INTEGER PRIMARY KEY,
  exam_set TEXT NOT NULL,
  planks   TEXT NOT NULL CHECK (json_valid(planks)),
  passed   INTEGER NOT NULL,
  total    INTEGER NOT NULL CHECK (0 <= passed AND passed <= total AND total > 0),
  at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

-- One item of an exam run and the gate execution that sat it. Item ids stay behind the gate.
CREATE TABLE exam_sittings (
  exam_run_id  INTEGER NOT NULL REFERENCES exam_runs (id),
  item         TEXT NOT NULL,
  execution_id INTEGER NOT NULL REFERENCES executions (id),
  passed       INTEGER NOT NULL CHECK (passed IN (0, 1)),
  PRIMARY KEY (exam_run_id, item)
);

CREATE TRIGGER exam_sittings_are_gate_runs BEFORE INSERT ON exam_sittings
WHEN (SELECT origin FROM executions WHERE id = NEW.execution_id) IS NOT 'gate'
BEGIN SELECT RAISE(ABORT, 'exam_sittings: exam items are sat by gate executions'); END;

-- Each gate an improvement went through. The exam gate cites the candidate's exam run and the
-- baseline's (the planks in force); nothing else can stand in for it. The auditor gate names a
-- model of another provider than the author.
CREATE TABLE gate_runs (
  id              INTEGER PRIMARY KEY,
  improvement_id  INTEGER NOT NULL REFERENCES improvements (id),
  gate            TEXT NOT NULL CHECK (gate IN ('canary', 'exam', 'tests', 'tlc', 'auditor')),
  pass            INTEGER NOT NULL CHECK (pass IN (0, 1)),
  exam_run_id     INTEGER REFERENCES exam_runs (id),
  baseline_run_id INTEGER REFERENCES exam_runs (id),
  auditor         TEXT,
  execution_id    INTEGER REFERENCES executions (id),
  detail          TEXT NOT NULL CHECK (json_valid(detail)),
  at              TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  CHECK ((gate = 'exam') = (exam_run_id IS NOT NULL AND baseline_run_id IS NOT NULL)),
  CHECK ((gate = 'auditor') = (auditor IS NOT NULL))
);

CREATE TRIGGER gate_runs_auditor_is_independent BEFORE INSERT ON gate_runs
WHEN NEW.gate = 'auditor' AND substr(NEW.auditor, 1, instr(NEW.auditor, '/')) =
  (SELECT substr(author, 1, instr(author, '/')) FROM improvements WHERE id = NEW.improvement_id)
BEGIN SELECT RAISE(ABORT, 'gate_runs: the auditor must be of another provider than the author'); END;

-- Plank versions. Each name counts up from 1. A rollback is a new version that puts an older
-- text back (`restores`). content NULL: the plank is retired. improvement_id NULL: a seed plank,
-- as the ship was built.
CREATE TABLE planks (
  name           TEXT NOT NULL,
  version        INTEGER NOT NULL,
  layer          TEXT NOT NULL CHECK (layer IN ('rigging', 'hull', 'keel')),
  content        TEXT,
  content_hash   TEXT,
  improvement_id INTEGER REFERENCES improvements (id),
  restores       INTEGER,
  at             TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  PRIMARY KEY (name, version),
  CHECK ((content IS NULL) = (content_hash IS NULL)),
  CHECK (restores IS NULL OR improvement_id IS NOT NULL)
);

CREATE TRIGGER planks_count_up BEFORE INSERT ON planks
WHEN NEW.version IS NOT coalesce((SELECT max(version) FROM planks WHERE name = NEW.name), 0) + 1
BEGIN SELECT RAISE(ABORT, 'planks: the versions of a plank count up from 1'); END;

-- The hull mode as the sovereign set it; the newest row is in force, and no row means
-- sovereign (SelfImprove.tla Init). `act`: 'console', or the petition that approved it.
CREATE TABLE hull_modes (
  id   INTEGER PRIMARY KEY,
  mode TEXT NOT NULL CHECK (mode IN ('sovereign', 'auto')),
  act  TEXT NOT NULL CHECK (act = 'console' OR act LIKE 'petition/%'),
  note TEXT NOT NULL,
  at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE UNIQUE INDEX hull_modes_petition_once ON hull_modes (act) WHERE act <> 'console';

-- Petitions Theseus opened to ask the sovereign for a hull mode: the only kind a mode change
-- may cite.
CREATE TABLE mode_requests (
  execution_id INTEGER PRIMARY KEY REFERENCES executions (id),
  mode         TEXT NOT NULL CHECK (mode IN ('sovereign', 'auto')),
  at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TRIGGER improvements_no_update BEFORE UPDATE ON improvements
BEGIN SELECT RAISE(ABORT, 'improvements: append-only'); END;
CREATE TRIGGER improvements_no_delete BEFORE DELETE ON improvements
BEGIN SELECT RAISE(ABORT, 'improvements: append-only'); END;
CREATE TRIGGER improvement_motives_no_update BEFORE UPDATE ON improvement_motives
BEGIN SELECT RAISE(ABORT, 'improvement_motives: append-only'); END;
CREATE TRIGGER improvement_motives_no_delete BEFORE DELETE ON improvement_motives
BEGIN SELECT RAISE(ABORT, 'improvement_motives: append-only'); END;
CREATE TRIGGER improvement_practice_no_update BEFORE UPDATE ON improvement_practice
BEGIN SELECT RAISE(ABORT, 'improvement_practice: append-only'); END;
CREATE TRIGGER improvement_practice_no_delete BEFORE DELETE ON improvement_practice
BEGIN SELECT RAISE(ABORT, 'improvement_practice: append-only'); END;
CREATE TRIGGER improvement_events_no_update BEFORE UPDATE ON improvement_events
BEGIN SELECT RAISE(ABORT, 'improvement_events: append-only'); END;
CREATE TRIGGER improvement_events_no_delete BEFORE DELETE ON improvement_events
BEGIN SELECT RAISE(ABORT, 'improvement_events: append-only'); END;
CREATE TRIGGER exam_runs_no_update BEFORE UPDATE ON exam_runs
BEGIN SELECT RAISE(ABORT, 'exam_runs: append-only'); END;
CREATE TRIGGER exam_runs_no_delete BEFORE DELETE ON exam_runs
BEGIN SELECT RAISE(ABORT, 'exam_runs: append-only'); END;
CREATE TRIGGER exam_sittings_no_update BEFORE UPDATE ON exam_sittings
BEGIN SELECT RAISE(ABORT, 'exam_sittings: append-only'); END;
CREATE TRIGGER exam_sittings_no_delete BEFORE DELETE ON exam_sittings
BEGIN SELECT RAISE(ABORT, 'exam_sittings: append-only'); END;
CREATE TRIGGER gate_runs_no_update BEFORE UPDATE ON gate_runs
BEGIN SELECT RAISE(ABORT, 'gate_runs: append-only'); END;
CREATE TRIGGER gate_runs_no_delete BEFORE DELETE ON gate_runs
BEGIN SELECT RAISE(ABORT, 'gate_runs: append-only'); END;
CREATE TRIGGER planks_no_update BEFORE UPDATE ON planks
BEGIN SELECT RAISE(ABORT, 'planks: append-only; a rollback is a new version'); END;
CREATE TRIGGER planks_no_delete BEFORE DELETE ON planks
BEGIN SELECT RAISE(ABORT, 'planks: append-only; a rollback is a new version'); END;
CREATE TRIGGER hull_modes_no_update BEFORE UPDATE ON hull_modes
BEGIN SELECT RAISE(ABORT, 'hull_modes: append-only'); END;
CREATE TRIGGER hull_modes_no_delete BEFORE DELETE ON hull_modes
BEGIN SELECT RAISE(ABORT, 'hull_modes: append-only'); END;
CREATE TRIGGER mode_requests_no_update BEFORE UPDATE ON mode_requests
BEGIN SELECT RAISE(ABORT, 'mode_requests: append-only'); END;
CREATE TRIGGER mode_requests_no_delete BEFORE DELETE ON mode_requests
BEGIN SELECT RAISE(ABORT, 'mode_requests: append-only'); END;
