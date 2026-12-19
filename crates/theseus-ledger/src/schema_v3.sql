-- Version 3: the crew. A Task may name the role it wants and the Tasks it waits for. A Run may
-- retry another on the next model of its chain, continuing that run's transcript on a new branch.
-- The dispatcher records every decision it makes about a Task.

-- The crew role the Task asks for; NULL: the dispatcher's rule picks one.
ALTER TABLE tasks ADD COLUMN role TEXT CHECK (role IS NULL OR length(role) > 0);

DROP TRIGGER tasks_frozen;
CREATE TRIGGER tasks_frozen BEFORE UPDATE ON tasks
WHEN NEW.id IS NOT OLD.id OR NEW.title IS NOT OLD.title OR NEW.serves IS NOT OLD.serves
  OR NEW.parent IS NOT OLD.parent OR NEW.created_by_execution IS NOT OLD.created_by_execution
  OR NEW.created_by_seq IS NOT OLD.created_by_seq OR NEW.created_at IS NOT OLD.created_at
  OR NEW.role IS NOT OLD.role
BEGIN SELECT RAISE(ABORT, 'tasks: only status may change'); END;

-- A Task is dispatched only once every Task it waits for is done. Written with the Task, and only
-- an older Task can be named, so the graph has no cycles.
CREATE TABLE task_deps (
  task_id INTEGER NOT NULL REFERENCES tasks (id),
  after   INTEGER NOT NULL REFERENCES tasks (id),
  PRIMARY KEY (task_id, after),
  CHECK (after < task_id)
);

CREATE TRIGGER task_deps_no_update BEFORE UPDATE ON task_deps
BEGIN SELECT RAISE(ABORT, 'task_deps: append-only'); END;

CREATE TRIGGER task_deps_no_delete BEFORE DELETE ON task_deps
BEGIN SELECT RAISE(ABORT, 'task_deps: append-only'); END;

-- `chain`: the models this run's attempts may use, in order; the run is attempt n of it, n being
-- one plus the length of its `retry_of` line. `retry_of`: the run whose provider failure this one
-- retries. `branch_from`: the entry of that run's transcript this run's transcript continues from.
ALTER TABLE runs ADD COLUMN chain TEXT CHECK (chain IS NULL OR json_valid(chain));
ALTER TABLE runs ADD COLUMN retry_of INTEGER REFERENCES runs (id);
ALTER TABLE runs ADD COLUMN branch_from INTEGER REFERENCES session_entries (id);

DROP TRIGGER runs_frozen;
CREATE TRIGGER runs_frozen BEFORE UPDATE ON runs
WHEN NEW.id IS NOT OLD.id OR NEW.task_id IS NOT OLD.task_id OR NEW.origin IS NOT OLD.origin
  OR NEW.role IS NOT OLD.role OR NEW.model IS NOT OLD.model OR NEW.plank_set IS NOT OLD.plank_set
  OR NEW.world IS NOT OLD.world OR NEW.started_at IS NOT OLD.started_at
  OR NEW.chain IS NOT OLD.chain OR NEW.retry_of IS NOT OLD.retry_of
  OR NEW.branch_from IS NOT OLD.branch_from
BEGIN SELECT RAISE(ABORT, 'runs: only status, stop and ended_at may change'); END;

-- A run's first entry follows the branch point of the run it retries (or nothing); every later
-- entry follows the run's last. A transcript is the chain of parents from a run's last entry.
DROP TRIGGER session_parent_is_last;
CREATE TRIGGER session_parent_is_last BEFORE INSERT ON session_entries
WHEN NEW.parent IS NOT coalesce(
  (SELECT max(id) FROM session_entries WHERE run_id = NEW.run_id),
  (SELECT branch_from FROM runs WHERE id = NEW.run_id))
BEGIN SELECT RAISE(ABORT, 'session_entries: an entry follows the last entry of its run, or the branch point of the run it retries'); END;

-- Every decision the dispatcher made about a Task, in order. `role` and `rule` say who it chose
-- and why; `gate` is the execution it ran to ask the sovereign or to propose a Voyage.
--   dispatched: the Task went to a crew run.  asked: the gate waits for the sovereign.
--   declined: the sovereign said no.  held: the dispatcher could not send it (the reason says why).
CREATE TABLE dispatches (
  id        INTEGER PRIMARY KEY,
  task_id   INTEGER NOT NULL REFERENCES tasks (id),
  autonomy  TEXT NOT NULL CHECK (autonomy IN ('L0', 'L1', 'L2')),
  role      TEXT NOT NULL,
  rule      TEXT NOT NULL,
  decision  TEXT NOT NULL CHECK (decision IN ('dispatched', 'asked', 'declined', 'held')),
  reason    TEXT NOT NULL CHECK (length(reason) > 0),
  gate      INTEGER REFERENCES executions (id),
  at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  CHECK (decision <> 'asked' OR gate IS NOT NULL)
);
CREATE INDEX dispatches_by_task ON dispatches (task_id, id);

CREATE TRIGGER dispatches_no_update BEFORE UPDATE ON dispatches
BEGIN SELECT RAISE(ABORT, 'dispatches: append-only'); END;

CREATE TRIGGER dispatches_no_delete BEFORE DELETE ON dispatches
BEGIN SELECT RAISE(ABORT, 'dispatches: append-only'); END;
