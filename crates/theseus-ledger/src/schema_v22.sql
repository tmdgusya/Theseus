-- Version 19: work offered anew (spec/Conversation.tla Propose, `newer`). The newer offer takes the
-- place of the older one, which nobody can start from then on. `tasks.status` of the older one stays
-- 'proposed'; whoever reads a Task is told 'replaced' ([`TaskStatus::Replaced`]).

CREATE TABLE replaced_offers (
  task_id  INTEGER PRIMARY KEY REFERENCES tasks (id),
  by       INTEGER NOT NULL REFERENCES tasks (id),
  at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  CHECK (by > task_id)
);

CREATE TRIGGER replaced_offers_no_update BEFORE UPDATE ON replaced_offers
BEGIN SELECT RAISE(ABORT, 'replaced_offers: append-only'); END;

CREATE TRIGGER replaced_offers_no_delete BEFORE DELETE ON replaced_offers
BEGIN SELECT RAISE(ABORT, 'replaced_offers: append-only'); END;

-- What each Task waits for now: for an offer that was replaced, the one that took its place.
CREATE VIEW task_waits (task_id, after) AS
  WITH RECURSIVE w (task_id, after) AS (
    SELECT task_id, after FROM task_deps
    UNION SELECT w.task_id, r.by FROM w JOIN replaced_offers r ON r.task_id = w.after)
  SELECT task_id, after FROM w WHERE after NOT IN (SELECT task_id FROM replaced_offers);

-- Conversation.tla OffersCloseForAReason: an open offer closes in the commit that makes the offer
-- that takes its place.
CREATE TRIGGER replaced_offers_with_the_newer BEFORE INSERT ON replaced_offers
WHEN NOT EXISTS (
    SELECT 1 FROM tasks t JOIN conversations c ON c.task_id = t.parent
    WHERE t.id = NEW.task_id AND t.status = 'proposed')
  OR EXISTS (SELECT 1 FROM talk WHERE offer = NEW.task_id AND kind = 'started')
  OR NOT EXISTS (
    SELECT 1 FROM tasks t JOIN conversations c ON c.task_id = t.parent
    WHERE t.id = NEW.by AND t.status = 'proposed' AND t.created_by_execution IS NOT NULL)
  OR EXISTS (SELECT 1 FROM tasks WHERE id > NEW.by)
BEGIN SELECT RAISE(ABORT, 'replaced_offers: a new offer takes the place of open ones, when it is made'); END;

-- Nor may work wait for itself then: what waited for the older offer waits for the newer one.
CREATE TRIGGER replaced_offers_no_cycle AFTER INSERT ON replaced_offers
WHEN EXISTS (
  WITH RECURSIVE up (id) AS (
    SELECT after FROM task_waits WHERE task_id = NEW.by
    UNION SELECT w.after FROM up JOIN task_waits w ON w.task_id = up.id)
  SELECT 1 FROM up WHERE id = NEW.by)
BEGIN SELECT RAISE(ABORT, 'replaced_offers: the new offer would wait for itself'); END;

-- Conversation.tla ReplacedIsClosed: whoever tries, and whatever they looked at before.
-- `offers_wait_for_start` and `offers_sail_only_started` keep it from everything that needs a start.
CREATE TRIGGER talk_leaves_replaced_offers BEFORE INSERT ON talk
WHEN NEW.kind IN ('started', 'not_yet')
  AND EXISTS (SELECT 1 FROM replaced_offers WHERE task_id = NEW.offer)
BEGIN SELECT RAISE(ABORT, 'talk: a newer offer took the place of this one'); END;
