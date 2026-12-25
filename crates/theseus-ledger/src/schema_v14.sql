-- Version 14: what was agreed about a piece of work, written down with its Task (spec/Briefing.tla).
-- Its card shows these lines, and every crew at the work is told them. A Task from before has none.

-- `said_in`: the message these words are quoted from; NULL: Theseus added the line, or, for a part
-- that a crew split off, that crew did.
CREATE TABLE brief_lines (
  task_id  INTEGER NOT NULL REFERENCES tasks (id),
  number   INTEGER NOT NULL CHECK (number >= 1),
  words    TEXT NOT NULL CHECK (length(trim(words)) > 0),
  said_in  INTEGER REFERENCES talk (id),
  PRIMARY KEY (task_id, number)
);

CREATE TRIGGER brief_lines_no_update BEFORE UPDATE ON brief_lines
BEGIN SELECT RAISE(ABORT, 'brief_lines: append-only'); END;

CREATE TRIGGER brief_lines_no_delete BEFORE DELETE ON brief_lines
BEGIN SELECT RAISE(ABORT, 'brief_lines: append-only'); END;

-- Briefing.tla BriefIsFinal: a line joins its Task in the commit that makes it, never later.
CREATE TRIGGER brief_lines_with_the_task BEFORE INSERT ON brief_lines
WHEN EXISTS (SELECT 1 FROM tasks WHERE id > NEW.task_id)
  OR NOT EXISTS (SELECT 1 FROM tasks WHERE id = NEW.task_id AND status = 'proposed')
  OR EXISTS (SELECT 1 FROM runs WHERE task_id = NEW.task_id)
BEGIN SELECT RAISE(ABORT, 'brief_lines: a brief is made together with its Task'); END;

-- Briefing.tla OnlyTheirWords: a quote is from the sovereign, in the talk that offers the work.
CREATE TRIGGER brief_lines_their_words BEFORE INSERT ON brief_lines
WHEN NEW.said_in IS NOT NULL AND NOT EXISTS (
  SELECT 1 FROM talk m JOIN tasks t ON t.parent = m.conversation
  WHERE m.id = NEW.said_in AND m.kind = 'said' AND t.id = NEW.task_id)
BEGIN SELECT RAISE(ABORT, 'brief_lines: only what was said in this talk is quoted'); END;
