-- Version 4: spend and budgets.

-- Every model request that went out, written by whoever made it: the agent loop for a run's
-- turn, the caller of a host call for that call (a dream's `model.ask`). The ledger stamps where
-- the money went, `origin` and `role` (and for a call, the run whose tool call its execution
-- answers), from the run or the execution; the writer cannot choose them. `cost` is USD, NULL
-- when the model has no price.
CREATE TABLE spend (
  id           INTEGER PRIMARY KEY,
  at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  run_id       INTEGER REFERENCES runs (id),
  turn         INTEGER CHECK (turn IS NULL OR turn >= 1),
  execution_id INTEGER REFERENCES executions (id),
  seq          INTEGER CHECK (seq IS NULL OR seq >= 1),
  origin       TEXT NOT NULL CHECK (origin IN ('waking', 'dream', 'gate')),
  role         TEXT NOT NULL,
  model        TEXT NOT NULL CHECK (length(model) > 0),
  input        INTEGER NOT NULL CHECK (input >= 0),
  output       INTEGER NOT NULL CHECK (output >= 0),
  cache_read   INTEGER NOT NULL CHECK (cache_read >= 0),
  cache_write  INTEGER NOT NULL CHECK (cache_write >= 0),
  cost         REAL CHECK (cost IS NULL OR cost >= 0),
  -- A request is a run's turn or an execution's call, never both and never neither.
  CHECK ((turn IS NULL) <> (execution_id IS NULL)),
  CHECK (turn IS NULL OR run_id IS NOT NULL),
  CHECK ((execution_id IS NULL) = (seq IS NULL))
);
CREATE INDEX spend_by_at ON spend (at);
CREATE INDEX spend_by_run ON spend (run_id);

CREATE TRIGGER spend_no_update BEFORE UPDATE ON spend
BEGIN SELECT RAISE(ABORT, 'spend: append-only'); END;

CREATE TRIGGER spend_no_delete BEFORE DELETE ON spend
BEGIN SELECT RAISE(ABORT, 'spend: append-only'); END;

-- The budgets: every change is a row and the newest is in force, so a stop for budget can say
-- which limit it hit, set when, from where. `limits` is the JSON of `Budgets`.
CREATE TABLE budgets (
  id      INTEGER PRIMARY KEY,
  at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  limits  TEXT NOT NULL CHECK (json_valid(limits)),
  source  TEXT NOT NULL CHECK (length(source) > 0)
);

CREATE TRIGGER budgets_no_update BEFORE UPDATE ON budgets
BEGIN SELECT RAISE(ABORT, 'budgets: append-only; set new ones'); END;

CREATE TRIGGER budgets_no_delete BEFORE DELETE ON budgets
BEGIN SELECT RAISE(ABORT, 'budgets: append-only; set new ones'); END;
