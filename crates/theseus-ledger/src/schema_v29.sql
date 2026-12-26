-- Version 29: the bridge speaks the user's language. What Theseus itself says and the ledger keeps
-- stays in its column in English, as it was, and stands in `words` in every language of the bridge:
-- a JSON object by language code. NULL: the text says it all, as somebody's own words do and all
-- that was written before. A card keeps the words of its buttons in the same form in `options`.
ALTER TABLE petitions ADD COLUMN words TEXT CHECK (words IS NULL OR json_valid(words));
ALTER TABLE action_outcomes ADD COLUMN words TEXT CHECK (words IS NULL OR json_valid(words));
ALTER TABLE dispatches ADD COLUMN words TEXT CHECK (words IS NULL OR json_valid(words));
ALTER TABLE inscriptions ADD COLUMN words TEXT CHECK (words IS NULL OR json_valid(words));
ALTER TABLE logbook ADD COLUMN words TEXT CHECK (words IS NULL OR json_valid(words));
ALTER TABLE command_shields ADD COLUMN words TEXT CHECK (words IS NULL OR json_valid(words));
ALTER TABLE image_sends ADD COLUMN words TEXT CHECK (words IS NULL OR json_valid(words));

DROP TRIGGER petitions_answered_once;
CREATE TRIGGER petitions_answered_once BEFORE UPDATE ON petitions
WHEN OLD.answer IS NOT NULL OR NEW.id IS NOT OLD.id OR NEW.execution_id IS NOT OLD.execution_id
  OR NEW.seq IS NOT OLD.seq OR NEW.question IS NOT OLD.question OR NEW.options IS NOT OLD.options
  OR NEW.words IS NOT OLD.words
BEGIN SELECT RAISE(ABORT, 'petitions: only an unanswered petition may be answered, once'); END;
