-- Version 8: a petition may carry the answers it can be given, for the sovereign to pick from
-- (`spec/ConversationAnswers.tla`). A JSON array of strings, NULL when it has none. Any other
-- answer may be given too.
ALTER TABLE petitions ADD COLUMN options TEXT CHECK (
  options IS NULL
  OR (json_valid(options) AND json_type(options) = 'array' AND json_array_length(options) > 1));

DROP TRIGGER petitions_answered_once;
CREATE TRIGGER petitions_answered_once BEFORE UPDATE ON petitions
WHEN OLD.answer IS NOT NULL OR NEW.id IS NOT OLD.id OR NEW.execution_id IS NOT OLD.execution_id
  OR NEW.seq IS NOT OLD.seq OR NEW.question IS NOT OLD.question OR NEW.options IS NOT OLD.options
BEGIN SELECT RAISE(ABORT, 'petitions: only an unanswered petition may be answered, once'); END;
