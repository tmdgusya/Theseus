-- Version 5: conversations (spec/Conversation.tla). A conversation is a standing Task and the log
-- of what was said in it. Each message is answered by runs of that Task: the first is named in
-- `replies`, and a retry down the model chain follows it by `runs.retry_of`.

CREATE TABLE conversations (
  task_id  INTEGER PRIMARY KEY REFERENCES tasks (id)
);

CREATE TRIGGER conversations_no_update BEFORE UPDATE ON conversations
BEGIN SELECT RAISE(ABORT, 'conversations: append-only'); END;

CREATE TRIGGER conversations_no_delete BEFORE DELETE ON conversations
BEGIN SELECT RAISE(ABORT, 'conversations: append-only'); END;

-- The log. `said`: the sovereign's words, `about` an open petition or nothing. The others are
-- about `offer`, a Task proposed in this conversation. `started` and `not_yet`: what the
-- sovereign decided about it. `ended`: its work ended, `text` being the Task's status then.
CREATE TABLE talk (
  id            INTEGER PRIMARY KEY,
  conversation  INTEGER NOT NULL REFERENCES conversations (task_id),
  kind          TEXT NOT NULL CHECK (kind IN ('said', 'started', 'not_yet', 'ended')),
  text          TEXT CHECK (text IS NULL OR length(text) > 0),
  about         INTEGER REFERENCES petitions (id),
  offer         INTEGER REFERENCES tasks (id),
  at            TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  CHECK ((kind = 'said') = (offer IS NULL)),
  CHECK (kind = 'said' OR about IS NULL),
  CHECK ((kind IN ('said', 'ended')) = (text IS NOT NULL))
);
CREATE INDEX talk_by_conversation ON talk (conversation, id);
-- Conversation.tla NoWorkUnasked: an offer is started at most once.
CREATE UNIQUE INDEX talk_started_once ON talk (offer) WHERE kind = 'started';

CREATE TRIGGER talk_no_update BEFORE UPDATE ON talk
BEGIN SELECT RAISE(ABORT, 'talk: what was said stays; say something new'); END;

CREATE TRIGGER talk_no_delete BEFORE DELETE ON talk
BEGIN SELECT RAISE(ABORT, 'talk: append-only'); END;

CREATE TRIGGER talk_decides_open_offers BEFORE INSERT ON talk
WHEN NEW.kind IN ('started', 'not_yet') AND NOT EXISTS (
  SELECT 1 FROM tasks WHERE id = NEW.offer AND parent = NEW.conversation AND status = 'proposed')
BEGIN SELECT RAISE(ABORT, 'talk: only a Task offered in this conversation and not started yet can be decided'); END;

-- Starting an offer makes its Task active, in the same commit.
CREATE TRIGGER talk_start_activates AFTER INSERT ON talk
WHEN NEW.kind = 'started'
BEGIN UPDATE tasks SET status = 'active' WHERE id = NEW.offer; END;

-- The first run that answers a message.
CREATE TABLE replies (
  message  INTEGER PRIMARY KEY REFERENCES talk (id),
  run_id   INTEGER NOT NULL UNIQUE REFERENCES runs (id)
);

CREATE TRIGGER replies_no_update BEFORE UPDATE ON replies
BEGIN SELECT RAISE(ABORT, 'replies: append-only'); END;

CREATE TRIGGER replies_no_delete BEFORE DELETE ON replies
BEGIN SELECT RAISE(ABORT, 'replies: append-only'); END;

-- Conversation.tla ReplyStart: the oldest message without a reply, and only once no other
-- reply of the conversation is open.
CREATE TRIGGER replies_in_order BEFORE INSERT ON replies
WHEN NOT EXISTS (
    SELECT 1 FROM talk m JOIN runs r ON r.id = NEW.run_id
    WHERE m.id = NEW.message AND m.kind = 'said' AND r.task_id = m.conversation)
  OR EXISTS (
    SELECT 1 FROM talk m JOIN talk e ON e.conversation = m.conversation AND e.id < m.id
    WHERE m.id = NEW.message AND e.kind = 'said'
      AND NOT EXISTS (SELECT 1 FROM replies WHERE message = e.id))
  OR EXISTS (
    SELECT 1 FROM talk m JOIN runs r ON r.task_id = m.conversation
    WHERE m.id = NEW.message AND r.id <> NEW.run_id AND r.status = 'running')
BEGIN SELECT RAISE(ABORT, 'replies: messages are answered one at a time, in the order they were said'); END;

-- Conversation.tla NoWorkUnasked: whoever tries, a Task offered in a conversation is neither
-- dispatched, nor moved, nor sailed before the sovereign started it.
CREATE TRIGGER offers_wait_for_start BEFORE UPDATE OF status ON tasks
WHEN OLD.status = 'proposed' AND NEW.status <> 'proposed'
  AND EXISTS (SELECT 1 FROM conversations WHERE task_id = OLD.parent)
  AND NOT EXISTS (SELECT 1 FROM talk WHERE offer = OLD.id AND kind = 'started')
BEGIN SELECT RAISE(ABORT, 'tasks: offered in a conversation; only the sovereign starts it'); END;

CREATE TRIGGER offers_sail_only_started BEFORE INSERT ON runs
WHEN EXISTS (SELECT 1 FROM tasks t JOIN conversations c ON c.task_id = t.parent WHERE t.id = NEW.task_id)
  AND NOT EXISTS (SELECT 1 FROM talk WHERE offer = NEW.task_id AND kind = 'started')
BEGIN SELECT RAISE(ABORT, 'runs: the Task was offered in a conversation; only the sovereign starts it'); END;

-- Conversation.tla End: the commit that ends an offer's work tells the conversation.
CREATE TRIGGER offers_ended_are_told AFTER UPDATE OF status ON tasks
WHEN NEW.status NOT IN ('proposed', 'active') AND NEW.status <> OLD.status
  AND EXISTS (SELECT 1 FROM conversations WHERE task_id = NEW.parent)
BEGIN
  INSERT INTO talk (conversation, kind, text, offer) VALUES (NEW.parent, 'ended', NEW.status, NEW.id);
END;
