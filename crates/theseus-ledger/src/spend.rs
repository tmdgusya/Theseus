//! Spend and budgets. Every model request that went out is a `spend` row; the budgets in force
//! are the newest `budgets` row. The reads say what a day, a Task, a run or an execution spent,
//! whether a budget has run out, and what is left before one does.

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    Budgets, BudgetsSet, Cap, Error, ExecutionId, Ledger, Measure, NewSpend, Overrun, Remaining,
    Result, RunId, Saw, Scope, Spend, SpendGroup, SpendId, SpendOf, SpendRow, Spender, TaskId,
    Tokens, bring_up,
};

const SUMS: &str = "count(*), coalesce(sum(input), 0), coalesce(sum(output), 0),
    coalesce(sum(cache_read), 0), coalesce(sum(cache_write), 0), coalesce(sum(cost), 0.0),
    count(*) - count(cost)";

const ROW: &str = "id, at, run_id, turn, execution_id, seq, origin, role, model, input, output,
    cache_read, cache_write, cost";

impl Ledger {
    /// Records a model request. Its `origin` and `role` are its run's or its execution's, and a
    /// call spends the budgets of the run whose tool call its execution answers.
    pub fn record_spend(&self, s: &NewSpend) -> Result<SpendId> {
        let tx = self.write()?;
        let (origin, role, run): (String, String, Option<i64>) = match s.by {
            Spender::Turn { run, .. } => tx
                .query_row(
                    "SELECT origin, role, id FROM runs WHERE id = ?1",
                    [run.0],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .ok_or_else(|| Error::Invalid(format!("no {run} spent anything")))?,
            Spender::Call { execution, .. } => tx
                .query_row(
                    "SELECT e.origin, e.role, c.run_id FROM executions e
                     LEFT JOIN run_calls c ON c.execution_id = e.id WHERE e.id = ?1",
                    [execution.0],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .ok_or_else(|| Error::Invalid(format!("no {execution} spent anything")))?,
        };
        let (turn, call) = match s.by {
            Spender::Turn { turn, .. } => (Some(turn), None),
            Spender::Call { execution, seq } => (None, Some((execution.0, seq))),
        };
        let t = &s.tokens;
        tx.execute(
            "INSERT INTO spend (run_id, turn, execution_id, seq, origin, role, model, input, output,
                                cache_read, cache_write, cost)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                run,
                turn,
                call.map(|c| c.0),
                call.map(|c| c.1),
                origin,
                role,
                s.model,
                t.input,
                t.output,
                t.cache_read,
                t.cache_write,
                s.cost,
            ],
        )?;
        let id = SpendId(tx.last_insert_rowid());
        tx.commit()?;
        Ok(id)
    }

    /// What the requests of `of` spent together.
    pub fn spend(&self, of: SpendOf<'_>) -> Result<Spend> {
        let (filter, key) = self.filter(of)?;
        Ok(self.conn.query_row(
            &format!("SELECT {SUMS} FROM spend WHERE {filter}"),
            [key],
            |r| sums(r, 0),
        )?)
    }

    /// A day's spend (`None`: today, UTC) split by origin, role or model, the largest first.
    pub fn spend_by(&self, day: Option<&str>, group: SpendGroup) -> Result<Vec<(String, Spend)>> {
        let (filter, key) = self.filter(SpendOf::Day(day))?;
        // `group` names a column: the enum is closed, so the SQL is too.
        let column = group.as_str();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {column}, {SUMS} FROM spend WHERE {filter} GROUP BY {column}
             ORDER BY sum(input + output + cache_read + cache_write) DESC, {column}"
        ))?;
        let rows = stmt.query_map([key], |r| Ok((r.get(0)?, sums(r, 1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The requests of `of`, oldest first.
    pub fn spend_rows(&self, of: SpendOf<'_>) -> Result<Vec<SpendRow>> {
        let (filter, key) = self.filter(of)?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {ROW} FROM spend WHERE {filter} ORDER BY id"
        ))?;
        let rows = stmt.query_map([key], |r| Ok(spend_row(r)))?;
        rows.map(|r| r?).collect()
    }

    /// A UTC day as the ledger counts it: `day` checked, or today.
    pub fn day(&self, day: Option<&str>) -> Result<String> {
        let normal: Option<String> =
            self.conn
                .query_row("SELECT date(coalesce(?1, 'now'))", [day], |r| r.get(0))?;
        match normal {
            Some(d) if day.is_none_or(|given| given == d) => Ok(d),
            _ => Err(Error::Invalid(format!(
                "not a day (YYYY-MM-DD): {:?}",
                day.unwrap_or_default()
            ))),
        }
    }

    /// The `WHERE` clause selecting `of`'s requests, and the one value it binds.
    fn filter(&self, of: SpendOf<'_>) -> Result<(&'static str, rusqlite::types::Value)> {
        use rusqlite::types::Value::{Integer, Text};
        Ok(match of {
            SpendOf::Day(day) => ("at >= ?1 AND at < date(?1, '+1 day')", Text(self.day(day)?)),
            SpendOf::Task(TaskId(id)) => (
                "run_id IN (SELECT id FROM runs WHERE task_id = ?1)",
                Integer(id),
            ),
            SpendOf::Run(RunId(id)) => ("run_id = ?1", Integer(id)),
            SpendOf::Execution(ExecutionId(id)) => ("execution_id = ?1", Integer(id)),
        })
    }

    // ── budgets ─────────────────────────────────────────────────────────────────────────────

    /// Puts `budgets` in force, read from `source`. Nothing is written when they are the ones in
    /// force already; returns whether they changed.
    pub fn set_budgets(&self, budgets: &Budgets, source: &str) -> Result<bool> {
        let look = |_: &Connection| {
            Ok(match self.budgets()? == *budgets {
                true => Saw::Settled,
                false => Saw::Behind,
            })
        };
        let saw = bring_up(&self.conn, look, |tx| {
            tx.execute(
                "INSERT INTO budgets (limits, source) VALUES (?1, ?2)",
                params![serde_json::to_string(budgets)?, source],
            )?;
            Ok(())
        })?;
        Ok(saw == Saw::Behind)
    }

    /// The budgets last set by anything else than `source`, or none capped.
    pub fn budgets_not_from(&self, source: &str) -> Result<Budgets> {
        let limits: Option<String> = self
            .conn
            .query_row(
                "SELECT limits FROM budgets WHERE source <> ?1 ORDER BY id DESC LIMIT 1",
                [source],
                |r| r.get(0),
            )
            .optional()?;
        Ok(limits.map_or(Ok(Budgets::default()), |l| serde_json::from_str(&l))?)
    }

    /// The budgets in force; none capped when none were ever set.
    pub fn budgets(&self) -> Result<Budgets> {
        if let Some(supposed) = self.supposed {
            return Ok(supposed);
        }
        Ok(self
            .budgets_set()?
            .map(|set| set.budgets)
            .unwrap_or_default())
    }

    /// The budgets in force, when and from where they were set.
    pub fn budgets_set(&self) -> Result<Option<BudgetsSet>> {
        let row: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT limits, at, source FROM budgets ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        row.map(|(limits, at, source)| {
            Ok(BudgetsSet {
                budgets: serde_json::from_str(&limits)?,
                at,
                source,
            })
        })
        .transpose()
    }

    /// The first budget binding `run` that has run out: the run's, its Task's, then today's.
    /// Without a run, only today's binds. A request goes out while every one has something left,
    /// so the request that crosses a cap is the last.
    pub fn overrun(&self, run: Option<RunId>) -> Result<Option<Overrun>> {
        for (budget, cap, spent) in self.binding(run)? {
            let tokens = spent.tokens.total();
            if let Some(limit) = cap.tokens
                && tokens >= limit
            {
                return Ok(Some(Overrun {
                    budget,
                    measure: Measure::Tokens {
                        limit,
                        spent: tokens,
                    },
                }));
            }
            if let Some(limit) = cap.cost
                && spent.cost >= limit
            {
                return Ok(Some(Overrun {
                    budget,
                    measure: Measure::Cost {
                        limit,
                        spent: spent.cost,
                    },
                }));
            }
        }
        Ok(None)
    }

    /// What `run` (without one: anything) may still spend before a budget binding it runs out.
    pub fn remaining(&self, run: Option<RunId>) -> Result<Remaining> {
        let mut left = Remaining::default();
        for (_, cap, spent) in self.binding(run)? {
            if let Some(limit) = cap.tokens {
                let l = limit.saturating_sub(spent.tokens.total());
                left.tokens = Some(left.tokens.map_or(l, |t| t.min(l)));
            }
            if let Some(limit) = cap.cost {
                let l = (limit - spent.cost).max(0.0);
                left.cost = Some(left.cost.map_or(l, |c| c.min(l)));
            }
        }
        Ok(left)
    }

    /// The capped budgets that bind `run`, narrowest first, each with what it has spent.
    fn binding(&self, run: Option<RunId>) -> Result<Vec<(Scope, Cap, Spend)>> {
        let budgets = self.budgets()?;
        let mut scopes = Vec::new();
        if let Some(run) = run {
            let task = TaskId(self.conn.query_row(
                "SELECT task_id FROM runs WHERE id = ?1",
                [run.0],
                |r| r.get(0),
            )?);
            scopes.push((Scope::Run, budgets.run, SpendOf::Run(run)));
            scopes.push((Scope::Task, budgets.task, SpendOf::Task(task)));
        }
        scopes.push((Scope::Daily, budgets.daily, SpendOf::Day(None)));
        scopes
            .into_iter()
            .filter(|(_, cap, _)| *cap != Cap::default())
            .map(|(scope, cap, of)| Ok((scope, cap, self.spend(of)?)))
            .collect()
    }
}

fn sums(r: &Row, from: usize) -> rusqlite::Result<Spend> {
    Ok(Spend {
        requests: r.get(from)?,
        tokens: Tokens {
            input: r.get(from + 1)?,
            output: r.get(from + 2)?,
            cache_read: r.get(from + 3)?,
            cache_write: r.get(from + 4)?,
        },
        cost: r.get(from + 5)?,
        unpriced: r.get(from + 6)?,
    })
}

fn spend_row(r: &Row) -> Result<SpendRow> {
    let run: Option<i64> = r.get(2)?;
    let turn: Option<u32> = r.get(3)?;
    let execution: Option<i64> = r.get(4)?;
    let by = match (run, turn, execution, r.get(5)?) {
        (Some(run), Some(turn), _, _) => Spender::Turn {
            run: RunId(run),
            turn,
        },
        (_, _, Some(execution), Some(seq)) => Spender::Call {
            execution: ExecutionId(execution),
            seq,
        },
        _ => return Err(Error::Invalid("spend row with no spender".into())),
    };
    Ok(SpendRow {
        id: SpendId(r.get(0)?),
        at: r.get(1)?,
        by,
        run: run.map(RunId),
        origin: r.get::<_, String>(6)?.parse().map_err(Error::Invalid)?,
        role: r.get(7)?,
        model: r.get(8)?,
        tokens: Tokens {
            input: r.get(9)?,
            output: r.get(10)?,
            cache_read: r.get(11)?,
            cache_write: r.get(12)?,
        },
        cost: r.get(13)?,
    })
}
