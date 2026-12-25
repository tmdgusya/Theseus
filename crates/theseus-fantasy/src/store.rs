//! The `fantasies` and `rehearsals` tables, in the ledger file, on a connection of their own.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use theseus_ledger::{ExecutionId, Ledger};

use crate::guard::{Material, PracticeEvidence, Refusal};
use crate::model::{AdmitCheck, Anchor, Birth, FantasyId, FantasyRecord, RetireReason, Status};
use crate::{Error, Result};

const SCHEMA: &str = include_str!("schema.sql");

/// The run id every practice run carries: the `dream/` id space, then the fantasy it practiced.
pub(crate) fn practice_run_id(fantasy: &FantasyId) -> String {
    format!("dream/{fantasy}")
}

/// The run id of a practice run on a real failure case: `dream/real/exec/N#SEQ`.
pub(crate) fn real_run_id(anchor: &Anchor) -> String {
    format!("dream/real/{anchor}")
}

pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens the ledger at `path` (migrating it first, so `executions` and `journal` exist), then
    /// brings the fantasy tables and their triggers up to date. Safe to run any number of times.
    pub fn open(path: &Path) -> Result<Store> {
        drop(Ledger::open(path)?);
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        let store = Store { conn };
        let tx = store.write()?;
        tx.execute_batch(SCHEMA)?;
        tx.commit()?;
        Ok(store)
    }

    /// The tables at `path` for a caller that only reads: nothing is created or migrated. `None`
    /// when there are none.
    pub fn open_read_only(path: &Path) -> Result<Option<Store>> {
        let conn = theseus_ledger::read_only_with(path, "fantasies")?;
        Ok(conn.map(|conn| Store { conn }))
    }

    fn write(&self) -> Result<Transaction<'_>> {
        Ok(Transaction::new_unchecked(
            &self.conn,
            TransactionBehavior::Immediate,
        )?)
    }

    /// The newest execution in the ledger: the snapshot a dream pins when it falls asleep.
    pub fn snapshot(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT coalesce(max(id), 0) FROM executions", [], |r| {
                r.get(0)
            })?)
    }

    /// Records a newborn fantasy. The same content born again (another dream, another seed)
    /// returns the fantasy already recorded, in whatever state it reached.
    pub(crate) fn insert(&self, b: &Birth) -> Result<FantasyRecord> {
        if b.id != b.content_id() {
            return Err(Error::Invalid(format!(
                "{} does not hash to its content",
                b.id
            )));
        }
        let tx = self.write()?;
        if let Some(recorded) = self.get(&b.id)? {
            return Ok(recorded);
        }
        tx.execute(
            "INSERT INTO fantasies (id, dream_id, gen_execution_id, kind, mech_level,
               anchor_execution, anchor_seq, canon_commit, ledger_seq_hi, generator_hash, seed,
               fixture_ref, oracle_kind, oracle_hash, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 'born')",
            params![
                b.id.as_str(),
                b.dream_id,
                b.gen_execution_id.map(|e| e.0),
                b.kind.as_str(),
                b.kind.mech_level().as_str(),
                b.anchor.execution.0,
                b.anchor.seq,
                b.canon_commit,
                b.ledger_seq_hi,
                b.generator_hash,
                b.seed,
                crate::model::canonical(&b.fixture_ref),
                b.oracle_kind.as_str(),
                b.oracle_hash,
            ],
        )?;
        tx.commit()?;
        self.get(&b.id)?
            .ok_or_else(|| Error::Invalid(format!("{} vanished after insert", b.id)))
    }

    pub fn get(&self, id: &FantasyId) -> Result<Option<FantasyRecord>> {
        self.conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM fantasies WHERE id = ?1"),
                [id.as_str()],
                |row| Ok(record(row)),
            )
            .optional()?
            .transpose()
    }

    /// Every fantasy, in the order they were born.
    pub fn fantasies(&self) -> Result<Vec<FantasyRecord>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {COLUMNS} FROM fantasies ORDER BY rowid"))?;
        let rows = stmt.query_map([], |row| Ok(record(row)))?;
        rows.map(|r| r?).collect()
    }

    /// Ends a fantasy's birth: admitted or rejected, with the checks that decided it.
    pub(crate) fn settle(
        &self,
        id: &FantasyId,
        status: Status,
        reference: Option<ExecutionId>,
        checks: &[AdmitCheck],
    ) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE fantasies SET status = ?2, reference_exec = ?3, admit_checks = ?4
             WHERE id = ?1 AND status = 'born'",
            params![
                id.as_str(),
                status.as_str(),
                reference.map(|e| e.0),
                serde_json::to_string(checks)?,
            ],
        )?;
        expect_one(n, || format!("{id} is not born"))
    }

    /// Retires an admitted fantasy. `superseded_by` only with [`RetireReason::Stale`].
    pub fn retire(
        &self,
        id: &FantasyId,
        reason: RetireReason,
        superseded_by: Option<&FantasyId>,
    ) -> Result<()> {
        let tx = self.write()?;
        let status = status_of(&tx, id)?;
        if status != Status::Admitted {
            return Err(Refusal::NotAdmitted {
                fantasy: id.clone(),
                status,
            }
            .into());
        }
        tx.execute(
            "UPDATE fantasies SET status = 'retired', retired_reason = ?2, superseded_by = ?3
             WHERE id = ?1",
            params![
                id.as_str(),
                reason.as_str(),
                superseded_by.map(FantasyId::as_str)
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Binds an attempt to its fantasy, checking in the same transaction that the fantasy is
    /// still admitted.
    pub(crate) fn record_rehearsal(&self, e: &PracticeEvidence) -> Result<()> {
        let tx = self.write()?;
        let Material::Fantasy(fantasy) = &e.material else {
            return Err(Error::Invalid(format!(
                "{}: {} is not a fantasy",
                e.execution, e.material
            )));
        };
        let status = status_of(&tx, fantasy)?;
        if status != Status::Admitted {
            return Err(Refusal::NotAdmitted {
                fantasy: fantasy.clone(),
                status,
            }
            .into());
        }
        tx.execute(
            "INSERT INTO rehearsals (fantasy_id, candidate_id, execution_id, verdict, oracle_hash)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                fantasy.as_str(),
                e.candidate,
                e.execution.0,
                e.verdict.as_str(),
                e.oracle_hash
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Binds an attempt to the real failure case it practiced.
    pub(crate) fn record_real_rehearsal(&self, e: &PracticeEvidence) -> Result<()> {
        let Material::Real(anchor) = &e.material else {
            return Err(Error::Invalid(format!(
                "{}: {} is not a real failure case",
                e.execution, e.material
            )));
        };
        self.conn.execute(
            "INSERT INTO real_rehearsals (anchor_execution, anchor_seq, candidate_id, execution_id,
               verdict, oracle_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                anchor.execution.0,
                anchor.seq,
                e.candidate,
                e.execution.0,
                e.verdict.as_str(),
                e.oracle_hash
            ],
        )?;
        Ok(())
    }

    /// The rehearsal a practice run recorded, fantasy or real failure case: the evidence it is.
    pub fn rehearsal(&self, execution: ExecutionId) -> Result<Option<PracticeEvidence>> {
        let fantasy = self
            .conn
            .query_row(
                "SELECT fantasy_id, candidate_id, execution_id, verdict, oracle_hash FROM rehearsals
                 WHERE execution_id = ?1",
                [execution.0],
                |row| Ok(evidence(row)),
            )
            .optional()?
            .transpose()?;
        if fantasy.is_some() {
            return Ok(fantasy);
        }
        self.conn
            .query_row(
                "SELECT anchor_execution, anchor_seq, candidate_id, execution_id, verdict,
                   oracle_hash FROM real_rehearsals WHERE execution_id = ?1",
                [execution.0],
                |row| Ok(real_evidence(row)),
            )
            .optional()?
            .transpose()
    }

    /// The attempts at a fantasy, oldest first.
    pub fn evidence(&self, id: &FantasyId) -> Result<Vec<PracticeEvidence>> {
        let mut stmt = self.conn.prepare(
            "SELECT fantasy_id, candidate_id, execution_id, verdict, oracle_hash FROM rehearsals
             WHERE fantasy_id = ?1 ORDER BY rowid",
        )?;
        let rows = stmt.query_map([id.as_str()], |row| Ok(evidence(row)))?;
        rows.map(|r| r?).collect()
    }

    /// The fantasy an execution practiced, if it is a practice run: an attempt, or an admission
    /// run (which carries the fantasy in its run id).
    pub fn practice_run_of(&self, execution: ExecutionId) -> Result<Option<FantasyId>> {
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT fantasy_id FROM rehearsals WHERE execution_id = ?1
                 UNION ALL
                 SELECT substr(run_id, length('dream/fantasy/') + 1) FROM executions
                 WHERE id = ?1 AND run_id LIKE 'dream/fantasy/%'
                 LIMIT 1",
                [execution.0],
                |r| r.get(0),
            )
            .optional()?;
        found.map(|s| s.parse().map_err(Error::Invalid)).transpose()
    }

    /// Practice runs a crash left `running`. They are discarded, never resumed.
    pub(crate) fn unfinished_practice_runs(&self) -> Result<Vec<ExecutionId>> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM executions
             WHERE status = 'running' AND origin = 'dream'
               AND (run_id LIKE 'dream/fantasy/%' OR run_id LIKE 'dream/real/%')
             ORDER BY id",
        )?;
        let ids = stmt
            .query_map([], |r| r.get(0).map(ExecutionId))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }
}

fn status_of(tx: &Transaction<'_>, id: &FantasyId) -> Result<Status> {
    let status: Option<String> = tx
        .query_row(
            "SELECT status FROM fantasies WHERE id = ?1",
            [id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    status
        .ok_or_else(|| Refusal::NoSuchFantasy(id.clone()).into())
        .and_then(|s| s.parse().map_err(Error::Invalid))
}

fn expect_one(n: usize, err: impl FnOnce() -> String) -> Result<()> {
    if n == 1 {
        Ok(())
    } else {
        Err(Error::Invalid(err()))
    }
}

const COLUMNS: &str = "id, dream_id, gen_execution_id, kind, anchor_execution, anchor_seq,
    canon_commit, ledger_seq_hi, generator_hash, seed, fixture_ref, oracle_kind, oracle_hash,
    reference_exec, admit_checks, status, retired_reason, superseded_by";

fn parse<T: std::str::FromStr<Err = String>>(row: &Row, i: usize) -> Result<T> {
    row.get::<_, String>(i)?.parse().map_err(Error::Invalid)
}

fn record(row: &Row) -> Result<FantasyRecord> {
    Ok(FantasyRecord {
        birth: Birth {
            id: parse(row, 0)?,
            dream_id: row.get(1)?,
            gen_execution_id: row.get::<_, Option<i64>>(2)?.map(ExecutionId),
            kind: parse(row, 3)?,
            anchor: Anchor {
                execution: ExecutionId(row.get(4)?),
                seq: row.get(5)?,
            },
            canon_commit: row.get(6)?,
            ledger_seq_hi: row.get(7)?,
            generator_hash: row.get(8)?,
            seed: row.get(9)?,
            fixture_ref: serde_json::from_str(&row.get::<_, String>(10)?)?,
            oracle_kind: parse(row, 11)?,
            oracle_hash: row.get(12)?,
        },
        reference_exec: row.get::<_, Option<i64>>(13)?.map(ExecutionId),
        admit_checks: row
            .get::<_, Option<String>>(14)?
            .map(|c| serde_json::from_str(&c))
            .transpose()?,
        status: parse(row, 15)?,
        retired_reason: row
            .get::<_, Option<String>>(16)?
            .map(|r| r.parse().map_err(Error::Invalid))
            .transpose()?,
        superseded_by: row
            .get::<_, Option<String>>(17)?
            .map(|s| s.parse().map_err(Error::Invalid))
            .transpose()?,
    })
}

fn evidence(row: &Row) -> Result<PracticeEvidence> {
    Ok(PracticeEvidence {
        material: Material::Fantasy(parse(row, 0)?),
        candidate: row.get(1)?,
        execution: ExecutionId(row.get(2)?),
        verdict: parse(row, 3)?,
        oracle_hash: row.get(4)?,
    })
}

fn real_evidence(row: &Row) -> Result<PracticeEvidence> {
    Ok(PracticeEvidence {
        material: Material::Real(Anchor {
            execution: ExecutionId(row.get(0)?),
            seq: row.get(1)?,
        }),
        candidate: row.get(2)?,
        execution: ExecutionId(row.get(3)?),
        verdict: parse(row, 4)?,
        oracle_hash: row.get(5)?,
    })
}
