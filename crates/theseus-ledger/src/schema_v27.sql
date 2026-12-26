-- Version 27: whether a command ran behind the shield (world/decisions/2026-12-26-shield-for-crews.md).
-- A row is written before the command begins, and only while the user has the shield on: a command
-- with no row ran without one. A command that ran again after a crash has a row for each time.
CREATE TABLE command_shields (
  id            INTEGER PRIMARY KEY,
  execution_id  INTEGER NOT NULL,
  seq           INTEGER NOT NULL,
  up            INTEGER NOT NULL CHECK (up IN (0, 1)),
  -- why it was not, in words for the user
  why           TEXT CHECK ((why IS NULL) = (up = 1)),
  at            TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  FOREIGN KEY (execution_id, seq) REFERENCES journal (execution_id, seq)
);

CREATE INDEX command_shields_of ON command_shields (execution_id, seq);

CREATE TRIGGER command_shields_no_update BEFORE UPDATE ON command_shields
BEGIN SELECT RAISE(ABORT, 'command_shields: append-only'); END;

CREATE TRIGGER command_shields_no_delete BEFORE DELETE ON command_shields
BEGIN SELECT RAISE(ABORT, 'command_shields: append-only'); END;

-- The user turned it on or off on the bridge of this ship. The setting itself is in their own
-- configuration, where they may also change it by hand or from another ship.
CREATE TABLE shield_turns (
  id   INTEGER PRIMARY KEY,
  up   INTEGER NOT NULL CHECK (up IN (0, 1)),
  how  TEXT NOT NULL,
  at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TRIGGER shield_turns_no_update BEFORE UPDATE ON shield_turns
BEGIN SELECT RAISE(ABORT, 'shield_turns: append-only'); END;

CREATE TRIGGER shield_turns_no_delete BEFORE DELETE ON shield_turns
BEGIN SELECT RAISE(ABORT, 'shield_turns: append-only'); END;
