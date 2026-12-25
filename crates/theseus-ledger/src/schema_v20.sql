-- Version 20: rules by the record (spec/Canon.tla HeldTo).
--
-- Work is held to a rule because this ledger has the user's pick of it, never because a page says
-- so: whoever can write a file can write that too. Here is what they picked about a page that says
-- something else than the ledger knows: a rule nobody picked here (`decided` is NULL), or one whose
-- page no longer reads as `decided`, the change that made it a rule.
--   hold    work is held to the words of the page from now on
--   leave   the page stays as it is, and holds nothing
--   restore the page is to read again as decided
--   drop    the rule holds no more
-- `hash` is of the page as it was shown (empty: there was none), and `rule` what the card said it
-- says. A pick is written down before anything follows from it, so a crash loses none.
CREATE TABLE rule_picks (
  id       INTEGER PRIMARY KEY,
  page     TEXT NOT NULL CHECK (length(page) > 0),
  hash     TEXT NOT NULL,
  decided  INTEGER REFERENCES proposals (id),
  pick     TEXT NOT NULL CHECK (pick IN ('hold', 'leave', 'restore', 'drop')),
  rule     TEXT CHECK (rule IS NULL OR json_valid(rule)),
  at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  CHECK (pick <> 'hold' OR rule IS NOT NULL),
  CHECK (pick NOT IN ('restore', 'drop') OR decided IS NOT NULL)
);

CREATE TRIGGER rule_picks_no_update BEFORE UPDATE ON rule_picks
BEGIN SELECT RAISE(ABORT, 'rule_picks: append-only'); END;

CREATE TRIGGER rule_picks_no_delete BEFORE DELETE ON rule_picks
BEGIN SELECT RAISE(ABORT, 'rule_picks: append-only'); END;
