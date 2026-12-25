-- Version 18: what the sovereign's pick covers of work that its crew splits into parts
-- (spec/Parts.tla; `plans` and `named` in spec/Dispatch.tla).

-- `part`: a part that a card named when they picked it. NULL: the work itself, started from a card
-- that said that it starts what it plans.
CREATE TABLE part_picks (
  id    INTEGER PRIMARY KEY,
  work  INTEGER NOT NULL REFERENCES tasks (id),
  part  INTEGER UNIQUE REFERENCES tasks (id),
  at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE UNIQUE INDEX part_picks_one_promise ON part_picks (work) WHERE part IS NULL;

CREATE TRIGGER part_picks_no_update BEFORE UPDATE ON part_picks
BEGIN SELECT RAISE(ABORT, 'part_picks: append-only'); END;

CREATE TRIGGER part_picks_no_delete BEFORE DELETE ON part_picks
BEGIN SELECT RAISE(ABORT, 'part_picks: append-only'); END;

-- Parts.tla Start: it is written down with the sovereign's own start, never later.
CREATE TRIGGER part_picks_with_the_start BEFORE INSERT ON part_picks
WHEN NEW.part IS NULL AND (
  NOT EXISTS (SELECT 1 FROM talk WHERE offer = NEW.work AND kind = 'started' AND standing IS NULL)
  OR EXISTS (SELECT 1 FROM runs WHERE task_id = NEW.work))
BEGIN SELECT RAISE(ABORT, 'part_picks: only its own start covers what work plans'); END;

-- Dispatch.tla StartParts, PicksStand: a part of that work, which nobody has decided, and nothing
-- above it was stopped.
CREATE TRIGGER part_picks_of_waiting_parts BEFORE INSERT ON part_picks
WHEN NEW.part IS NOT NULL AND (
  NOT EXISTS (SELECT 1 FROM tasks WHERE id = NEW.part AND status = 'proposed')
  OR EXISTS (SELECT 1 FROM dispatches WHERE task_id = NEW.part)
  OR NOT EXISTS (
    WITH RECURSIVE above (id) AS (
      SELECT parent FROM tasks WHERE id = NEW.part
      UNION ALL SELECT t.parent FROM tasks t JOIN above a ON t.id = a.id WHERE t.id <> NEW.work)
    SELECT 1 FROM above WHERE id = NEW.work)
  OR EXISTS (
    WITH RECURSIVE above (id) AS (
      SELECT parent FROM tasks WHERE id = NEW.part
      UNION ALL SELECT t.parent FROM tasks t JOIN above a ON t.id = a.id)
    SELECT 1 FROM above JOIN stops ON task_id = above.id))
BEGIN SELECT RAISE(ABORT, 'part_picks: that is no part of this work that waits to be started'); END;

-- The pick a Task was sent out under; NULL: it was sent by a word, an answer or a standing order.
ALTER TABLE dispatches ADD COLUMN pick INTEGER REFERENCES part_picks (id);

-- Dispatch.tla Covered, NothingUnasked: a part they picked by name, or, unless they want to be
-- asked first, one that serves the same goal as the work it is directly part of.
CREATE TRIGGER dispatches_pick_covers BEFORE INSERT ON dispatches
WHEN NEW.pick IS NOT NULL AND (
  NEW.decision <> 'dispatched' OR NEW.standing IS NOT NULL
  OR NOT EXISTS (
    SELECT 1 FROM part_picks p JOIN tasks t ON t.id = NEW.task_id JOIN tasks w ON w.id = p.work
    WHERE p.id = NEW.pick AND (
      p.part = t.id
      OR (p.part IS NULL AND t.parent = w.id AND t.serves = w.serves AND NEW.autonomy <> 'L0'))))
BEGIN SELECT RAISE(ABORT, 'dispatches: that pick does not cover this Task'); END;

-- Dispatch.tla PickedNotAsked.
CREATE TRIGGER dispatches_picked_not_asked BEFORE INSERT ON dispatches
WHEN NEW.decision = 'asked' AND EXISTS (SELECT 1 FROM part_picks WHERE part = NEW.task_id)
BEGIN SELECT RAISE(ABORT, 'dispatches: the sovereign has started this part already'); END;
