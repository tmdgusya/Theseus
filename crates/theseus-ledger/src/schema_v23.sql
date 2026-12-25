-- Version 23: talking about a piece of work (spec/Conversation.tla Say). The crew is not told: it goes
-- on with what was agreed, and Theseus answers with that work in view.
ALTER TABLE talk ADD COLUMN work INTEGER REFERENCES tasks (id)
  CHECK (work IS NULL OR (kind = 'said' AND about IS NULL AND proposal IS NULL));
CREATE INDEX talk_by_work ON talk (work) WHERE work IS NOT NULL;
