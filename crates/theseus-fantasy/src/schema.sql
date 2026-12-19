-- Fantasy tasks and their rehearsals (world/architecture/fantasy-tasks.md §3), kept in the ledger
-- file beside the executions they are anchored to. This runs on every open, so every statement is
-- idempotent. The rules live here, as triggers, not in caller discipline.
--
-- The ledger owns `executions` and `journal`; this file only reads them. There are no foreign keys
-- into them, so a ledger migration that rebuilds one is never blocked by a fantasy row, and the
-- triggers that read them are dropped and recreated on every open, so such a rebuild cannot leave
-- one pointing at a dropped table.

CREATE TABLE IF NOT EXISTS fantasies (
  id               TEXT PRIMARY KEY CHECK (length(id) = 64),
  dream_id         TEXT NOT NULL CHECK (length(dream_id) > 0),
  gen_execution_id INTEGER,
  kind             TEXT NOT NULL CHECK (kind IN ('journal_perturb', 'spec_cex', 'proc_boundary', 'plank_diff', 'next_task')),
  mech_level       TEXT NOT NULL,
  -- (execution_id, seq): a call of a waking execution.
  anchor_execution INTEGER NOT NULL,
  anchor_seq       INTEGER NOT NULL CHECK (anchor_seq >= 1),
  canon_commit     TEXT,
  ledger_seq_hi    INTEGER NOT NULL CHECK (ledger_seq_hi >= anchor_execution),
  generator_hash   TEXT NOT NULL,
  seed             INTEGER NOT NULL CHECK (seed >= 0),
  fixture_ref      TEXT NOT NULL CHECK (json_valid(fixture_ref)),
  oracle_kind      TEXT NOT NULL CHECK (oracle_kind IN ('test', 'tlc', 'journal_invariant', 'diff', 'query')),
  oracle_hash      TEXT NOT NULL,
  reference_exec   INTEGER,
  admit_checks     TEXT CHECK (admit_checks IS NULL OR json_valid(admit_checks)),
  status           TEXT NOT NULL CHECK (status IN ('born', 'admitted', 'rejected', 'retired')),
  retired_reason   TEXT CHECK (retired_reason IS NULL OR retired_reason IN ('saturated', 'stale', 'orphaned')),
  superseded_by    TEXT REFERENCES fantasies (id),
  CHECK (mech_level = CASE kind WHEN 'journal_perturb' THEN 'M0' WHEN 'spec_cex' THEN 'M0'
                                WHEN 'next_task' THEN 'M2' ELSE 'M1' END),
  CHECK ((status = 'born') = (admit_checks IS NULL)),
  CHECK (status <> 'born' OR reference_exec IS NULL),
  CHECK ((status = 'retired') = (retired_reason IS NOT NULL)),
  CHECK (superseded_by IS NULL OR retired_reason = 'stale')
);

-- An attempt: a dream execution bound to the fantasy it practiced, graded by that fantasy's oracle.
CREATE TABLE IF NOT EXISTS rehearsals (
  fantasy_id   TEXT NOT NULL REFERENCES fantasies (id),
  candidate_id TEXT NOT NULL CHECK (length(candidate_id) > 0),
  execution_id INTEGER NOT NULL UNIQUE,
  verdict      TEXT NOT NULL CHECK (verdict IN ('pass', 'fail')),
  oracle_hash  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS rehearsals_by_fantasy ON rehearsals (fantasy_id);

-- AnchorIsReal: a fantasy is born anchored to a recorded call of a waking execution. A dream or
-- gate execution, a practice run included, is never an anchor: no fantasy of a fantasy.
DROP TRIGGER IF EXISTS fantasies_anchor_is_real;
CREATE TRIGGER fantasies_anchor_is_real BEFORE INSERT ON fantasies
WHEN NOT EXISTS (
  SELECT 1 FROM executions e JOIN journal j ON j.execution_id = e.id
  WHERE e.id = NEW.anchor_execution AND j.seq = NEW.anchor_seq AND e.origin = 'waking'
)
BEGIN SELECT RAISE(ABORT, 'fantasies: the anchor must be a recorded call of a waking execution (AnchorIsReal)'); END;

DROP TRIGGER IF EXISTS fantasies_born_bare;
CREATE TRIGGER fantasies_born_bare BEFORE INSERT ON fantasies
WHEN NEW.status <> 'born'
BEGIN SELECT RAISE(ABORT, 'fantasies: a fantasy is born; admission is a later step'); END;

-- LineageAppendOnly: what a fantasy poses and what grades it never change.
DROP TRIGGER IF EXISTS fantasies_frozen;
CREATE TRIGGER fantasies_frozen BEFORE UPDATE ON fantasies
WHEN NEW.id IS NOT OLD.id OR NEW.dream_id IS NOT OLD.dream_id
  OR NEW.gen_execution_id IS NOT OLD.gen_execution_id OR NEW.kind IS NOT OLD.kind
  OR NEW.mech_level IS NOT OLD.mech_level OR NEW.anchor_execution IS NOT OLD.anchor_execution
  OR NEW.anchor_seq IS NOT OLD.anchor_seq OR NEW.canon_commit IS NOT OLD.canon_commit
  OR NEW.ledger_seq_hi IS NOT OLD.ledger_seq_hi OR NEW.generator_hash IS NOT OLD.generator_hash
  OR NEW.seed IS NOT OLD.seed OR NEW.fixture_ref IS NOT OLD.fixture_ref
  OR NEW.oracle_kind IS NOT OLD.oracle_kind OR NEW.oracle_hash IS NOT OLD.oracle_hash
BEGIN SELECT RAISE(ABORT, 'fantasies: what a fantasy poses and what grades it never change (LineageAppendOnly)'); END;

-- The lifetime (§5): born → admitted | rejected once, admitted → retired once. Admission writes the
-- checks; retirement leaves them as they were. An update that touches none of these columns is
-- the frozen trigger's to judge.
DROP TRIGGER IF EXISTS fantasies_lifetime;
CREATE TRIGGER fantasies_lifetime BEFORE UPDATE ON fantasies
WHEN NOT (
  (OLD.status = 'born' AND NEW.status IN ('admitted', 'rejected'))
  OR (OLD.status = 'admitted' AND NEW.status = 'retired'
      AND NEW.admit_checks IS OLD.admit_checks AND NEW.reference_exec IS OLD.reference_exec)
  OR (NEW.status IS OLD.status AND NEW.reference_exec IS OLD.reference_exec
      AND NEW.admit_checks IS OLD.admit_checks AND NEW.retired_reason IS OLD.retired_reason
      AND NEW.superseded_by IS OLD.superseded_by)
)
BEGIN SELECT RAISE(ABORT, 'fantasies: a fantasy goes born → admitted | rejected and admitted → retired, once each'); END;

-- AdmittedDiscriminates: only a fantasy that passed every admit check, discrimination included,
-- with a reference run on record, is admitted.
DROP TRIGGER IF EXISTS fantasies_admitted_discriminates;
CREATE TRIGGER fantasies_admitted_discriminates BEFORE UPDATE ON fantasies
WHEN NEW.status = 'admitted' AND OLD.status = 'born' AND (
  NEW.reference_exec IS NULL
  OR EXISTS (SELECT 1 FROM json_each(NEW.admit_checks) WHERE json_extract(value, '$.result') IS NOT 'pass')
  OR NOT EXISTS (SELECT 1 FROM json_each(NEW.admit_checks)
                 WHERE json_extract(value, '$.name') = 'discriminates' AND json_extract(value, '$.result') = 'pass')
)
BEGIN SELECT RAISE(ABORT, 'fantasies: only a fantasy whose oracle discriminates and that passed every admit check is admitted (AdmittedDiscriminates)'); END;

DROP TRIGGER IF EXISTS fantasies_no_delete;
CREATE TRIGGER fantasies_no_delete BEFORE DELETE ON fantasies
BEGIN SELECT RAISE(ABORT, 'fantasies: append-only; a stillborn fantasy stays as rejected'); END;

-- AttemptOnlyAdmitted, and an attempt is a dream execution graded by the fantasy's own oracle.
DROP TRIGGER IF EXISTS rehearsals_attempt_only_admitted;
CREATE TRIGGER rehearsals_attempt_only_admitted BEFORE INSERT ON rehearsals
WHEN (SELECT status FROM fantasies WHERE id = NEW.fantasy_id) IS NOT 'admitted'
BEGIN SELECT RAISE(ABORT, 'rehearsals: only an admitted fantasy is attempted (AttemptOnlyAdmitted)'); END;

DROP TRIGGER IF EXISTS rehearsals_attempt_is_dream;
CREATE TRIGGER rehearsals_attempt_is_dream BEFORE INSERT ON rehearsals
WHEN (SELECT origin FROM executions WHERE id = NEW.execution_id) IS NOT 'dream'
BEGIN SELECT RAISE(ABORT, 'rehearsals: an attempt is a dream execution'); END;

DROP TRIGGER IF EXISTS rehearsals_own_oracle;
CREATE TRIGGER rehearsals_own_oracle BEFORE INSERT ON rehearsals
WHEN NEW.oracle_hash IS NOT (SELECT oracle_hash FROM fantasies WHERE id = NEW.fantasy_id)
BEGIN SELECT RAISE(ABORT, 'rehearsals: an attempt is graded by its fantasy''s own oracle'); END;

DROP TRIGGER IF EXISTS rehearsals_no_update;
CREATE TRIGGER rehearsals_no_update BEFORE UPDATE ON rehearsals
BEGIN SELECT RAISE(ABORT, 'rehearsals: append-only'); END;

DROP TRIGGER IF EXISTS rehearsals_no_delete;
CREATE TRIGGER rehearsals_no_delete BEFORE DELETE ON rehearsals
BEGIN SELECT RAISE(ABORT, 'rehearsals: append-only'); END;

-- An attempt at a real failure case: a dream execution graded on a waking execution's own record,
-- through the effect that really failed. Practice material beside fantasies; never one of them.
CREATE TABLE IF NOT EXISTS real_rehearsals (
  anchor_execution INTEGER NOT NULL,
  anchor_seq       INTEGER NOT NULL CHECK (anchor_seq >= 1),
  candidate_id     TEXT NOT NULL CHECK (length(candidate_id) > 0),
  execution_id     INTEGER NOT NULL UNIQUE,
  verdict          TEXT NOT NULL CHECK (verdict IN ('pass', 'fail')),
  oracle_hash      TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS real_rehearsals_by_anchor ON real_rehearsals (anchor_execution, anchor_seq);

DROP TRIGGER IF EXISTS real_rehearsals_case_is_real;
CREATE TRIGGER real_rehearsals_case_is_real BEFORE INSERT ON real_rehearsals
WHEN NOT EXISTS (
  SELECT 1 FROM executions e JOIN journal j ON j.execution_id = e.id
  WHERE e.id = NEW.anchor_execution AND j.seq = NEW.anchor_seq AND e.origin = 'waking'
)
BEGIN SELECT RAISE(ABORT, 'real_rehearsals: a real failure case is a recorded call of a waking execution'); END;

DROP TRIGGER IF EXISTS real_rehearsals_attempt_is_dream;
CREATE TRIGGER real_rehearsals_attempt_is_dream BEFORE INSERT ON real_rehearsals
WHEN (SELECT origin FROM executions WHERE id = NEW.execution_id) IS NOT 'dream'
BEGIN SELECT RAISE(ABORT, 'real_rehearsals: an attempt is a dream execution'); END;

DROP TRIGGER IF EXISTS real_rehearsals_no_update;
CREATE TRIGGER real_rehearsals_no_update BEFORE UPDATE ON real_rehearsals
BEGIN SELECT RAISE(ABORT, 'real_rehearsals: append-only'); END;

DROP TRIGGER IF EXISTS real_rehearsals_no_delete;
CREATE TRIGGER real_rehearsals_no_delete BEFORE DELETE ON real_rehearsals
BEGIN SELECT RAISE(ABORT, 'real_rehearsals: append-only'); END;
