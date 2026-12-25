-- Version 10: what became of a proposal (spec/Canon.tla). `proposals` stays the record of what was
-- asked; what the sovereign decided and how the change reached the Canon are rows of their own.

-- Who wrote the change. The engine stamps it; no script can say it is anyone else's.
ALTER TABLE proposals ADD COLUMN author TEXT NOT NULL DEFAULT 'crew'
  CHECK (author IN ('crew', 'captain', 'human'));
-- The target as the change was made against it, a JSON string, or JSON null when there was no such
-- file. SQL NULL: the proposal is older than this column, and nobody knows.
ALTER TABLE proposals ADD COLUMN base TEXT
  CHECK (base IS NULL OR (json_valid(base) AND json_type(base) IN ('text', 'null')));

-- One decision per proposal, for good. `mark` goes into the commit that inscribes the change, so
-- the commit is known again even in a World that several ledgers share.
CREATE TABLE proposal_decisions (
  proposal    INTEGER PRIMARY KEY REFERENCES proposals (id),
  verdict     TEXT NOT NULL CHECK (verdict IN ('approved', 'rejected')),
  decided_by  TEXT NOT NULL CHECK (decided_by IN ('captain', 'human')),
  reason      TEXT CHECK (reason IS NULL OR length(reason) > 0),
  mark        TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16)))),
  at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TRIGGER proposal_decisions_no_update BEFORE UPDATE ON proposal_decisions
BEGIN SELECT RAISE(ABORT, 'proposal_decisions: a decision is final'); END;

CREATE TRIGGER proposal_decisions_no_delete BEFORE DELETE ON proposal_decisions
BEGIN SELECT RAISE(ABORT, 'proposal_decisions: append-only'); END;

-- Canon.tla Approve: HumanApprovesPhilosophy and NoSelfApproval, whoever writes the row.
CREATE TRIGGER proposal_decisions_sovereign BEFORE INSERT ON proposal_decisions
WHEN NEW.verdict = 'approved' AND NEW.decided_by <> 'human'
  AND EXISTS (SELECT 1 FROM proposals WHERE id = NEW.proposal AND sovereign = 1)
BEGIN SELECT RAISE(ABORT, 'proposal_decisions: Philosophy and the Vision change only with the sovereign''s approval'); END;

CREATE TRIGGER proposal_decisions_not_by_author BEFORE INSERT ON proposal_decisions
WHEN NEW.verdict = 'approved'
  AND EXISTS (SELECT 1 FROM proposals WHERE id = NEW.proposal AND author = NEW.decided_by)
BEGIN SELECT RAISE(ABORT, 'proposal_decisions: nobody approves their own proposal'); END;

-- A creation's base is known without the column: it was only accepted because no such file was there.
CREATE TRIGGER proposal_decisions_base_known BEFORE INSERT ON proposal_decisions
WHEN NEW.verdict = 'approved'
  AND EXISTS (SELECT 1 FROM proposals
              WHERE id = NEW.proposal AND base IS NULL AND json_extract(change, '$.op') <> 'create')
BEGIN SELECT RAISE(ABORT, 'proposal_decisions: the text this change was made against was not kept, so it cannot be applied safely'); END;

-- The road from an approval to the Canon. `begun`: these files (path to SHA-256 of what they will
-- hold) are about to be written. `applied`: they are in commit `commit_id`. `refused`: the change
-- no longer fits, for good. `failed`: it could not be written this time.
CREATE TABLE inscriptions (
  id         INTEGER PRIMARY KEY,
  proposal   INTEGER NOT NULL REFERENCES proposals (id),
  state      TEXT NOT NULL CHECK (state IN ('begun', 'applied', 'refused', 'failed')),
  files      TEXT CHECK (files IS NULL OR json_valid(files)),
  commit_id  TEXT,
  error      TEXT,
  at         TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  CHECK ((state = 'begun') = (files IS NOT NULL)),
  CHECK ((state = 'applied') = (commit_id IS NOT NULL)),
  CHECK ((state IN ('refused', 'failed')) = (error IS NOT NULL))
);
CREATE INDEX inscriptions_by_proposal ON inscriptions (proposal, id);

CREATE TRIGGER inscriptions_no_update BEFORE UPDATE ON inscriptions
BEGIN SELECT RAISE(ABORT, 'inscriptions: append-only'); END;

CREATE TRIGGER inscriptions_no_delete BEFORE DELETE ON inscriptions
BEGIN SELECT RAISE(ABORT, 'inscriptions: append-only'); END;

CREATE TRIGGER inscriptions_of_approved BEFORE INSERT ON inscriptions
WHEN NOT EXISTS (SELECT 1 FROM proposal_decisions
                 WHERE proposal = NEW.proposal AND verdict = 'approved')
BEGIN SELECT RAISE(ABORT, 'inscriptions: only an approved proposal is inscribed'); END;

CREATE TRIGGER inscriptions_end_once BEFORE INSERT ON inscriptions
WHEN EXISTS (SELECT 1 FROM inscriptions
             WHERE proposal = NEW.proposal AND state IN ('applied', 'refused'))
BEGIN SELECT RAISE(ABORT, 'inscriptions: this proposal has ended'); END;

CREATE TRIGGER inscriptions_begin_first BEFORE INSERT ON inscriptions
WHEN NEW.state = 'applied'
  AND NOT EXISTS (SELECT 1 FROM inscriptions WHERE proposal = NEW.proposal AND state = 'begun')
BEGIN SELECT RAISE(ABORT, 'inscriptions: nothing is applied that was not begun'); END;

-- A change may be talked over before it is decided, as a petition may (Conversation.tla `Say`):
-- talking about it leaves it open. `talk.about` stays the petition a message is about.
ALTER TABLE talk ADD COLUMN proposal INTEGER REFERENCES proposals (id)
  CHECK (proposal IS NULL OR (kind = 'said' AND about IS NULL));
