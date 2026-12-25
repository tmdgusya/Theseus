-- Version 25: what the sovereign says to a crew at work (spec/Words.tla). A word is on record before
-- anybody hears it. A run hears each word to its work, or to the work it is part of or tries again,
-- once and in order. When work ends and no crew spoke after a word, the commit that ends it says the
-- word to Theseus instead (`talk.word`). And what they stopped starts again only by their own pick.

CREATE TABLE words (
  id       INTEGER PRIMARY KEY,
  task_id  INTEGER NOT NULL REFERENCES tasks (id),
  text     TEXT NOT NULL CHECK (length(text) > 0),
  -- what of it they pasted: a list of strings
  pasted   TEXT NOT NULL DEFAULT '[]' CHECK (json_type(pasted) = 'array'),
  at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX words_by_task ON words (task_id, id);

CREATE TRIGGER words_no_update BEFORE UPDATE ON words
BEGIN SELECT RAISE(ABORT, 'words: what was said stays; say something new'); END;

CREATE TRIGGER words_no_delete BEFORE DELETE ON words
BEGIN SELECT RAISE(ABORT, 'words: append-only'); END;

-- Words.tla Say: only while a crew may still hear it.
CREATE TRIGGER words_reach_a_crew BEFORE INSERT ON words
WHEN NOT EXISTS (SELECT 1 FROM tasks WHERE id = NEW.task_id AND status = 'active')
  OR EXISTS (SELECT 1 FROM conversations WHERE task_id = NEW.task_id)
  OR EXISTS (SELECT 1 FROM stops WHERE task_id = NEW.task_id)
BEGIN SELECT RAISE(ABORT, 'words: no crew can hear this any more'); END;

-- `entry`: where it stands in the transcript of the run that heard it.
CREATE TABLE heard (
  word    INTEGER NOT NULL REFERENCES words (id),
  run_id  INTEGER NOT NULL REFERENCES runs (id),
  entry   INTEGER NOT NULL REFERENCES session_entries (id),
  at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  PRIMARY KEY (word, run_id)
) WITHOUT ROWID;
CREATE INDEX heard_by_run ON heard (run_id, word);

CREATE TRIGGER heard_no_update BEFORE UPDATE ON heard
BEGIN SELECT RAISE(ABORT, 'heard: append-only'); END;

CREATE TRIGGER heard_no_delete BEFORE DELETE ON heard
BEGIN SELECT RAISE(ABORT, 'heard: append-only'); END;

-- Words.tla HeardOnceInOrder and OnlyItsWork, whoever writes. A run on the next model goes on from the
-- transcript of the run before it, and so has heard what that one heard.
CREATE TRIGGER heard_once_in_order BEFORE INSERT ON heard
WHEN NOT EXISTS (SELECT 1 FROM session_entries WHERE id = NEW.entry AND run_id = NEW.run_id)
  OR EXISTS (
    WITH RECURSIVE trunk (id) AS (
      SELECT NEW.run_id UNION SELECT r.retry_of FROM trunk JOIN runs r USING (id)
      WHERE r.retry_of IS NOT NULL)
    SELECT 1 FROM trunk JOIN heard h ON h.run_id = trunk.id WHERE h.word >= NEW.word)
  OR NOT EXISTS (
    WITH RECURSIVE line (id) AS (
      SELECT task_id FROM runs WHERE id = NEW.run_id
      UNION SELECT coalesce((SELECT of FROM tries WHERE task_id = t.id), t.parent)
      FROM line JOIN tasks t USING (id)
      WHERE EXISTS (SELECT 1 FROM tries WHERE task_id = t.id) OR t.parent IS NOT NULL)
    SELECT 1 FROM line JOIN words w ON w.task_id = line.id WHERE w.id = NEW.word)
BEGIN SELECT RAISE(ABORT, 'heard: a run hears what is said to its work, once and in order'); END;

-- Words.tla Answered: a crew spoke after it heard the word, in its own words or by its report.
CREATE VIEW answered_words (word) AS
  WITH RECURSIVE after (word, run_id, entry) AS (
    SELECT word, run_id, entry FROM heard
    UNION SELECT a.word, r.id, a.entry FROM after a JOIN runs r ON r.retry_of = a.run_id)
  SELECT DISTINCT a.word FROM after a
  JOIN session_entries e ON e.run_id = a.run_id AND e.id > a.entry
  WHERE CASE e.kind
    WHEN 'end' THEN json_extract(e.body, '$.value.report') IS NOT NULL
    ELSE json_extract(e.body, '$.role') = 'assistant' AND EXISTS (
      SELECT 1 FROM json_each(e.body, '$.content') c
      WHERE json_extract(c.value, '$.type') = 'text'
        AND trim(json_extract(c.value, '$.text'), char(9, 10, 13, 32)) <> '')
  END;

-- The word this message was, when no crew answered it.
ALTER TABLE talk ADD COLUMN word INTEGER REFERENCES words (id)
  CHECK (word IS NULL OR work IS NOT NULL);
CREATE UNIQUE INDEX talk_passes_on_once ON talk (word) WHERE word IS NOT NULL;

-- What was said to work that is over by now, that no crew answered and Theseus did not get.
CREATE VIEW words_left (word, task_id) AS
  SELECT w.id, w.task_id FROM words w JOIN tasks t ON t.id = w.task_id
  WHERE t.status NOT IN ('proposed', 'active')
    AND w.id NOT IN (SELECT word FROM answered_words)
    AND w.id NOT IN (SELECT word FROM talk WHERE word IS NOT NULL);

CREATE TRIGGER talk_keeps_what_was_pasted AFTER INSERT ON talk WHEN NEW.word IS NOT NULL
BEGIN
  INSERT INTO pasted (message, words)
  SELECT NEW.id, p.value FROM words w JOIN json_each(w.pasted) p WHERE w.id = NEW.word;
END;

-- Words.tla Settle.
CREATE TRIGGER words_unanswered_go_to_theseus AFTER UPDATE OF status ON tasks
WHEN NEW.status NOT IN ('proposed', 'active')
  AND EXISTS (SELECT 1 FROM words WHERE task_id = NEW.id)
BEGIN
  INSERT INTO talk (conversation, kind, text, work, word)
  SELECT o.conversation, 'said', w.text, w.task_id, w.id
  FROM words w JOIN conversation_opens o ON o.id = (SELECT max(id) FROM conversation_opens)
  WHERE w.task_id = NEW.id AND w.id IN (SELECT word FROM words_left)
  ORDER BY w.id;
END;

-- Words.tla Open: work may end where nobody ever talked with Theseus (`theseus run`).
CREATE TRIGGER words_wait_for_a_talk AFTER INSERT ON conversation_opens
WHEN EXISTS (SELECT 1 FROM words)
BEGIN
  INSERT INTO talk (conversation, kind, text, work, word)
  SELECT NEW.conversation, 'said', w.text, w.task_id, w.id
  FROM words w WHERE w.id IN (SELECT word FROM words_left)
  ORDER BY w.id;
END;

-- An offer with the title of work in the same talk that the sovereign had stopped: the one of that
-- title that was started last (Conversation.tla TwinStopped).
CREATE TABLE offers_again (
  task_id  INTEGER PRIMARY KEY REFERENCES tasks (id),
  of       INTEGER NOT NULL REFERENCES stops (task_id)
);

CREATE TRIGGER offers_again_no_update BEFORE UPDATE ON offers_again
BEGIN SELECT RAISE(ABORT, 'offers_again: append-only'); END;

CREATE TRIGGER offers_again_no_delete BEFORE DELETE ON offers_again
BEGIN SELECT RAISE(ABORT, 'offers_again: append-only'); END;

-- Conversation.tla BringsBack: offers that may bring back work the sovereign stopped. They answer a
-- message about it, or about a part of it, have its title, or took the place of such an offer.
CREATE VIEW offers_of_stopped_work (task_id) AS
  WITH RECURSIVE
    line (task_id, run_id) AS (
      SELECT t.id, c.run_id FROM tasks t JOIN conversations v ON v.task_id = t.parent
        JOIN run_calls c ON c.execution_id = t.created_by_execution
        WHERE t.status = 'proposed'
      UNION SELECT l.task_id, r.retry_of FROM line l JOIN runs r ON r.id = l.run_id
        WHERE r.retry_of IS NOT NULL),
    about (task_id, work) AS (
      SELECT l.task_id, m.work FROM line l JOIN replies p ON p.run_id = l.run_id
        JOIN talk m ON m.id = p.message WHERE m.work IS NOT NULL
      UNION SELECT a.task_id, t.parent FROM about a JOIN tasks t ON t.id = a.work
        WHERE t.parent IS NOT NULL),
    back (task_id) AS (
      SELECT a.task_id FROM about a JOIN stops s ON s.task_id = a.work
      UNION SELECT task_id FROM offers_again
      UNION SELECT r.by FROM back b JOIN replaced_offers r ON r.task_id = b.task_id)
  SELECT task_id FROM back;

-- Conversation.tla StoppedNeedsAPick.
CREATE TRIGGER talk_standing_not_after_a_stop BEFORE INSERT ON talk
WHEN NEW.standing IS NOT NULL
  AND NEW.offer IN (SELECT task_id FROM offers_of_stopped_work)
BEGIN SELECT RAISE(ABORT, 'talk: the sovereign stopped this work, so only they start it again'); END;
