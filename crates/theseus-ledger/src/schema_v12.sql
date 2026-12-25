-- Version 12: what a standing order covers (spec/Conversation.tla Covered): the offers of answers
-- its own bridge gave, once such an answer is over, and not when the sovereign stopped it. They may
-- start any offer themselves at any time.

-- The bridge a mode was set in: a name of its own for as long as that process lives. NULL: nobody
-- said, and then the order covers nothing.
ALTER TABLE mode_changes ADD COLUMN bridge TEXT CHECK (bridge IS NULL OR length(bridge) > 0);

CREATE TRIGGER mode_changes_one_bridge BEFORE INSERT ON mode_changes
WHEN NEW.session IS NOT NULL
  AND NEW.bridge IS NOT (SELECT bridge FROM mode_changes WHERE id = NEW.session)
BEGIN SELECT RAISE(ABORT, 'mode_changes: a session is one bridge''s'); END;

-- Who took up an answer: at its start, and again when it went on in another process. `bridge` is
-- NULL for anything that is not a bridge, such as `theseus say`. `run_id`: the attempt it was at.
-- `newest_task`: the newest Task then, so an offer is of the last one to take the answer up before it.
CREATE TABLE answerers (
  id           INTEGER PRIMARY KEY,
  run_id       INTEGER NOT NULL REFERENCES runs (id),
  bridge       TEXT CHECK (bridge IS NULL OR length(bridge) > 0),
  newest_task  INTEGER NOT NULL,
  at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX answerers_by_run ON answerers (run_id, id);

CREATE TRIGGER answerers_no_update BEFORE UPDATE ON answerers
BEGIN SELECT RAISE(ABORT, 'answerers: append-only'); END;

CREATE TRIGGER answerers_no_delete BEFORE DELETE ON answerers
BEGIN SELECT RAISE(ABORT, 'answerers: append-only'); END;

-- The bridge whose answer offered a Task (Conversation.tla `giver`). SQLite takes `bridge` from the
-- row that has the greatest id.
CREATE VIEW offer_givers (task_id, bridge, answerer) AS
  WITH RECURSIVE line (task_id, run_id) AS (
    SELECT t.id, c.run_id FROM tasks t JOIN conversations v ON v.task_id = t.parent
      JOIN run_calls c ON c.execution_id = t.created_by_execution
    UNION SELECT l.task_id, r.retry_of FROM line l JOIN runs r ON r.id = l.run_id
      WHERE r.retry_of IS NOT NULL)
  SELECT l.task_id, a.bridge, max(a.id) FROM line l
    JOIN answerers a ON a.run_id = l.run_id AND a.newest_task < l.task_id
  GROUP BY l.task_id;

-- Attempts that failed with a model left to try, and no next attempt yet (Conversation.tla
-- "between"). However long that lasts, the answer is not over.
CREATE VIEW attempts_due (run_id, task_id) AS
  SELECT r.id, r.task_id FROM runs r
  WHERE r.status <> 'running' AND json_extract(r.stop, '$.reason') = 'error'
    AND NOT EXISTS (SELECT 1 FROM runs n WHERE n.retry_of = r.id)
    AND json_array_length(r.chain) > (
      WITH RECURSIVE line (id) AS (
        SELECT r.id UNION SELECT p.retry_of FROM runs p JOIN line l ON p.id = l.id
          WHERE p.retry_of IS NOT NULL)
      SELECT count(*) FROM line);

CREATE VIEW offers_not_settled (task_id) AS
  WITH RECURSIVE line (task_id, run_id) AS (
    SELECT t.id, c.run_id FROM tasks t JOIN conversations v ON v.task_id = t.parent
      JOIN run_calls c ON c.execution_id = t.created_by_execution
    UNION SELECT l.task_id, r.id FROM runs r JOIN line l ON r.retry_of = l.run_id)
  SELECT DISTINCT l.task_id FROM line l JOIN runs r ON r.id = l.run_id
  WHERE r.status = 'running' OR json_extract(r.stop, '$.reason') = 'aborted'
    OR r.id IN (SELECT run_id FROM attempts_due);

-- Conversation.tla StoppedAnswerWaits.
CREATE TRIGGER talk_standing_after_the_answer BEFORE INSERT ON talk
WHEN NEW.standing IS NOT NULL
  AND NEW.offer IN (SELECT task_id FROM offers_not_settled)
BEGIN SELECT RAISE(ABORT, 'talk: the answer that offered this is not over, or was stopped'); END;

-- Conversation.tla OwnAnswersOnly.
CREATE TRIGGER talk_standing_of_its_own_bridge BEFORE INSERT ON talk
WHEN NEW.standing IS NOT NULL AND NOT EXISTS (
  SELECT 1 FROM offer_givers g JOIN mode_changes m ON m.bridge = g.bridge
  WHERE g.task_id = NEW.offer AND m.id = NEW.standing)
BEGIN SELECT RAISE(ABORT, 'talk: this was not offered by an answer of the bridge the order was given in'); END;

-- Conversation.tla ReplyStart: nor while the reply before is between two attempts.
CREATE TRIGGER replies_after_every_attempt BEFORE INSERT ON replies
WHEN EXISTS (
  SELECT 1 FROM talk m JOIN attempts_due d ON d.task_id = m.conversation
  WHERE m.id = NEW.message
    AND d.run_id = (SELECT max(id) FROM runs WHERE task_id = m.conversation AND id < NEW.run_id))
BEGIN SELECT RAISE(ABORT, 'replies: the reply before has another attempt to come'); END;
