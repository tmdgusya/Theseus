-- Version 21: what a dispatch was sent for, and the sovereign stopping everything at once
-- (spec/Dispatch.tla `heard`, StopAll; spec/Parts.tla StopAll).

-- Every time the sovereign stopped everything. A word, a pick and a standing order from before it
-- send nobody any more. `mode_change`: the newest one then.
CREATE TABLE all_stops (
  id           INTEGER PRIMARY KEY,
  mode_change  INTEGER NOT NULL,
  at           TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TRIGGER all_stops_no_update BEFORE UPDATE ON all_stops
BEGIN SELECT RAISE(ABORT, 'all_stops: append-only'); END;

CREATE TRIGGER all_stops_no_delete BEFORE DELETE ON all_stops
BEGIN SELECT RAISE(ABORT, 'all_stops: append-only'); END;

-- The number of the last one; 0: never.
CREATE VIEW last_all_stop AS SELECT coalesce(max(id), 0) AS id FROM all_stops;

-- Decided while a dispatcher was out by the sovereign's word: the last all_stops row when they gave
-- it (0: there was none). NULL: nobody had said to send whatever is ready; or it is from before
-- this version, which did not keep it. What a word cannot be read from: that a decision names
-- neither a pick nor an order, for an answer sends one Task, too.
ALTER TABLE dispatches ADD COLUMN word INTEGER;

CREATE TRIGGER dispatches_word_stands BEFORE INSERT ON dispatches
WHEN NEW.word IS NOT NULL AND NEW.word <> (SELECT id FROM last_all_stop)
BEGIN SELECT RAISE(ABORT, 'dispatches: the sovereign has stopped everything since'); END;

DROP VIEW standing_orders;
CREATE VIEW standing_orders AS
  SELECT o.id, o.newest_task FROM mode_changes o
  WHERE o.mode = 'yolo' AND NOT EXISTS (
    SELECT 1 FROM mode_changes later
    WHERE later.id > o.id AND later.session = coalesce(o.session, o.id))
  AND NOT EXISTS (SELECT 1 FROM all_stops WHERE mode_change >= o.id);

-- A pick holds until everything is stopped, and then the part can be picked again. `after_stop`:
-- the last all_stops row when it was picked. The table is made anew, for a part was unique in it.
DROP TRIGGER dispatches_pick_covers;
DROP TRIGGER dispatches_picked_not_asked;
CREATE TABLE part_picks_v21 (
  id          INTEGER PRIMARY KEY,
  work        INTEGER NOT NULL REFERENCES tasks (id),
  part        INTEGER REFERENCES tasks (id),
  at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  after_stop  INTEGER NOT NULL
);
INSERT INTO part_picks_v21 (id, work, part, at, after_stop) SELECT id, work, part, at, 0 FROM part_picks;
DROP TABLE part_picks;
ALTER TABLE part_picks_v21 RENAME TO part_picks;
CREATE UNIQUE INDEX part_picks_one_promise ON part_picks (work) WHERE part IS NULL;
CREATE UNIQUE INDEX part_picks_once ON part_picks (part, after_stop) WHERE part IS NOT NULL;

CREATE TRIGGER part_picks_no_update BEFORE UPDATE ON part_picks
BEGIN SELECT RAISE(ABORT, 'part_picks: append-only'); END;

CREATE TRIGGER part_picks_no_delete BEFORE DELETE ON part_picks
BEGIN SELECT RAISE(ABORT, 'part_picks: append-only'); END;

CREATE TRIGGER part_picks_now BEFORE INSERT ON part_picks
WHEN NEW.after_stop <> (SELECT id FROM last_all_stop)
BEGIN SELECT RAISE(ABORT, 'part_picks: the sovereign has stopped everything since'); END;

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

-- Dispatch.tla Covered, NothingUnasked, as before, by a pick that still holds.
CREATE TRIGGER dispatches_pick_covers BEFORE INSERT ON dispatches
WHEN NEW.pick IS NOT NULL AND (
  NEW.decision <> 'dispatched' OR NEW.standing IS NOT NULL
  OR NOT EXISTS (
    SELECT 1 FROM part_picks p JOIN tasks t ON t.id = NEW.task_id JOIN tasks w ON w.id = p.work
    WHERE p.id = NEW.pick AND p.after_stop = (SELECT id FROM last_all_stop) AND (
      p.part = t.id
      OR (p.part IS NULL AND t.parent = w.id AND t.serves = w.serves AND NEW.autonomy <> 'L0'))))
BEGIN SELECT RAISE(ABORT, 'dispatches: that pick does not cover this Task'); END;

-- Dispatch.tla PickedNotAsked.
CREATE TRIGGER dispatches_picked_not_asked BEFORE INSERT ON dispatches
WHEN NEW.decision = 'asked' AND EXISTS (
  SELECT 1 FROM part_picks WHERE part = NEW.task_id AND after_stop = (SELECT id FROM last_all_stop))
BEGIN SELECT RAISE(ABORT, 'dispatches: the sovereign has started this part already'); END;
