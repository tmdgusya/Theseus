-- Version 9: work can be stopped, tried again, and goes on where it began.

-- The sovereign stops a Task (spec/Dispatch.tla TaskStopped, spec/Conversation.tla Stop). A stop
-- is written before its crew is aborted, so a process that dies in between leaves the Task
-- stopped, and no later dispatch or resume starts another run of it.

CREATE TABLE stops (
  task_id  INTEGER PRIMARY KEY REFERENCES tasks (id),
  by       TEXT NOT NULL DEFAULT 'sovereign' CHECK (by = 'sovereign'),
  at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TRIGGER stops_no_update BEFORE UPDATE ON stops
BEGIN SELECT RAISE(ABORT, 'stops: append-only'); END;

CREATE TRIGGER stops_no_delete BEFORE DELETE ON stops
BEGIN SELECT RAISE(ABORT, 'stops: append-only'); END;

-- Only work that is under way can be stopped: not what never started or has ended, not a
-- conversation, and not the Task dreams run under.
CREATE TRIGGER stops_work_under_way BEFORE INSERT ON stops
WHEN NOT EXISTS (SELECT 1 FROM tasks WHERE id = NEW.task_id AND status = 'active')
  OR EXISTS (SELECT 1 FROM conversations WHERE task_id = NEW.task_id)
  OR EXISTS (SELECT 1 FROM runs WHERE task_id = NEW.task_id AND origin <> 'waking')
BEGIN SELECT RAISE(ABORT, 'stops: only a Task being worked on can be stopped'); END;

-- Dispatch.tla NoStartAfterStop: whoever tries.
CREATE TRIGGER stopped_start_no_run BEFORE INSERT ON runs
WHEN EXISTS (SELECT 1 FROM stops WHERE task_id = NEW.task_id)
BEGIN SELECT RAISE(ABORT, 'runs: the sovereign stopped this Task'); END;

-- Dispatch.tla NoSailAfterStop: nor is what a stopped Task was split into sent out, by a
-- dispatcher that looked before the stop was written either.
CREATE TRIGGER stopped_parts_stay BEFORE INSERT ON dispatches
WHEN NEW.decision = 'dispatched' AND EXISTS (
  WITH RECURSIVE above (id) AS (
    SELECT parent FROM tasks WHERE id = NEW.task_id
    UNION SELECT t.parent FROM tasks t JOIN above a ON t.id = a.id)
  SELECT 1 FROM stops WHERE task_id IN (SELECT id FROM above))
BEGIN SELECT RAISE(ABORT, 'dispatches: the sovereign stopped what this Task is part of'); END;

-- Conversation.tla End: what the conversation is told of a stopped Task is that it was stopped,
-- unless its crew had reported first.
DROP TRIGGER offers_ended_are_told;
CREATE TRIGGER offers_ended_are_told AFTER UPDATE OF status ON tasks
WHEN NEW.status NOT IN ('proposed', 'active') AND NEW.status <> OLD.status
  AND EXISTS (SELECT 1 FROM conversations WHERE task_id = NEW.parent)
BEGIN
  INSERT INTO talk (conversation, kind, text, offer) VALUES (
    NEW.parent,
    'ended',
    CASE WHEN EXISTS (SELECT 1 FROM stops WHERE task_id = NEW.id)
           AND NOT EXISTS (
             SELECT 1 FROM runs WHERE task_id = NEW.id
               AND json_extract(stop, '$.value.report') IS NOT NULL)
         THEN 'stopped' ELSE NEW.status END,
    NEW.id);
END;

-- Conversation.tla Again: `task_id` tries once more what `of`, offered in the same conversation,
-- ended without. It is started in the commit that makes it.
CREATE TABLE tries (
  task_id  INTEGER PRIMARY KEY REFERENCES tasks (id),
  of       INTEGER NOT NULL UNIQUE REFERENCES tasks (id)
);

CREATE TRIGGER tries_no_update BEFORE UPDATE ON tries
BEGIN SELECT RAISE(ABORT, 'tries: append-only'); END;

CREATE TRIGGER tries_no_delete BEFORE DELETE ON tries
BEGIN SELECT RAISE(ABORT, 'tries: append-only'); END;

CREATE TRIGGER tries_follow_an_end BEFORE INSERT ON tries
WHEN NOT EXISTS (
  SELECT 1 FROM tasks n JOIN tasks o ON o.id = NEW.of AND o.parent = n.parent
    JOIN conversations c ON c.task_id = n.parent
  WHERE n.id = NEW.task_id AND n.status = 'proposed' AND n.serves = o.serves
    AND o.status NOT IN ('proposed', 'active'))
BEGIN SELECT RAISE(ABORT, 'tries: only offered work that has ended is tried again'); END;

-- The folder the work began in. A run's scripts name files relative to it, so it goes on there
-- wherever Theseus is opened again. An execution of a run has its run's; NULL: not known.
ALTER TABLE runs ADD COLUMN dir TEXT;
ALTER TABLE executions ADD COLUMN dir TEXT;

CREATE TRIGGER runs_dir_frozen BEFORE UPDATE OF dir ON runs
BEGIN SELECT RAISE(ABORT, 'runs: the folder a run began in stays'); END;

CREATE TRIGGER executions_dir_frozen BEFORE UPDATE OF dir ON executions
BEGIN SELECT RAISE(ABORT, 'executions: the folder an execution began in stays'); END;
