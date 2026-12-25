-- Version 6: what the sovereign stopped (spec/Dispatch.tla and spec/Conversation.tla, `Stop`).

-- A stop is written down before anything acts on it, so work that was stopped stays stopped
-- however the process ends. Whoever is at the Task hears of it here, also from another process.
CREATE TABLE stops (
  task_id  INTEGER PRIMARY KEY REFERENCES tasks (id),
  at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TRIGGER stops_no_update BEFORE UPDATE ON stops
BEGIN SELECT RAISE(ABORT, 'stops: append-only'); END;

CREATE TRIGGER stops_no_delete BEFORE DELETE ON stops
BEGIN SELECT RAISE(ABORT, 'stops: a stop is final'); END;

CREATE TRIGGER stops_work_under_way BEFORE INSERT ON stops
WHEN EXISTS (SELECT 1 FROM conversations WHERE task_id = NEW.task_id)
  OR NOT EXISTS (SELECT 1 FROM tasks WHERE id = NEW.task_id AND status = 'active')
BEGIN SELECT RAISE(ABORT, 'stops: only a Task being worked on can be stopped'); END;

-- StoppedStaysAshore: whoever tries, a stopped Task starts no attempt any more.
CREATE TRIGGER stopped_tasks_stay_ashore BEFORE INSERT ON runs
WHEN EXISTS (SELECT 1 FROM stops WHERE task_id = NEW.task_id)
BEGIN SELECT RAISE(ABORT, 'runs: the sovereign stopped this Task'); END;
