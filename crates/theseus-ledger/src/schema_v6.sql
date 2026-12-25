-- Version 6: what the bridge can do, offered in a conversation (`spec/ConversationActs.tla`). Kept
-- apart from offered Tasks: nothing that starts Tasks, at any autonomy, can reach these.

-- One card. `options`: a JSON array of what it offers, each with the command line it stands for
-- and the words it was shown in. `message`: what the sovereign said that it was offered in answer
-- to. `look`: it only shows something, so there is nothing to decide.
CREATE TABLE action_offers (
  id            INTEGER PRIMARY KEY,
  conversation  INTEGER NOT NULL REFERENCES conversations (task_id),
  message       INTEGER NOT NULL REFERENCES talk (id),
  execution     INTEGER NOT NULL REFERENCES executions (id),
  seq           INTEGER NOT NULL,
  options       TEXT NOT NULL CHECK (json_valid(options) AND json_array_length(options) > 0),
  look          INTEGER NOT NULL CHECK (look IN (0, 1)),
  at            TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  UNIQUE (execution, seq)
);
CREATE INDEX action_offers_by_conversation ON action_offers (conversation, message);

CREATE TRIGGER action_offers_no_update BEFORE UPDATE ON action_offers
BEGIN SELECT RAISE(ABORT, 'action_offers: append-only'); END;

CREATE TRIGGER action_offers_no_delete BEFORE DELETE ON action_offers
BEGIN SELECT RAISE(ABORT, 'action_offers: append-only'); END;

-- ConversationActs.tla OfferAct: only while the message is being answered.
CREATE TRIGGER action_offers_answer_a_message BEFORE INSERT ON action_offers
WHEN NOT EXISTS (
  SELECT 1 FROM run_calls c JOIN runs r ON r.id = c.run_id JOIN talk m ON m.id = NEW.message
  WHERE c.execution_id = NEW.execution AND r.status = 'running'
    AND r.task_id = NEW.conversation AND m.conversation = NEW.conversation AND m.kind = 'said')
BEGIN SELECT RAISE(ABORT, 'action_offers: offered only in answer to a message'); END;

-- What the sovereign decided, once for each card and before anything is done. `option`: which of
-- the options, from 0; NULL: not now. `after`: the last line of the conversation then.
CREATE TABLE action_choices (
  offer   INTEGER PRIMARY KEY REFERENCES action_offers (id),
  option  INTEGER,
  after   INTEGER NOT NULL REFERENCES talk (id),
  at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TRIGGER action_choices_no_update BEFORE UPDATE ON action_choices
BEGIN SELECT RAISE(ABORT, 'action_choices: a decision stays; ask Theseus again'); END;

CREATE TRIGGER action_choices_no_delete BEFORE DELETE ON action_choices
BEGIN SELECT RAISE(ABORT, 'action_choices: append-only'); END;

-- ConversationActs.tla Choose and Decline: what the card offers, while no later answer offered
-- something else.
CREATE TRIGGER action_choices_live BEFORE INSERT ON action_choices
WHEN NOT EXISTS (
    SELECT 1 FROM action_offers o WHERE o.id = NEW.offer AND NOT o.look
      AND (NEW.option IS NULL OR NEW.option BETWEEN 0 AND json_array_length(o.options) - 1))
  OR EXISTS (
    SELECT 1 FROM action_offers o JOIN action_offers later
      ON later.conversation = o.conversation AND later.message > o.message AND NOT later.look
    WHERE o.id = NEW.offer)
BEGIN SELECT RAISE(ABORT, 'action_choices: this is not on offer any more'); END;

-- What came of a choice. Without one, the process died between the choice and its end: it is not
-- done again.
CREATE TABLE action_outcomes (
  offer  INTEGER PRIMARY KEY REFERENCES action_choices (offer),
  ok     INTEGER NOT NULL CHECK (ok IN (0, 1)),
  text   TEXT NOT NULL,
  at     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TRIGGER action_outcomes_no_update BEFORE UPDATE ON action_outcomes
BEGIN SELECT RAISE(ABORT, 'action_outcomes: append-only'); END;

CREATE TRIGGER action_outcomes_no_delete BEFORE DELETE ON action_outcomes
BEGIN SELECT RAISE(ABORT, 'action_outcomes: append-only'); END;

CREATE TRIGGER action_outcomes_of_a_choice BEFORE INSERT ON action_outcomes
WHEN NOT EXISTS (SELECT 1 FROM action_choices WHERE offer = NEW.offer AND option IS NOT NULL)
BEGIN SELECT RAISE(ABORT, 'action_outcomes: nothing was chosen'); END;

-- Which conversation the bridge is in: the one opened last, begun or gone back to.
CREATE TABLE conversation_opens (
  id            INTEGER PRIMARY KEY,
  conversation  INTEGER NOT NULL REFERENCES conversations (task_id),
  at            TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO conversation_opens (conversation) SELECT task_id FROM conversations ORDER BY task_id;

CREATE TRIGGER conversations_open AFTER INSERT ON conversations
BEGIN INSERT INTO conversation_opens (conversation) VALUES (NEW.task_id); END;

CREATE TRIGGER conversation_opens_no_update BEFORE UPDATE ON conversation_opens
BEGIN SELECT RAISE(ABORT, 'conversation_opens: append-only'); END;

CREATE TRIGGER conversation_opens_no_delete BEFORE DELETE ON conversation_opens
BEGIN SELECT RAISE(ABORT, 'conversation_opens: append-only'); END;
