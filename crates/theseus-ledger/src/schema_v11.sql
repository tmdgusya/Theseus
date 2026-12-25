-- Version 11: a standing order does not start what an answer offered that the sovereign stopped
-- (spec/Conversation.tla Covered, StoppedAnswerWaits). They may still start it themselves.

CREATE VIEW offers_of_stopped_answers (task_id) AS
  WITH RECURSIVE line (task_id, run_id) AS (
    SELECT t.id, c.run_id FROM tasks t JOIN run_calls c ON c.execution_id = t.created_by_execution
    UNION SELECT l.task_id, r.id FROM runs r JOIN line l ON r.retry_of = l.run_id)
  SELECT DISTINCT l.task_id FROM line l JOIN runs r ON r.id = l.run_id
  WHERE json_extract(r.stop, '$.reason') = 'aborted';

CREATE TRIGGER talk_standing_leaves_stopped BEFORE INSERT ON talk
WHEN NEW.standing IS NOT NULL
  AND NEW.offer IN (SELECT task_id FROM offers_of_stopped_answers)
BEGIN SELECT RAISE(ABORT, 'talk: the sovereign stopped the answer that offered this'); END;
