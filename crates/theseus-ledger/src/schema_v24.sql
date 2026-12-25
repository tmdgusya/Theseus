-- Version 24: a part that ended undone starts again when the sovereign picks what waits for it
-- (spec/Dispatch.tla StartParts, `AgainWith`). A new Task takes its place, as one does for offered
-- work that is tried again.

-- What each Task waits for now: for an offer that was replaced, the one that took its place, and
-- for work that was tried again, the new try.
DROP VIEW task_waits;
CREATE VIEW task_waits (task_id, after) AS
  WITH RECURSIVE w (task_id, after) AS (
    SELECT task_id, after FROM task_deps
    UNION SELECT w.task_id, r.by FROM w JOIN replaced_offers r ON r.task_id = w.after
    UNION SELECT w.task_id, y.task_id FROM w JOIN tries y ON y.of = w.after)
  SELECT task_id, after FROM w
  WHERE after NOT IN (SELECT task_id FROM replaced_offers) AND after NOT IN (SELECT of FROM tries);

-- Conversation.tla Again: offered work that has ended. Dispatch.tla AgainByPick: a part that ended
-- undone, and only with the pick that names its new try.
DROP TRIGGER tries_follow_an_end;
CREATE TRIGGER tries_follow_an_end BEFORE INSERT ON tries
WHEN NOT EXISTS (
  SELECT 1 FROM tasks n JOIN tasks o ON o.id = NEW.of AND o.parent = n.parent
  WHERE n.id = NEW.task_id AND n.status = 'proposed' AND n.serves = o.serves
    AND CASE WHEN EXISTS (SELECT 1 FROM conversations WHERE task_id = n.parent)
        THEN o.status NOT IN ('proposed', 'active')
        ELSE o.status IN ('failed', 'blocked', 'partial') AND EXISTS (
          SELECT 1 FROM part_picks
          WHERE part = n.id AND after_stop = (SELECT id FROM last_all_stop))
        END)
BEGIN SELECT RAISE(ABORT, 'tries: only offered work that has ended, or a part that ended undone and is picked again, is tried again'); END;
