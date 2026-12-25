-- Version 11: a standing order starts what an answer offered only when that answer is over, and not
-- at all when the sovereign stopped it (spec/Conversation.tla Covered, StoppedAnswerWaits). They may
-- start it themselves at any time.

CREATE VIEW offers_not_settled (task_id) AS
  WITH RECURSIVE line (task_id, run_id) AS (
    SELECT t.id, c.run_id FROM tasks t JOIN run_calls c ON c.execution_id = t.created_by_execution
    UNION SELECT l.task_id, r.id FROM runs r JOIN line l ON r.retry_of = l.run_id)
  SELECT DISTINCT l.task_id FROM line l JOIN runs r ON r.id = l.run_id
  WHERE r.status = 'running' OR json_extract(r.stop, '$.reason') = 'aborted';

CREATE TRIGGER talk_standing_after_the_answer BEFORE INSERT ON talk
WHEN NEW.standing IS NOT NULL
  AND NEW.offer IN (SELECT task_id FROM offers_not_settled)
BEGIN SELECT RAISE(ABORT, 'talk: the answer that offered this is not over, or was stopped'); END;
