//! Work that its crew split into parts, and which of them the sovereign's picks cover
//! (`spec/Parts.tla`, `spec/Dispatch.tla` `Covered`). What a pick covers is the schema's rule, so
//! no caller can stretch one.

use rusqlite::{Connection, OptionalExtension, Row, params};
use theseus_lang::Phrase;

use crate::proposals::has_table;
use crate::{
    Autonomy, Error, Ledger, NewTask, Orders, Part, PartPick, PickId, Result, TaskId, TaskStatus,
};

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
            again: Vec::new(),
            barred: None,
        })
    })?;
    let mut parts: Vec<Part> = rows.collect::<rusqlite::Result<_>>()?;
    if has_table(conn, "replaced_offers")? {
        for part in &mut parts {
            let (again, barred) = again_with(conn, part.task, part.work)?;
            (part.again, part.barred) = (again, barred);
        }
    }
    Ok(parts)
}

/// What a pick of `part` of `work` starts again (Dispatch.tla `Grown`), oldest first; and what bars
/// it, if something does.
fn again_with(
    conn: &Connection,
    part: TaskId,
    work: TaskId,
) -> Result<(Vec<TaskId>, Option<TaskId>)> {
    // what a Task waits for that is over, or about to be, and not done
    let mut undone = conn.prepare_cached(
        "SELECT d.after, a.status = 'active' FROM task_waits d JOIN tasks a ON a.id = d.after
         WHERE d.task_id = ?1 AND (a.status IN ('failed', 'blocked', 'partial')
           OR (a.status = 'active' AND a.id IN (SELECT task_id FROM stops)))",
    )?;
    // what was held because of a Task
    let mut held = conn.prepare_cached(
        "SELECT d.task_id FROM task_waits d JOIN tasks t ON t.id = d.task_id
         WHERE d.after = ?1 AND t.status = 'blocked' AND t.id NOT IN (SELECT of FROM tries)
           AND (SELECT decision FROM dispatches WHERE task_id = t.id ORDER BY id DESC LIMIT 1) = 'held'",
    )?;
    // a part of this work, and nothing between was stopped or has a new try
    let mut ours = conn.prepare_cached(
        "WITH RECURSIVE above (id) AS (
           SELECT parent FROM tasks WHERE id = ?1
           UNION ALL SELECT t.parent FROM tasks t JOIN above a ON t.id = a.id WHERE t.id <> ?2)
         SELECT EXISTS (SELECT 1 FROM above WHERE id = ?2) AND NOT EXISTS (
           SELECT 1 FROM above WHERE id IN (SELECT task_id FROM stops UNION SELECT of FROM tries))",
    )?;
    let (mut again, mut left) = (Vec::new(), vec![part]);
    while let Some(task) = left.pop() {
        let deps = undone
            .query_map([task.0], |r| Ok((TaskId(r.get(0)?), r.get::<_, bool>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut found = Vec::new();
        for (dep, stopping) in deps {
            if stopping || !ours.query_row(params![dep.0, work.0], |r| r.get(0))? {
                return Ok((Vec::new(), Some(dep)));
            }
            found.push(dep);
        }
        if task != part {
            let held = held.query_map([task.0], |r| r.get(0).map(TaskId))?;
            for dep in held.collect::<rusqlite::Result<Vec<_>>>()? {
                if ours.query_row(params![dep.0, work.0], |r| r.get(0))? {
                    found.push(dep);
                }
            }
        }
        for dep in found {
            if !again.contains(&dep) {
                again.push(dep);
                left.push(dep);
            }
        }
    }
    again.sort_unstable();
    Ok((again, None))
}

/// Everything that one pick of `parts` starts, oldest first: those that can start, and what starts
/// again with them. A card names all of it, and so does the command it stands for.
pub fn picked_with<'a>(parts: impl IntoIterator<Item = &'a Part>) -> Vec<TaskId> {
    let can = parts.into_iter().filter(|p| p.barred.is_none());
    let mut all: Vec<TaskId> = can
        .flat_map(|p| p.again.iter().copied().chain([p.task]))
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Those of `named` that wait to be started as parts of one work, if they can start as named
/// (Dispatch.tla `PickedCanStart`). `Err` has the reason in words for the sovereign: when
/// nobody waits, when one waits for something that is being stopped, and when what has to start
/// again before one is not among them.
fn startable(
    conn: &Connection,
    named: &[TaskId],
) -> Result<std::result::Result<Vec<Part>, Phrase>> {
    let mut parts = waiting_parts(conn)?;
    parts.retain(|p| named.contains(&p.task));
    if parts.is_empty() {
        return Ok(Err(Phrase::of(|l| l.talk.started_already)));
    }
    let told = |task: TaskId| -> Result<(String, Phrase)> {
        let sql =
            "SELECT title, status, id IN (SELECT task_id FROM stops) FROM tasks WHERE id = ?1";
        let row = conn.query_row(sql, [task.0], |r| {
            Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?))
        })?;
        Ok(match row {
            (title, status, true) if status == "active" => {
                (title, Phrase::of(|l| l.stand.being_stopped))
            }
            (title, _, true) => (title, Phrase::of(|l| l.stand.was_stopped)),
            (title, status, false) => {
                let status: TaskStatus = status.parse().map_err(Error::Invalid)?;
                let how = Phrase::with(|lang| lang.talk.ended_status(&status.said(lang)));
                (title, how)
            }
        })
    };
    for part in &parts {
        let missing = part.again.iter().find(|t| !named.contains(t)).copied();
        let Some(first) = part.barred.or(missing) else {
            continue;
        };
        let (title, how) = told(first)?;
        let then = match part.barred {
            Some(_) => Phrase::of(|l| l.talk.once_done),
            None => {
                let all = picked_with(&parts);
                let all: Vec<String> = all.iter().map(ToString::to_string).collect();
                Phrase::of(|l| l.talk.start_again_first(&all.join(" ")))
            }
        };
        return Ok(Err(Phrase::with(|lang| {
            let (how, then) = (how.is(lang), then.is(lang));
            lang.talk.comes_after(&part.title, &title, &how, &then)
        })));
    }
    Ok(Ok(parts))
}

impl Ledger {
    /// [`waiting_parts`].
    pub fn waiting_parts(&self) -> Result<Vec<Part>> {
        waiting_parts(&self.conn)
    }

    /// The parts among `named` that can start now, as they are named; `Err`: why not. For a card
    /// that offers it, and for whoever picks.
    pub fn startable(&self, named: &[TaskId]) -> Result<std::result::Result<Vec<Part>, Phrase>> {
        startable(&self.conn, named)
    }

    /// The sovereign starts `parts` of `work`, which a card named, with one pick (Dispatch.tla
    /// `StartParts`). What ended undone and has to come first starts again: a new Task takes its
    /// place. Those that have gone their way since the card was drawn are left alone; the Tasks
    /// that go now are returned.
    pub fn start_parts(&self, work: TaskId, parts: &[TaskId]) -> Result<Vec<TaskId>> {
        let tx = self.write()?;
        let mut waiting = startable(&tx, parts)?.map_err(|why| Error::Told(why))?;
        waiting.retain(|p| p.work == work);
        if waiting.is_empty() {
            return Err(Error::Told(Phrase::of(|l| l.records.no_part(&work))));
        }
        let mut picked = Vec::new();
        for task in picked_with(&waiting) {
            let again = !waiting.iter().any(|p| p.task == task);
            let goes = match again {
                true => self.anew(&tx, task)?,
                false => task,
            };
            tx.execute(
                "INSERT INTO part_picks (work, part, after_stop)
                 SELECT ?1, ?2, id FROM last_all_stop",
                params![work.0, goes.0],
            )?;
            if again {
                tx.execute(
                    "INSERT INTO tries (task_id, of) VALUES (?1, ?2)",
                    params![goes.0, task.0],
                )?;
            }
            picked.push(goes);
        }
        tx.commit()?;
        Ok(picked)
    }

    /// The part `task` once more, to be done anew: the same title, goal, role and place, after the
    /// same work.
    fn anew(&self, tx: &Connection, task: TaskId) -> Result<TaskId> {
        let old = self.task(task)?;
        let new = NewTask {
            title: old.title,
            serves: old.serves,
            status: TaskStatus::Proposed,
            parent: old.parent,
            created_by: None,
        };
        let mut stmt =
            tx.prepare("SELECT after FROM task_deps WHERE task_id = ?1 ORDER BY after")?;
        let after = stmt.query_map([task.0], |r| r.get(0).map(TaskId))?;
        let orders = Orders {
            role: old.role,
            after: after.collect::<rusqlite::Result<_>>()?,
            ..Orders::default()
        };
        crate::insert_task(tx, &new, &orders)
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
            .ok_or_else(|| Error::Missing(id.to_string()))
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
