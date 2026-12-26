-- Version 27: what a talk settled, passed on to a crew at work (spec/PassedOn.tla). A word may now be
-- sent by the sovereign's pick on a card. What such a word holds of theirs, from which message, and
-- what Theseus added, is what the card showed: `tells` of the option they chose.

-- The card whose pick sent it; NULL: they typed it to the crew themselves.
ALTER TABLE words ADD COLUMN card INTEGER REFERENCES action_choices (offer);

-- PassedOn.tla SentOnce.
CREATE UNIQUE INDEX words_sent_once ON words (card) WHERE card IS NOT NULL;

-- PassedOn.tla OnlyByAPick, whoever writes: to the work that the card named, and before it is written
-- down what came of the pick.
CREATE TRIGGER words_sent_by_a_pick BEFORE INSERT ON words
WHEN NEW.card IS NOT NULL AND NOT EXISTS (
  SELECT 1 FROM action_offers o JOIN action_choices c ON c.offer = o.id
  WHERE o.id = NEW.card AND c.option IS NOT NULL
    AND json_extract(o.options, '$[' || c.option || '].tells.task') = NEW.task_id
    AND NOT EXISTS (SELECT 1 FROM action_outcomes WHERE offer = NEW.card))
BEGIN SELECT RAISE(ABORT, 'words: only what the sovereign picked on a card is passed on'); END;
