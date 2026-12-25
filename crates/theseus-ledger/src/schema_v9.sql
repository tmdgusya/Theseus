-- Version 9: standing orders (spec/Conversation.tla SetMode, StartByOrder). The sovereign sets how
-- much Theseus may do by itself, for one session of the bridge at a time. Under `yolo` the work
-- Theseus offers starts by itself, and that start names the order it stands on.

-- Every mode set, in order. `session` is the change that opened the session, itself NULL there.
-- `was` is NULL where a session opened in a mode it was given. `how`: what the sovereign did, such
-- as a key, a command, an option or a configuration file. `newest_task`: the newest Task then; an
-- order covers only offers made after it.
CREATE TABLE mode_changes (
  id           INTEGER PRIMARY KEY,
  session      INTEGER REFERENCES mode_changes (id),
  was          TEXT CHECK (was IS NULL OR was IN ('ask', 'pilot', 'auto', 'yolo')),
  mode         TEXT NOT NULL CHECK (mode IN ('ask', 'pilot', 'auto', 'yolo')),
  who          TEXT NOT NULL CHECK (who = 'sovereign'),
  how          TEXT NOT NULL CHECK (length(how) > 0),
  newest_task  INTEGER NOT NULL,
  at           TEXT NOT NULL
);
CREATE INDEX mode_changes_by_session ON mode_changes (session, id);

CREATE TRIGGER mode_changes_no_update BEFORE UPDATE ON mode_changes
BEGIN SELECT RAISE(ABORT, 'mode_changes: append-only'); END;

CREATE TRIGGER mode_changes_no_delete BEFORE DELETE ON mode_changes
BEGIN SELECT RAISE(ABORT, 'mode_changes: append-only'); END;

-- The orders in force: a session's last change, where that is yolo.
CREATE VIEW standing_orders AS
  SELECT o.id, o.newest_task FROM mode_changes o
  WHERE o.mode = 'yolo' AND NOT EXISTS (
    SELECT 1 FROM mode_changes later
    WHERE later.id > o.id AND later.session = coalesce(o.session, o.id));

-- The order an offer was started under; NULL: the sovereign started it.
ALTER TABLE talk ADD COLUMN standing INTEGER REFERENCES mode_changes (id);

-- Conversation.tla EveryStartCovered, NotYetHolds.
CREATE TRIGGER talk_standing_covers BEFORE INSERT ON talk
WHEN NEW.standing IS NOT NULL AND (
  NEW.kind <> 'started'
  OR NOT EXISTS (SELECT 1 FROM standing_orders WHERE id = NEW.standing AND newest_task < NEW.offer)
  OR EXISTS (SELECT 1 FROM talk WHERE offer = NEW.offer AND kind = 'not_yet'))
BEGIN SELECT RAISE(ABORT, 'talk: no standing order in force covers this offer'); END;

-- The order a Task was sent under without a word from the sovereign; NULL: they asked for it.
ALTER TABLE dispatches ADD COLUMN standing INTEGER REFERENCES mode_changes (id);

CREATE TRIGGER dispatches_standing_in_force BEFORE INSERT ON dispatches
WHEN NEW.standing IS NOT NULL
  AND NOT EXISTS (SELECT 1 FROM standing_orders WHERE id = NEW.standing)
BEGIN SELECT RAISE(ABORT, 'dispatches: that standing order is not in force'); END;
