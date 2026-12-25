//! Work that its crew split into parts, and which of them the sovereign's picks cover
//! (`spec/Parts.tla`, `spec/Dispatch.tla` `Covered`). What a pick covers is the schema's rule, so
//! no caller can stretch one.

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::proposals::has_table;
use crate::{Autonomy, Error, Ledger, Part, PartPick, PickId, Result, TaskId};

/// Pick `p`, of work `w`, covers Task `t`: by name, or by the promise that the work starts what it
/// plans. The promise holds once its crew is back and reported that it is done, and either of them
/// until the sovereign stops everything.
const COVERS: &str = "p.after_stop = (SELECT id FROM last_all_stop) AND (p.part = t.id OR (p.part IS NULL AND t.parent = w.id AND t.serves = w.serves
    AND (SELECT status = 'ended' AND stop ->> '$.value.report.status' = 'done' FROM runs
         WHERE task_id = w.id ORDER BY id DESC LIMIT 1)))";

/// The parts of started work that nobody has decided and no card has named, oldest first.
/// Nothing on a ledger older than what is asked here.
pub fn waiting_parts(conn: &Connection) -> Result<Vec<Part>> {
    if !has_table(conn, "all_stops")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "WITH RECURSIVE below (id, work) AS (
           SELECT t.id, t.id FROM tasks t JOIN conversations c ON c.task_id = t.parent
           WHERE t.status <> 'proposed' AND t.id NOT IN (SELECT task_id FROM stops)
           UNION ALL
           SELECT k.id, b.work FROM tasks k JOIN below b ON k.parent = b.id
           WHERE k.id NOT IN (SELECT task_id FROM stops))
         SELECT t.id, b.work, t.title, EXISTS (
                  SELECT 1 FROM part_picks p JOIN tasks w ON w.id = p.work WHERE {COVERS})
         FROM below b JOIN tasks t ON t.id = b.id
         WHERE b.id <> b.work AND t.status = 'proposed'
           AND NOT EXISTS (SELECT 1 FROM dispatches WHERE task_id = t.id)
           AND NOT EXISTS (SELECT 1 FROM part_picks WHERE part = t.id
                           AND after_stop = (SELECT id FROM last_all_stop))
           AND NOT EXISTS (SELECT 1 FROM runs WHERE task_id = t.parent AND status = 'running')
         ORDER BY t.id"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok(Part {
            task: TaskId(r.get(0)?),
            work: TaskId(r.get(1)?),
            title: r.get(2)?,
            promised: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl Ledger {
    /// [`waiting_parts`].
    pub fn waiting_parts(&self) -> Result<Vec<Part>> {
        waiting_parts(&self.conn)
    }

    /// The sovereign starts `parts` of `work`, which a card named, with one pick. Those that have
    /// gone their way since the card was drawn are left alone; the others are returned.
    pub fn start_parts(&self, work: TaskId, parts: &[TaskId]) -> Result<Vec<TaskId>> {
        let tx = self.write()?;
        let waiting = waiting_parts(&tx)?;
        let mut picked = Vec::new();
        for part in parts {
            if !waiting.iter().any(|w| w.task == *part && w.work == work) || picked.contains(part) {
                continue;
            }
            tx.execute(
                "INSERT INTO part_picks (work, part, after_stop)
                 SELECT ?1, ?2, id FROM last_all_stop",
                params![work.0, part.0],
            )?;
            picked.push(*part);
        }
        if picked.is_empty() {
            return Err(Error::Invalid(format!(
                "no part of {work} named here waits to be started"
            )));
        }
        tx.commit()?;
        Ok(picked)
    }

    /// The pick that covers `task` under `level`, if one does.
    pub fn pick_for(&self, task: TaskId, level: Autonomy) -> Result<Option<PartPick>> {
        let pick = self
            .conn
            .query_row(
                &format!(
                    "SELECT p.id, p.work, p.part IS NOT NULL, p.at FROM tasks t JOIN part_picks p
                     JOIN tasks w ON w.id = p.work
                     WHERE t.id = ?1 AND {COVERS} ORDER BY p.part IS NULL LIMIT 1"
                ),
                [task.0],
                pick_row,
            )
            .optional()?;
        Ok(pick.filter(|p| p.named || level != Autonomy::L0))
    }

    pub fn part_pick(&self, id: PickId) -> Result<PartPick> {
        self.conn
            .query_row(
                "SELECT id, work, part IS NOT NULL, at FROM part_picks WHERE id = ?1",
                [id.0],
                pick_row,
            )
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no {id}")))
    }

    /// `work` was started from a card that said that it starts what it plans. That it holds no more
    /// once everything was stopped is [`Self::pick_for`]'s to say.
    pub fn starts_what_it_plans(&self, work: TaskId) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM part_picks WHERE work = ?1 AND part IS NULL)";
        Ok(self.conn.query_row(sql, [work.0], |r| r.get(0))?)
    }
}

fn pick_row(r: &Row) -> rusqlite::Result<PartPick> {
    Ok(PartPick {
        id: PickId(r.get(0)?),
        work: TaskId(r.get(1)?),
        named: r.get(2)?,
        at: r.get(3)?,
    })
}
