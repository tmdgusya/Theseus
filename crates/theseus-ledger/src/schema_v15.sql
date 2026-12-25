-- Version 15: a decision about a change to the World is the captain's as an answer to a question
-- is, so the logbook has it under the same signature (spec/Logbook.tla CaptainLogged). `/goal` is
-- approved for the sovereign, not by them, and gives no such entry.
DROP TRIGGER logbook_captain_cites_answers;
CREATE TRIGGER logbook_captain_cites_decisions BEFORE INSERT ON logbook
WHEN NEW.signer = 'captain' AND EXISTS (
  SELECT 1 FROM json_each(NEW.cites) c
  WHERE NOT EXISTS (SELECT 1 FROM petitions p WHERE c.value = 'petition/' || p.id AND p.answer IS NOT NULL)
    AND NOT EXISTS (SELECT 1 FROM proposal_decisions d WHERE c.value = 'proposal/' || d.proposal AND d.decided_by = 'human')
)
BEGIN SELECT RAISE(ABORT, 'logbook: a captain entry cites only what the sovereign decided'); END;
