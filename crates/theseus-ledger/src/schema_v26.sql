-- Version 26: a long conversation is answered as quickly as a short one. What is asked before each
-- answer is asked from the run upwards and through an index, not of every reply there is. Nothing
-- in a ledger from before changes, and the rule about pictures is the same.

CREATE INDEX runs_retried ON runs (retry_of) WHERE retry_of IS NOT NULL;
CREATE INDEX runs_of_task ON runs (task_id, id);

-- Pictures.tla CarriedByItsMessage.
DROP TRIGGER image_sends_own;
CREATE TRIGGER image_sends_own BEFORE INSERT ON image_sends
WHEN NEW.left_out IS NOT NULL AND EXISTS (
  WITH RECURSIVE up (id) AS (
    SELECT NEW.run_id
    UNION SELECT r.retry_of FROM runs r JOIN up ON r.id = up.id WHERE r.retry_of IS NOT NULL)
  SELECT 1 FROM up JOIN replies p ON p.run_id = up.id JOIN attachments a ON a.message = p.message
  WHERE a.id = NEW.attachment)
BEGIN SELECT RAISE(ABORT, 'image_sends: a message is not answered without its own pictures'); END;
