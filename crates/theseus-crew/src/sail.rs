//! A Task's attempts: crew runs of its role, one model of the chain each, until one ends other
//! than by a provider failure. Every step is derived from the ledger, so sailing a Task again
//! after a crash picks up where it stopped.

use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Value, json};
use theseus_ai::{AiError, CancellationToken, Message};
use theseus_genesis::{HeldRule, Rules};
use theseus_host::canon::{Bundle, Canon, History};
use theseus_host::ledger::{
    Attachment, Attempt, EntryKind, ExecutionId, Grade, Held, Ledger, MessageId, NewRun, NewSpend,
    NewTask, Orders, Origin, PlankSet, Rule, Run, RunId, RunStatus, Spender, Status, TaskId,
    TaskStatus, Tokens, Word, WordId,
};
use theseus_host::{
    Completion, Decision, Engine, HostCall, Launch, Policy, RunCtx, RunOutcome, Yolo, elsewhere,
    host_api_hash, servable,
};
use theseus_lang::Phrase;
use theseus_loop::{
    Agent, Config, Entry, Executed, Executor, Exit, LoopEvent, Meter, MeterError, RunCall,
    RunOutput, Spent, StopReason, ToolError, Transcript, TurnLimit,
};
use theseus_night::Rigging;

use crate::briefing::{briefing, heard};
use crate::dispatch::{closed_voyage, dispatched_plan};
use crate::first_talk::{self, company};
use crate::fleet::Aboard;
use crate::model::{Resolved, canonical_spec, resolve};
use crate::pictures::Sight;
use crate::role::{Crew, Role, VOICE};
use crate::stop::Lookout;
use crate::{CrewEvent, Failure, Setup, Signal, Unreachable, fail, pictures, talk};

/// How a question is answered by stopping the work that asked it.
const STOPPED: &str = "stopped";

/// What every crew member is told, whatever its role.
const ARTICLES: &str = "\
You are one of Theseus's crew, working a single Task. You act only by calling the `run` tool with a \
TypeScript script. Every host call a script makes is journaled: after a crash the script is run again \
from the top and calls already made are answered from the journal, so write each script as a plan you \
would be content to see replayed.

- Your briefing names your Task and the thread from it up to the Vision; `thread.task()` reads them \
  again, and `thread.talk()` the talk it came from. The Canon holds the World's knowledge; nobody writes it directly.
- You may call only the host functions declared below. Any other call is refused, and the refusal \
  is journaled.
- Errors come back as data. Look at them; never hide one.
- Log what matters with `log.write`, citing the records you speak of. Put numbers and ids in \
  `{ref.field}` placeholders; the engine fills them from the cited record.
- Finish by calling `report({ status, summary })` with `done`, `partial`, `blocked` or `failed`. \
  Report what happened, not what you hoped.
- The person whose project this is reads your summary, your questions and the reasons you give, just \
  as you write them. Write to them, as *you*, in the language of the Task's title and of what they \
  said, in short everyday sentences, without our words (sovereign, Canon, Vision, Task, crew) or \
  ids.";

/// Most of an earlier message that is told with its pictures, in characters.
const WORDS_WITH_PICTURES: usize = 200;

/// Before the briefing of a crew that was given pictures: which message they came with. Pictures of
/// an earlier one may be about something else.
fn with_pictures(ledger: &Ledger, task: TaskId, shown: &Attachment) -> Result<String, Failure> {
    if ledger.asked_in(task).map_err(fail)? == Some(shown.message) {
        return Ok(
            "The person sent the pictures above with the message that led to this Task.\n".into(),
        );
    }
    let words = ledger.message(shown.message).map_err(fail)?.text;
    let words = words.unwrap_or_default();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut said: String = words.chars().take(WORDS_WITH_PICTURES).collect();
    if said.len() < words.len() {
        said.push('…');
    }
    Ok(format!(
        "The person sent the pictures above earlier in the talk, not with the message that led to this Task, and said then: {said:?}. They may be about something else.\n"
    ))
}

/// `theseus run`: a new Task, worked by a crew run of `role`.
pub struct Order {
    pub goal: String,
    /// The Goal the Task serves; `None`: the World's Vision itself.
    pub serves: Option<String>,
    pub role: String,
    /// One model, no fallback; `None`: the role's chain.
    pub model: Option<String>,
}

/// What the first attempt at a Task needs; later attempts read it from the run before them.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub role: String,
    pub chain: Vec<String>,
    pub world: PathBuf,
}

/// A model of a chain and the provider it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Link {
    pub spec: String,
    pub provider: String,
}

/// Resolves every model of a chain; one that does not resolve is an error, named.
pub(crate) fn links(chain: &[String], catalog: Option<&Path>) -> Result<Vec<Link>, Failure> {
    chain
        .iter()
        .map(|spec| {
            let r = resolve(spec, catalog, 0)
                .map_err(|e| Failure::new(Phrase::of(|l| l.talk.model(&spec, &e))))?;
            Ok(Link {
                spec: spec.clone(),
                provider: r.model.provider.0,
            })
        })
        .collect()
}

/// Whether `spec` can be called now, as far as `setup` can tell.
fn reach(setup: &Setup, spec: &str) -> Result<(), Unreachable> {
    match &setup.reach {
        Some(reach) if !spec.starts_with("mock:") => reach(spec),
        _ => links(&[spec.to_owned()], setup.catalog.as_deref())
            .map(|_| ())
            .map_err(|e| Unreachable {
                why: e.why,
                unknown: true,
                none: false,
            }),
    }
}

/// The models of `chain` a run could call now. A fallback that is not connected is left out; one
/// that no model goes by is an error, named, as is a chain with nothing left.
pub(crate) fn usable(setup: &Setup, chain: &[String]) -> Result<Vec<String>, Unreachable> {
    let (mut can, mut cannot) = (Vec::new(), Vec::new());
    for spec in chain {
        match reach(setup, spec) {
            Ok(()) => can.push(spec.clone()),
            Err(e) => cannot.push(e),
        }
    }
    match cannot.into_iter().find(|e| can.is_empty() || e.unknown) {
        Some(e) => Err(e),
        None => Ok(can),
    }
}

/// Whether `role` has a model that can be called now, also before there is a World to change what
/// the role asks for. Canned turns always can: a file that does not fit shows when they are played.
pub fn connected(
    setup: &Setup,
    world: &Path,
    role: &str,
    model: Option<&str>,
) -> Result<(), Failure> {
    let chain = match model {
        Some(spec) => vec![spec.to_owned()],
        None => {
            let canon = world.exists().then(|| open_world(world)).transpose()?;
            let crew = Crew::load(canon.as_ref().map(|c| c.bundle()));
            crew.role(role)?.chain()
        }
    };
    if chain.iter().any(|spec| spec.starts_with("mock:")) {
        return Ok(());
    }
    usable(setup, &chain)?;
    Ok(())
}

/// A role's chain, its mock files read relative to the World that defines the role.
pub(crate) fn role_chain(role: &Role, world: &Path) -> Result<Vec<String>, Failure> {
    role.chain()
        .iter()
        .map(|spec| {
            canonical_spec(spec, world)
                .map_err(|e| Failure::new(Phrase::of(|l| l.talk.role(&role.name, &e))))
        })
        .collect()
}

pub(crate) fn open_world(world: &Path) -> Result<Canon, Failure> {
    Canon::open(world).map_err(|e| Failure::new(Phrase::at(world.display(), e)))
}

/// The page a World states its Vision on, unless it says otherwise.
pub(crate) const WORLD: &str = "world.md";

/// The concept that holds the World's Vision.
pub(crate) fn vision(canon: &Canon, world: &Path) -> Result<String, Failure> {
    let bundle = canon.bundle();
    bundle
        .concepts()
        .find(|c| c.is_type("World"))
        .or_else(|| bundle.concepts().find(|c| c.is_vision()))
        .map(|c| c.id.to_string())
        // the page is there and cannot be read now: what serves it still does
        .or_else(|| bundle.broken_page().map(|_| WORLD.to_owned()))
        .ok_or_else(|| {
            Failure::new(format!(
                "{} has no Vision; pass --serves <goal>",
                world.display()
            ))
        })
}

/// What `order` would sail as: the Goal it serves, and the plan of its first run. `Err`: the Goal,
/// the role or a model is wrong, or none of the models can be called.
pub(crate) fn chart(setup: &Setup, world: &Path, order: &Order) -> Result<(String, Plan), Failure> {
    let world = std::fs::canonicalize(world).map_err(|e| {
        Failure::new(format!(
            "{}: {e}; a Task must serve a Goal in a World",
            world.display()
        ))
    })?;
    let canon = open_world(&world)?;
    let serves = match &order.serves {
        Some(id) => {
            let c = canon.bundle().read(id).ok_or_else(|| {
                Failure::new(format!(
                    "--serves {id}: not a concept in {}",
                    world.display()
                ))
            })?;
            if !servable(c) {
                return Err(Failure::new(format!(
                    "--serves {id}: a {} is not a Goal or the Vision; a Task serves a Goal",
                    c.ty.as_deref().unwrap_or("concept without a type")
                )));
            }
            if c.is_over() {
                return Err(Failure::new(Phrase::of(|l| l.talk.goal_over(&id))));
            }
            id.clone()
        }
        // No Goal named: the Task serves the Vision itself, and says so in its briefing.
        None => vision(&canon, &world)?,
    };
    let plan = plan(setup, &canon, world, &order.role, order.model.as_deref())?;
    Ok((serves, plan))
}

/// Whether [`start`] would create a Task for `order` now; `Err` says why not. Nothing is written.
pub fn can_start(setup: &Setup, world: &Path, order: &Order) -> Result<(), Failure> {
    chart(setup, world, order).map(|_| ())
}

/// Creates the Task and sails it. Fails before writing anything when [`can_start`] does.
pub async fn start(setup: &Setup, world: &Path, order: Order) -> Result<(TaskId, Exit), Failure> {
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    let (serves, plan) = chart(setup, world, &order)?;
    let _berth = setup.depart()?;
    let task = ledger
        .create_task_with(
            &NewTask {
                title: order.goal,
                serves,
                status: TaskStatus::Active,
                parent: None,
                created_by: None,
            },
            &Orders {
                role: Some(plan.role.clone()),
                ..Orders::default()
            },
        )
        .map_err(fail)?;
    let exit = sail_planned(setup, task, Some(&plan)).await?;
    settle(setup, &ledger, task)?;
    Ok((task, exit))
}

/// Sails a Task that is in the ledger and has never been worked, as [`start`] sails one it creates.
pub async fn begin(
    setup: &Setup,
    world: &Path,
    task: TaskId,
    role: &str,
    model: Option<&str>,
) -> Result<Exit, Failure> {
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    let world =
        std::fs::canonicalize(world).map_err(|e| Failure::new(Phrase::at(world.display(), e)))?;
    let canon = open_world(&world)?;
    let plan = plan(setup, &canon, world, role, model)?;
    let _berth = setup.depart()?;
    let exit = sail_planned(setup, task, Some(&plan)).await?;
    settle(setup, &ledger, task)?;
    Ok(exit)
}

/// What a first attempt by `role` needs. Fails when the role or a model of its chain is wrong, or
/// none of them can be called.
fn plan(
    setup: &Setup,
    canon: &Canon,
    world: PathBuf,
    role: &str,
    model: Option<&str>,
) -> Result<Plan, Failure> {
    let crew = Crew::load(Some(canon.bundle()));
    let role = crew.role(role)?;
    let chain = match model {
        Some(spec) => vec![canonical_spec(spec, Path::new(".")).map_err(Failure::new)?],
        None => role_chain(role, &world)?,
    };
    Ok(Plan {
        role: role.name.clone(),
        chain: usable(setup, &chain)?,
        world,
    })
}

/// Works `task` from where its ledger record stands: drives its open run, or retries its last run
/// on the next model of the chain when that run ended by a provider failure. Returns when an
/// attempt ends any other way, the chain runs out, or the run waits on the sovereign. The Task's
/// status is not touched; [`settle`] does that. A Task that was dispatched and has no run yet
/// begins its first. A Task the sovereign stopped is not worked on: all that happens is that a run
/// left open is ended as aborted.
pub async fn sail(setup: &Setup, task: TaskId) -> Result<Exit, Failure> {
    let _berth = setup.depart()?;
    let first = dispatched_plan(setup, task)?;
    sail_planned(setup, task, first.as_ref()).await
}

pub(crate) async fn sail_planned(
    setup: &Setup,
    task: TaskId,
    first: Option<&Plan>,
) -> Result<Exit, Failure> {
    let aboard = setup.fleet.board(&setup.db, task, &setup.cancel)?;
    sail_aboard(setup, &aboard, first).await
}

/// [`sail_planned`] for a crew that holds its Task already.
pub(crate) async fn sail_aboard(
    setup: &Setup,
    aboard: &Aboard,
    first: Option<&Plan>,
) -> Result<Exit, Failure> {
    let setup = Setup {
        cancel: aboard.cancel.clone(),
        ..setup.clone()
    };
    let _lookout = Lookout::over(&setup, aboard.task, aboard.cancel.clone())?;
    attempts(&setup, aboard.task, first).await
}

/// The attempts at `task`, `setup.cancel` being this crew's own.
pub(crate) async fn attempts(
    setup: &Setup,
    task: TaskId,
    first: Option<&Plan>,
) -> Result<Exit, Failure> {
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    let stopped = || ledger.is_stopped(task).map_err(fail);
    loop {
        if stopped()? {
            setup.cancel.cancel();
        }
        let runs = ledger.runs_of(task).map_err(fail)?;
        let run = match runs.last() {
            None if stopped()? => return Ok(Exit::Ended(StopReason::Aborted)),
            None => {
                let plan = first.ok_or_else(|| {
                    Failure::new(format!("{task} has no run and no plan for one"))
                })?;
                let world = plan.world.display().to_string();
                attempt(
                    setup,
                    &ledger,
                    task,
                    &plan.role,
                    &plan.chain,
                    None,
                    &world,
                    None,
                )
            }
            Some(r) if r.status == RunStatus::Running => {
                if stopped()? {
                    end_stopped(setup, &ledger, r.id)?;
                    continue;
                }
                Ok(r.id)
            }
            Some(r) => {
                let stop = stop_of(r)?;
                let next = retry_line(&ledger, r)?.len();
                match (&stop, r.chain.get(next), &r.world) {
                    (StopReason::Error { .. }, Some(_), Some(world)) if !stopped()? => attempt(
                        setup,
                        &ledger,
                        task,
                        &r.role,
                        &r.chain,
                        Some(r),
                        world,
                        None,
                    ),
                    _ => return Ok(Exit::Ended(stop)),
                }
            }
        };
        // The ledger starts no run of a Task that was stopped a moment ago.
        let run = match run {
            Err(_) if stopped()? => continue,
            run => run?,
        };
        match drive(setup, run).await? {
            Exit::Ended(StopReason::Error { .. }) => continue,
            exit => return Ok(exit),
        }
    }
}

/// Why nothing could go on with `run` now: neither its model nor a fallback left to it can be
/// called. A conversation finds that out before it takes a message up.
pub(crate) fn unreachable(
    setup: &Setup,
    ledger: &Ledger,
    run: &Run,
) -> Result<Option<Phrase>, Failure> {
    if setup.reach.is_none() || ledger.is_conversation(run.task).map_err(fail)? {
        return Ok(None);
    }
    let left = run.chain.iter().skip(retry_line(ledger, run)?.len());
    let mut why = None;
    for spec in std::iter::once(&run.model).chain(left) {
        match reach(setup, spec) {
            Ok(()) => return Ok(None),
            Err(e) => why = why.or(Some(e.why)),
        }
    }
    Ok(why)
}

/// `run` ended by a provider failure, its chain has a model left, and nobody stopped its Task
/// (`Dispatch.tla` `RetryLeft`).
pub(crate) fn retry_due(ledger: &Ledger, run: &Run) -> Result<bool, Failure> {
    Ok(!ledger.is_stopped(run.task).map_err(fail)?
        && run.status != RunStatus::Running
        && matches!(stop_of(run)?, StopReason::Error { .. })
        && run.chain.len() > retry_line(ledger, run)?.len())
}

/// `run` and the runs it retries, newest first.
pub(crate) fn retry_line(ledger: &Ledger, run: &Run) -> Result<Vec<RunId>, Failure> {
    let mut line = vec![run.id];
    let mut at = run.retry_of;
    while let Some(id) = at {
        line.push(id);
        at = ledger.run(id).map_err(fail)?.retry_of;
    }
    Ok(line)
}

pub(crate) fn stop_of(run: &Run) -> Result<StopReason, Failure> {
    let stop = run
        .stop
        .clone()
        .ok_or_else(|| Failure::new(format!("{} ended without a stop", run.id)))?;
    serde_json::from_value(stop)
        .map_err(|e| Failure::new(format!("{}: unreadable stop: {e}", run.id)))
}

/// Starts the attempt that uses `chain[n]`, `n` being how many came before it. `answers`: the
/// message of a conversation the first attempt takes up.
#[allow(clippy::too_many_arguments)]
pub(crate) fn attempt(
    setup: &Setup,
    ledger: &Ledger,
    task: TaskId,
    role: &str,
    chain: &[String],
    retry_of: Option<&Run>,
    world: &str,
    answers: Option<MessageId>,
) -> Result<RunId, Failure> {
    let n = match retry_of {
        Some(r) => retry_line(ledger, r)?.len(),
        None => 0,
    };
    let spec = chain
        .get(n)
        .ok_or_else(|| Failure::new(format!("{task}: the chain has no model #{}", n + 1)))?;
    let (canon, crew) = match ledger.is_conversation(task).map_err(fail)? {
        true => company(Path::new(world))?,
        false => {
            let canon = open_world(Path::new(world))?;
            let crew = Crew::load(Some(canon.bundle()));
            (Some(canon), crew)
        }
    };
    let role = crew.role(role)?;
    let resolved = resolve(spec, setup.catalog.as_deref(), 0).map_err(Failure::new)?;
    let new = NewRun {
        task,
        origin: Origin::Waking,
        role: role.name.clone(),
        model: spec.clone(),
        plank_set: planks(
            setup,
            role,
            &resolved,
            &rigging(setup, &role.name)?,
            canon.is_some(),
        ),
        world: Some(world.to_owned()),
    };
    let at = Attempt {
        chain: chain.to_vec(),
        retry_of: retry_of.map(|r| r.id),
        goes_on: match (retry_of, answers) {
            (None, None) => taken_up(ledger, task)?,
            _ => None,
        },
    };
    let run = match answers {
        Some(message) => ledger.create_reply(message, &new, &at),
        None => ledger.create_run_with(&new, &at),
    }
    .map_err(fail)?;
    setup.emit(CrewEvent::RunStart {
        task,
        run,
        role: role.name.clone(),
        model: spec.clone(),
        retry_of: retry_of.map(|r| r.id),
    });
    Ok(run)
}

/// The run whose work the first run of `task` goes on with: a limit ended it, and the folder it
/// worked in is still there.
fn taken_up(ledger: &Ledger, task: TaskId) -> Result<Option<RunId>, Failure> {
    let Some(run) = ledger.goes_on(task).map_err(fail)? else {
        return Ok(None);
    };
    let dir = ledger.run_dir(run).map_err(fail)?;
    Ok(elsewhere(dir).is_ok().then_some(run))
}

/// The limit on the turns of a run of `role`, if somebody set one: the command line's, else the
/// lower of what the role's page and the configuration say.
fn turn_limit(setup: &Setup, ledger: &Ledger, role: &Role) -> Result<Option<TurnLimit>, Failure> {
    let limit = |turns, set_by: Phrase| TurnLimit { turns, set_by };
    if let Some(turns) = setup.max_turns {
        return Ok(Some(limit(turns, "`--max-turns`".into())));
    }
    let page = role.source.last().map_or("", String::as_str);
    let role = role
        .turns
        .map(|n| limit(n, Phrase::of(|l| l.limit.page(&page))));
    let configured = ledger.budgets().map_err(fail)?.turns;
    let configured = configured.map(|n| limit(n, Phrase::of(|l| l.limit.config)));
    Ok(role.into_iter().chain(configured).min_by_key(|l| l.turns))
}

/// The rigging in force for a run of `role`: what the night applied, read when the run sets
/// sail and each time it is driven again.
fn rigging(setup: &Setup, role: &str) -> Result<Rigging, Failure> {
    let store = theseus_improve::Store::open(&setup.db).map_err(fail)?;
    theseus_night::rigging(&store, role).map_err(fail)
}

/// The planks every execution of a run carries, beside the engine's own: the binary's, the
/// role's and the model's, and the rigging it runs with. `world`: there is one.
fn planks(setup: &Setup, role: &Role, model: &Resolved, rig: &Rigging, world: bool) -> PlankSet {
    let mut planks = setup.planks.clone();
    planks.0.extend(rig.planks.0.clone());
    planks
        .0
        .insert("theseus".into(), env!("CARGO_PKG_VERSION").into());
    planks.0.insert("role".into(), role.name.clone());
    planks.0.insert("role-spec".into(), role.digest());
    planks
        .0
        .insert("host-api".into(), host_api_hash(&role.grant, world));
    if !world {
        // by this the ledger knows later that no World was read ([`theseus_genesis::place::kept`])
        planks.0.insert("world".into(), "none".into());
    }
    planks.0.insert("model".into(), model.reference.clone());
    if let Some(hash) = &model.turns_hash {
        planks.0.insert("mock-turns".into(), hash.clone());
    }
    planks
}

/// The articles, then the role's prompt: the `prompt/<role>` plank's text where one is in force.
fn system(articles: &str, role: &Role, rig: &Rigging) -> String {
    format!(
        "{articles}\n\n# Your role: {}\n\n{}",
        role.title,
        rig.prompt.as_deref().unwrap_or(&role.prompt)
    )
}

/// A run's last report: its status and summary.
pub(crate) fn report_of(run: &Run) -> Option<(String, String)> {
    let report = run.stop.as_ref()?.pointer("/value/report")?;
    Some((
        report["status"].as_str()?.to_owned(),
        report["summary"].as_str().unwrap_or_default().to_owned(),
    ))
}

/// The last thing the crew of `run` said.
pub(crate) fn last_words(ledger: &Ledger, run: RunId) -> Option<String> {
    let entries = ledger.session(run).ok()?;
    let messages = entries
        .into_iter()
        .rev()
        .filter(|e| e.kind == EntryKind::Message);
    let mut texts = messages.filter_map(|e| match serde_json::from_value(e.body) {
        Ok(theseus_ai::Message::Assistant(m)) => Some(m.text().trim().to_owned()),
        _ => None,
    });
    texts.find(|t| !t.is_empty())
}

/// How a run ended that made no report, to follow "ended": what stopped it, or its last words.
pub fn unreported(ledger: &Ledger, run: &Run) -> Phrase {
    let stop = run.stop.as_ref();
    let error = stop.filter(|s| s["reason"] == "error").map(|s| {
        let e = &s["error"];
        serde_json::from_value::<theseus_ai::AiError>(e.clone()).map_or_else(
            |_| e.to_string().into(),
            |e| Phrase::with(|lang| e.said(lang)),
        )
    });
    if let Some(error) = error {
        return Phrase::with(|lang| lang.came.no_report_error(&error.is(lang)));
    }
    let said = last_words(ledger, run.id);
    match said {
        Some(said) => {
            let said = talk::short(&said, 600);
            Phrase::of(|l| l.came.no_report_words(&said))
        }
        None => Phrase::of(|l| l.came.no_report),
    }
}

/// The rules the user picked, and where the World stands.
fn held_to(ledger: &Ledger, world: &Bundle) -> Result<Held, Failure> {
    let rule = |h: HeldRule| Rule {
        id: h.id.to_string(),
        line: h.way.line(),
        when: h.way.when,
        said_in: h.way.said_in,
    };
    let rules = Rules::read(ledger.reading(), world).map_err(fail)?;
    Ok(Held {
        commit: History::new(world.root()).commit(),
        rules: rules.held.into_iter().map(rule).collect(),
    })
}

/// Refuses a `thread.propose` that asks for a role the crew does not have, before it is
/// recorded; everything else is `then`'s to decide.
struct CrewPolicy {
    roles: BTreeSet<String>,
    then: Box<dyn Policy>,
}

impl Policy for CrewPolicy {
    fn before_effect(&self, call: &HostCall<'_>, grade: Grade, ctx: &RunCtx<'_>) -> Decision {
        let asked = (call.name == "thread.propose")
            .then(|| call.args.first()?.get("role")?.as_str())
            .flatten();
        match asked {
            Some(role) if !self.roles.contains(role) => Decision::Deny {
                reason: format!(
                    "`{role}` is not a crew role; the crew is {}",
                    self.roles.iter().cloned().collect::<Vec<_>>().join(", ")
                ),
            },
            _ => self.then.before_effect(call, grade, ctx),
        }
    }
}

/// Ends the open `run` of a Task the sovereign stopped when no crew drives it: nothing is asked of
/// a model or of the World again.
fn end_stopped(setup: &Setup, ledger: &Ledger, run: RunId) -> Result<(), Failure> {
    let mut engine = Engine::new(Ledger::open(&setup.db).map_err(fail)?);
    let observer = setup.observer.clone();
    engine.subscribe(move |event| {
        observer(Signal::Host {
            run: Some(run),
            event,
        })
    });
    end_calls(&mut engine, run)?;
    let mut transcript = LedgerTranscript {
        ledger,
        run,
        task: ledger.run(run).map_err(fail)?.task,
        // nothing is shown to anyone any more
        sight: Sight::of(ledger, run, Vec::new(), None)?,
        opening: None,
    };
    let exit = Exit::Ended(theseus_loop::abort(&mut transcript).map_err(fail)?);
    (setup.observer)(Signal::Loop {
        run,
        event: &LoopEvent::AgentEnd { exit },
    });
    Ok(())
}

/// Ends what a stopped `run` left of its calls: one a crash cut off, or one that waits for the
/// sovereign.
fn end_calls(engine: &mut Engine, run: RunId) -> Result<(), Failure> {
    for id in engine.ledger.unfinished_calls(run).map_err(fail)? {
        end_execution(engine, id)?;
    }
    Ok(())
}

/// Ends an execution whose work was stopped. If it waits for the sovereign, their word to stop is
/// the answer.
pub(crate) fn end_execution(engine: &mut Engine, id: ExecutionId) -> Result<(), Failure> {
    let status = |engine: &Engine| -> Result<Status, Failure> {
        Ok(engine.ledger.execution(id).map_err(fail)?.status)
    };
    if status(engine)? == Status::Parked {
        let open = engine.ledger.open_petitions().map_err(fail)?;
        for p in open.iter().filter(|p| p.execution == id) {
            engine.answer(p.id, STOPPED).map_err(fail)?;
        }
    }
    if status(engine)? == Status::Running {
        engine.abort(id, Vec::new()).map_err(fail)?;
    }
    Ok(())
}

/// Runs (or resumes) the loop of `run` until it ends or waits on the sovereign.
async fn drive(setup: &Setup, run_id: RunId) -> Result<Exit, Failure> {
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    let run = ledger.run(run_id).map_err(fail)?;
    let task = ledger.task(run.task).map_err(fail)?;
    // Asked before a model is: the engine would refuse the first script.
    if run.origin == Origin::Waking && !ledger.is_conversation(task.id).map_err(fail)? {
        elsewhere(ledger.run_dir(run_id).map_err(fail)?).map_err(Failure::new)?;
    }
    let talks = ledger.is_conversation(task.id).map_err(fail)?;
    let (canon, crew) = match &run.world {
        Some(world) if talks => company(Path::new(world))?,
        Some(world) => {
            let canon = open_world(Path::new(world))?;
            let crew = Crew::load(Some(canon.bundle()));
            (Some(canon), crew)
        }
        None => (None, Crew::load(None)),
    };
    let canon = canon.map(Rc::new);
    let role = crew.role(&run.role)?.clone();
    // A run taken up again may find its model gone. It stays open until that is there again, rather
    // than end by a failure it could have waited out.
    if let Some(why) = unreachable(setup, &ledger, &run)? {
        return Err(Failure::new(why));
    }
    // Canned turns this run's own model already played; a retry's trunk was another model's.
    // A run that answers a message goes on from the conversation before it.
    let message = ledger.message_of(run_id).map_err(fail)?;
    let answered = match &message {
        // only canned turns are counted, and counting reads the whole talk
        Some(_) if !run.model.starts_with("mock:") => 0,
        Some(_) => talk::played(&ledger, task.id, &run.model)?,
        None => ledger
            .session(run_id)
            .map_err(fail)?
            .iter()
            .filter(|e| {
                e.run == run_id && e.kind == EntryKind::Message && e.body["role"] == "assistant"
            })
            .count(),
    };
    let resolved = resolve(&run.model, setup.catalog.as_deref(), answered).map_err(Failure::new)?;

    let mut rig = rigging(setup, &role.name)?;
    if talks && canon.is_none() {
        // what was learned to say is about offering work
        rig.prompt = None;
    }
    let mut engine = Engine::new(Ledger::open(&setup.db).map_err(fail)?);
    engine.grant = role.grant.clone();
    engine.lang = setup.speaks.now();
    engine.planks = planks(setup, &role, &resolved, &rig, canon.is_some());
    let cancel = setup.cancel.clone();
    engine.stopped = Box::new(move || cancel.is_cancelled());
    engine.canon.clone_from(&canon);
    engine.policy = Box::new(CrewPolicy {
        roles: crew
            .names()
            .filter(|n| *n != VOICE)
            .map(str::to_owned)
            .collect(),
        then: Box::new(Yolo),
    });
    let observer = setup.observer.clone();
    engine.subscribe(move |event| {
        observer(Signal::Host {
            run: Some(run_id),
            event,
        })
    });

    let mut declarations = engine.declarations();
    if !rig.prelude.is_empty() {
        declarations.push_str(&format!(
            "\n\n// Procedures in force, declared ahead of every script you run:\n{}",
            rig.prelude
        ));
    }
    // What a limit ended and this work goes on with is not of this Task's own runs.
    let line = retry_line(&ledger, &run)?;
    let mut trunk = ledger.session(run_id).map_err(fail)?;
    let own_from = trunk.iter().position(|e| line.contains(&e.run));
    let begun = own_from.is_some();
    trunk.truncate(own_from.unwrap_or(trunk.len()));
    let sees = resolved.model.accepts_images();
    let mut told = Vec::new();
    let (articles, before, prompt, own, mut pictures) = match &message {
        Some(m) => {
            let own = ledger.attachments(m.id).map_err(fail)?;
            if !own.is_empty() && !sees {
                return blind(setup, &ledger, run_id, &resolved.model.name);
            }
            let (before, cut, pictures) = talk::history(&ledger, m, &own)?;
            let mut articles = match canon {
                Some(_) => talk::ARTICLES.replace(talk::ROLES, crew.to_offer().trim_end()),
                None => first_talk::ARTICLES.to_owned(),
            };
            if cut > 0 {
                articles.push_str(&format!(
                    "\n- The oldest {cut} messages of this conversation and their answers are no longer shown to you. Say so when they matter."
                ));
            }
            let bundle = canon.as_deref().map(Canon::bundle);
            let brief = talk::brief(setup, &ledger, m, bundle, run.world.as_deref())?;
            (articles, before, brief, own, pictures)
        }
        None => {
            let along = pictures::taken_along(&ledger, task.id, &resolved.reference)?;
            let world = canon.as_deref().map(Canon::bundle);
            let words = ledger.words_to(task.id).map_err(fail)?;
            let mut briefing = briefing(&ledger, &task, world, &words)?;
            told = words.iter().map(|w| w.id).collect();
            if !begun && let Some(world) = world {
                let held = held_to(&ledger, world)?;
                ledger.hold_to(run_id, &held).map_err(fail)?;
            }
            let own: Vec<_> = along
                .iter()
                .filter(|(p, _)| !pictures::is_in(&trunk, p))
                .map(|(p, _)| p.clone())
                .collect();
            if let Some(shown) = own.first() {
                briefing.insert_str(0, &with_pictures(&ledger, task.id, shown)?);
            }
            (ARTICLES.to_owned(), Vec::new(), briefing, own, along)
        }
    };
    if message.is_some() {
        pictures.extend(own.iter().map(|p| (p.clone(), None)));
    }
    let name = resolved.model.name.clone();
    let sight = Sight::of(&ledger, run_id, pictures, (!sees).then_some(&*name))?;
    let history = before
        .into_iter()
        .map(|m| sight.message(m))
        .collect::<Result<_, _>>()?;
    let opening = pictures::message(&own, &prompt);
    let prompt = sight.message(opening.clone())?;
    let mut config = Config {
        turn_limit: turn_limit(setup, &ledger, &role)?,
        goes_on_from: trunk.len(),
        history,
        ..Config::new(system(&articles, &role, &rig), declarations)
    };
    // Requests that repeat a prefix share a name, also after a resume, so that hosts that route by
    // it find the cache. Each answer of a conversation is a run of its own over the same history.
    config.options.session = Some(match &message {
        Some(m) => m.conversation.to_string(),
        None => run_id.to_string(),
    });
    let mut agent = Agent::new(resolved.client, resolved.model, config);
    agent.cancel_with(setup.cancel.clone());
    let observer = setup.observer.clone();
    agent.subscribe(move |event| observer(Signal::Loop { run: run_id, event }));
    agent.meter(LedgerMeter {
        ledger: Ledger::open(&setup.db).map_err(fail)?,
        run: run_id,
    });
    let mut executor = HostExecutor {
        engine,
        prelude: rig.prelude,
        run: run_id,
        origin: run.origin,
        role: run.role.clone(),
        model: run.model.clone(),
    };
    let mut transcript = LedgerTranscript {
        ledger: &ledger,
        run: run_id,
        task: task.id,
        sight,
        opening: (!begun).then_some((opening, told)),
    };
    let outcome = agent
        .run(&mut transcript, &mut executor, prompt)
        .await
        .map_err(fail)?;
    if outcome.exit == Exit::Ended(StopReason::Aborted)
        && ledger.is_stopped(task.id).map_err(fail)?
    {
        end_calls(&mut executor.engine, run_id)?;
    }
    Ok(outcome.exit)
}

/// Ends `run`, whose model turned out to take no pictures although the message it answers has some:
/// nothing was asked of it, and the next model of the chain is tried.
fn blind(setup: &Setup, ledger: &Ledger, run: RunId, name: &str) -> Result<Exit, Failure> {
    let blind = pictures::blind_words(name);
    let stop = StopReason::Error {
        error: AiError::Config {
            message: Phrase::with(|lang| lang.talk.picture_not_sent(&blind.is(lang))),
        },
    };
    ledger
        .append_session(run, &[(EntryKind::End, json!(stop))])
        .map_err(fail)?;
    let exit = Exit::Ended(stop);
    let event = LoopEvent::AgentEnd { exit: exit.clone() };
    (setup.observer)(Signal::Loop { run, event: &event });
    Ok(exit)
}

/// The status a Task's own work earned: its last run's report, or `failed` for a run that ended
/// without one and for a Task the sovereign stopped before it had a run. `None` while it has not
/// earned one: no run ended yet, or the last ended by a provider failure with a model left to
/// retry on (`Dispatch.tla` `HasOwn`). A Task the night
/// tends (its runs are dreams, which end in a morning report, not a crew's) and a conversation
/// earn none: they stand.
fn own(ledger: &Ledger, task: TaskId) -> Result<Option<TaskStatus>, Failure> {
    let stopped = ledger.is_stopped(task).map_err(fail)?;
    let Some(last) = ledger.runs_of(task).map_err(fail)?.pop() else {
        return Ok(stopped.then_some(TaskStatus::Failed));
    };
    if ledger.is_conversation(task).map_err(fail)? {
        return Ok(None);
    }
    if last.origin == Origin::Dream
        || last.status == RunStatus::Running
        || retry_due(ledger, &last)?
    {
        return Ok(None);
    }
    Ok(Some(
        report_of(&last)
            .and_then(|(status, _)| status.parse().ok())
            .unwrap_or(TaskStatus::Failed),
    ))
}

/// A Task's status from its own and its children's: still `active` while any child is not
/// finished; `done` only if everything is; `blocked` if anything is; `failed` if everything
/// failed; `partial` otherwise.
pub fn rollup(own: TaskStatus, children: &[TaskStatus]) -> TaskStatus {
    use TaskStatus::*;
    let all = || std::iter::once(own).chain(children.iter().copied());
    if all().any(|s| matches!(s, Proposed | Active)) {
        Active
    } else if all().all(|s| s == Done) {
        Done
    } else if all().any(|s| s == Blocked) {
        Blocked
    } else if all().all(|s| s == Failed) {
        Failed
    } else {
        Partial
    }
}

/// Sets `task`'s status from its own work and its children's, then its parent's, up to the top.
/// It reads children and writes their parent, so this process does it one Task at a time.
pub fn settle(setup: &Setup, ledger: &Ledger, task: TaskId) -> Result<(), Failure> {
    let _one = setup.fleet.settling();
    let mut at = Some(task);
    while let Some(id) = at {
        let t = ledger.task(id).map_err(fail)?;
        if let Some(own) = own(ledger, id)? {
            let mut children = Vec::new();
            for c in ledger.children(id).map_err(fail)? {
                // its new try counts in its place
                if !ledger.tried(c.id).map_err(fail)? {
                    children.push(c.status);
                }
            }
            let status = rollup(own, &children);
            if status != t.status {
                ledger.set_task_status(id, status).map_err(fail)?;
                setup.emit(CrewEvent::TaskSettled { task: id, status });
                if let Some(voyage) = closed_voyage(ledger, id)? {
                    setup.emit(CrewEvent::VoyageClosed { voyage });
                }
            }
        }
        at = t.parent;
    }
    Ok(())
}

/// A run's model requests, metered in the ledger: each is a spend row of the run's turn, and the
/// loop stops for budget once a budget binding the run (its own, its Task's, the day's) ran out.
struct LedgerMeter {
    ledger: Ledger,
    run: RunId,
}

impl Meter for LedgerMeter {
    fn exhausted(&mut self) -> Result<Option<Value>, MeterError> {
        Ok(self.ledger.overrun(Some(self.run))?.map(|o| json!(o)))
    }

    fn spent(&mut self, s: &Spent<'_>) -> Result<(), MeterError> {
        let (u, m) = (&s.message.usage, &s.message.model);
        self.ledger.record_spend(&NewSpend {
            by: Spender::Turn {
                run: self.run,
                turn: s.turn,
            },
            model: format!("{}/{}", m.provider, m.id),
            tokens: Tokens {
                input: u.input,
                output: u.output,
                cache_read: u.cache_read,
                cache_write: u.cache_write,
            },
            cost: s.priced.then_some(u.cost.total),
        })?;
        Ok(())
    }
}

/// Where a run's end keeps the words of an answer that never finished ([`Entry::Cut`]).
const SAID: &str = "said";

/// What the model had said of an answer that never finished, in the `stop` it ended with.
pub(crate) fn said_before_the_end(stop: &Value) -> Option<&str> {
    stop[SAID].as_str().filter(|s| !s.is_empty())
}

/// A run's transcript, in the ledger's append-only `session_entries`.
pub(crate) struct LedgerTranscript<'a> {
    pub ledger: &'a Ledger,
    pub run: RunId,
    pub task: TaskId,
    pub sight: Sight<'a>,
    /// The first message of a run with nothing of its own yet, its pictures by their hash, and the
    /// words of the sovereign it tells.
    pub opening: Option<(Value, Vec<WordId>)>,
}

impl Transcript for LedgerTranscript<'_> {
    type Error = Failure;

    fn load(&self) -> Result<Vec<Entry>, Failure> {
        self.ledger
            .session(self.run)
            .map_err(fail)?
            .into_iter()
            .flat_map(|e| match e.kind {
                EntryKind::Message => vec![self.sight.message(e.body).map(Entry::Message)],
                EntryKind::End => {
                    let cut = said_before_the_end(&e.body).map(|s| Ok(Entry::Cut(s.to_owned())));
                    let end = serde_json::from_value(e.body.clone())
                        .map(Entry::End)
                        .map_err(fail);
                    cut.into_iter().chain([end]).collect()
                }
            })
            .collect::<Result<_, _>>()
            .map_err(|e| Failure::new(format!("{}: unreadable transcript entry: {e}", self.run)))
    }

    fn append(&mut self, entries: &[Entry]) -> Result<(), Failure> {
        if let [Entry::Message(Message::User { .. })] = entries
            && let Some((briefing, told)) = self.opening.take()
        {
            return (self.ledger)
                .append_briefing(self.run, &briefing, &told)
                .map_err(fail);
        }
        self.ledger
            .append_session(self.run, &rows(entries))
            .map_err(fail)
    }

    fn append_heard(
        &mut self,
        entries: &[Entry],
        end: Option<StopReason>,
    ) -> Result<Vec<Entry>, Failure> {
        let reported = matches!(end, Some(StopReason::Concluded { .. }));
        let say = |words: &[Word]| {
            let text = heard(self.ledger, self.task, words, reported);
            json!(Message::user(text))
        };
        let told = self
            .ledger
            .append_session_heard(
                self.run,
                &rows(entries),
                end.as_ref().map(|e| json!(e)),
                say,
            )
            .map_err(fail)?;
        let mut all = entries.to_vec();
        match told {
            Some(message) => all.push(Entry::Message(self.sight.message(message)?)),
            None => all.extend(end.map(Entry::End)),
        }
        Ok(all)
    }
}

/// `entries` as the ledger keeps them.
fn rows(entries: &[Entry]) -> Vec<(EntryKind, Value)> {
    let mut rows = Vec::with_capacity(entries.len());
    let mut cut = None;
    for e in entries {
        rows.push(match e {
            Entry::Message(m) => (EntryKind::Message, json!(m)),
            // no entry of its own: it is part of how the run ended
            Entry::Cut(said) => {
                cut = Some(said);
                continue;
            }
            Entry::End(r) => {
                let mut end = json!(r);
                if let Some(said) = cut.take() {
                    end[SAID] = json!(said);
                }
                (EntryKind::End, end)
            }
        });
    }
    rows
}

/// Runs a `run` call as an execution bound to the call id: the first request creates and runs
/// it, a later one (after a crash, or once a petition is answered) resumes it or reads its
/// stored outcome. A script never runs twice for one call.
struct HostExecutor {
    engine: Engine,
    /// The procedures in force, declared ahead of each script.
    prelude: String,
    run: RunId,
    origin: Origin,
    role: String,
    model: String,
}

impl HostExecutor {
    fn execute_now(&mut self, call: &RunCall) -> Result<Executed, Failure> {
        let launch = Launch {
            code: format!("{}{}", self.prelude, call.code),
            origin: self.origin,
            role: self.role.clone(),
            model: Some(model_alias(&self.model)),
            run_id: None,
        };
        let id = self
            .engine
            .start_call(launch, self.run, &call.id.0)
            .map_err(fail)?;
        let execution = self.engine.ledger.execution(id).map_err(fail)?;
        let outcome = match execution.status {
            Status::Running => self.engine.run(id).map_err(fail)?,
            Status::Parked => return Ok(Executed::Suspended),
            Status::Done | Status::Failed | Status::Diverged => {
                let stored = execution
                    .outcome
                    .ok_or_else(|| Failure::new(format!("{id} ended without an outcome")))?;
                serde_json::from_value(stored)
                    .map_err(|e| Failure::new(format!("{id}: unreadable outcome: {e}")))?
            }
        };
        Ok(match outcome {
            RunOutcome::Parked { .. } => Executed::Suspended,
            other => Executed::Finished(RunOutput {
                exits: exits(&self.engine.ledger, id).map_err(fail)?,
                ..output(id, other)
            }),
        })
    }
}

impl Executor for HostExecutor {
    type Error = Failure;

    fn execute(
        &mut self,
        call: &RunCall,
        _cancel: &CancellationToken,
    ) -> impl Future<Output = Result<Executed, Failure>> {
        let result = self.execute_now(call);
        async move { result }
    }
}

/// The short model name a signer carries: the alias, or `mock` for canned turns.
pub fn model_alias(spec: &str) -> String {
    if spec.starts_with("mock:") {
        "mock".into()
    } else {
        spec.into()
    }
}

/// The exit codes of the commands `id` ran that were not 0, the first few.
fn exits(ledger: &Ledger, id: ExecutionId) -> theseus_host::ledger::Result<Vec<i64>> {
    const MOST: usize = 10;
    let journal = ledger.journal(id)?;
    let ran = journal.iter().filter(|call| call.key.name == "sh");
    let codes = ran.filter_map(|call| call.result.as_ref()?.pointer("/ok/code")?.as_i64());
    Ok(codes.filter(|code| *code != 0).take(MOST).collect())
}

/// What the model is told an execution produced.
fn output(id: ExecutionId, outcome: RunOutcome) -> RunOutput {
    let finished =
        |value: Value, console: Vec<String>, error: Option<ToolError>, concludes| RunOutput {
            reference: Some(id.to_string()),
            value,
            console,
            error,
            exits: Vec::new(),
            concludes,
        };
    match outcome {
        RunOutcome::Done {
            completion: Completion::Return(v),
            console,
        } => finished(v, console, None, false),
        RunOutcome::Done {
            completion: Completion::Report(r),
            console,
        } => finished(json!({ "report": r }), console, None, true),
        RunOutcome::Failed { error, console } => finished(
            Value::Null,
            console,
            Some(ToolError {
                name: error.name,
                message: error.message,
            }),
            false,
        ),
        RunOutcome::Diverged { seq, expected, got } => finished(
            Value::Null,
            Vec::new(),
            Some(ToolError {
                name: "Diverged".into(),
                message: format!(
                    "on replay, call #{seq} was {got:?} but the journal holds {expected:?}; the execution stopped and its journal is unchanged"
                ),
            }),
            false,
        ),
        RunOutcome::Parked { .. } => unreachable!("a parked execution suspends the call"),
    }
}
