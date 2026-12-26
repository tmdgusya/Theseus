//! What Theseus may offer the sovereign to do on the bridge: one table. `bridge.offer` puts
//! entries of it on a card in the conversation and does nothing else. The bridge carries one out
//! as if the sovereign had typed its line, and only after they chose it on the card
//! (`spec/ConversationActs.tla`); no autonomy changes that.
//!
//! To let Theseus offer a new command, add one entry to [`ACTIONS`]. The declarations the model
//! sees are generated from the table, and so are the card's words.
//!
//! The card must say exactly what will happen, in the words that will be used: it is what the
//! sovereign agrees to.

use std::fmt::{Display, Write as _};

use serde_json::{Value, json};
use theseus_lang::{Lang, Phrase, Texts};
use theseus_ledger::{
    ActOption, KeptRule, MAX_WORD, ProposalId, Ref, TalkKind, Task, TaskId, TaskStatus, Tells,
};
use theseus_script::ScriptError;

use theseus_canon::Status;

use crate::brief;
use crate::goal::GoalOrder;
use crate::keep;
use crate::registry::Call;

/// The one function that puts a card in the conversation. Only the role that talks with the
/// sovereign may have it.
pub const OFFER: &str = "bridge.offer";

/// Most options on one card.
const OPTIONS: usize = 4;
/// Longest text an action takes, in characters.
const TEXT: usize = 300;

/// An argument as it goes in the command, and as people call it.
#[derive(Default)]
pub(crate) struct Arg {
    pub typed: String,
    pub called: Phrase,
    /// What to know before choosing, in place of the action's own note.
    pub note: Option<Phrase>,
    pub keeps: Option<KeptRule>,
    pub tells: Option<Tells>,
}

/// What an action needs to be told in `with`.
pub struct Wants {
    /// Its TypeScript type; for one that takes `fields`, all of them.
    ts: &'static str,
    /// It takes fields of its own beside `do`, and no `with`.
    fields: bool,
    /// Reads it, and refuses what does not exist or cannot be chosen now.
    read: fn(&Call<'_>, &Value) -> Result<Arg, String>,
}

/// One thing the bridge can do.
pub struct Action {
    /// What the model writes in `do`.
    pub name: &'static str,
    pub wants: Option<&'static Wants>,
    /// The command it stands for; `{}` is the argument.
    pub line: &'static str,
    /// The words on the button: what choosing it does, in at most 14 columns or so.
    pub button: fn(Lang) -> &'static str,
    /// What will happen, in words a newcomer understands: the card's head. It is given the argument
    /// as people call it.
    pub says: fn(Lang, &dyn Display) -> String,
    /// What to know before choosing: what it costs, what stays, that it cannot be undone.
    pub note: Option<fn(Lang) -> String>,
    /// It only shows something and changes nothing: the bridge opens it without a choice.
    pub look: bool,
}

fn text(v: &Value) -> Result<&str, String> {
    v.as_str().map(str::trim).ok_or("`with` is a string".into())
}

fn task(call: &Call<'_>, v: &Value) -> Result<Task, String> {
    let s = text(v)?;
    let id = s.strip_prefix("task/").and_then(|n| n.parse().ok());
    let id = TaskId(id.ok_or_else(|| format!("{s:?} is not a TaskId (\"task/N\")"))?);
    call.ledger
        .task(id)
        .map_err(|_| format!("{id} does not exist"))
}

fn named(t: &Task) -> Arg {
    Arg {
        typed: t.id.to_string(),
        called: quoted(&t.title),
        ..Arg::default()
    }
}

/// A name somebody gave, in the marks it stands in.
fn quoted(name: &str) -> Phrase {
    format!("“{name}”").into()
}

/// Why nothing is done with an offer whose place a newer one took.
fn replaced(call: &Call<'_>, t: &Task) -> String {
    let newer = call.ledger.newer_offer(t.id).ok().flatten();
    let newer = newer.map_or_else(|| "a newer offer".to_owned(), |n| n.to_string());
    format!("{newer} took the place of {}, which never starts", t.id)
}

/// Work that has started. Whether it can still be stopped is weighed when the card is shown.
pub static WORK: Wants = Wants {
    ts: "TaskId",
    fields: false,
    read: |call, v| {
        let t = task(call, v)?;
        if call.ledger.is_conversation(t.id).unwrap_or(false) {
            return Err(format!("{} is a conversation, not work", t.id));
        }
        if t.status == TaskStatus::Proposed {
            return Err(format!("{} has not started", t.id));
        }
        if t.status == TaskStatus::Replaced {
            return Err(replaced(call, &t));
        }
        Ok(named(&t))
    },
};

/// What the talk settled, for the crew of work under way (`spec/PassedOn.tla` `Offer`): words of the
/// sovereign's, whole sentences of them, and what Theseus adds, apart.
pub static TELL: Wants = Wants {
    ts: "task: TaskId; said?: string[]; added?: string[]; again?: true",
    fields: true,
    read: |call, asked| {
        let e = |e: theseus_ledger::Error| match e {
            theseus_ledger::Error::Told(why) => why.en().into(),
            theseus_ledger::Error::Invalid(why) => why,
            e => e.to_string(),
        };
        let t = task(call, &asked["task"])?;
        if !call.ledger.takes_words(t.id).map_err(e)? {
            return Err(match t.status {
                TaskStatus::Proposed => {
                    format!("{} has not started; offer it anew with what they add", t.id)
                }
                TaskStatus::Active => format!("nobody will work on {} any more", t.id),
                _ => format!("{} has ended; offer `again`, or new work", t.id),
            });
        }
        let lines = |key| {
            let given = asked.as_object().and_then(|a| brief::lines(a, key));
            given.ok_or_else(|| format!("`{key}` is a list of strings"))
        };
        let (quotes, added) = (lines("said")?, lines("added")?);
        if quotes.is_empty() && added.is_empty() {
            return Err("needs `said`, their words, or `added`, what you add".into());
        }
        brief::fits(quotes.iter().map(String::as_str), &added, MAX_WORD)?;
        let spoken = call.ledger.spoken(keep::conversation(call)?).map_err(e)?;
        let said = brief::quoted(&spoken, &quotes)?;
        brief::fits(said.iter().map(|q| q.sentence.as_str()), &added, MAX_WORD)?;
        let pasted: Vec<_> = said.iter().filter_map(|q| q.pasted.clone()).collect();
        let tells = Tells {
            task: t.id,
            brief: brief::brief(said, added),
        };
        let again = asked["again"] == true;
        call.ledger
            .can_offer_to_tell(call.execution.id, call.seq, &tells, again)
            .map_err(e)?;
        Ok(Arg {
            typed: format!("{} {}", t.id, tells.brief.line()),
            // its card shows the rest apart: whose words are whose
            called: Phrase::of(|l| l.can.crew_of(&t.title)),
            note: (!pasted.is_empty()).then(|| {
                Phrase::with(|l| {
                    let mut said: Vec<_> = pasted.iter().map(|p| l.can.you_pasted(p)).collect();
                    said.push(l.can.tell_note.into());
                    said.join("\n")
                })
            }),
            tells: Some(tells),
            ..Arg::default()
        })
    },
};

/// Work offered in a conversation that ended undone and was not tried again.
pub static UNDONE: Wants = Wants {
    ts: "TaskId",
    fields: false,
    read: |call, v| {
        let t = task(call, v)?;
        let e = |e: theseus_ledger::Error| e.to_string();
        let offered = match t.parent {
            Some(p) => call.ledger.is_conversation(p).map_err(e)?,
            None => false,
        };
        let why = match t.status {
            _ if !offered => "was not offered in a conversation; offer the work anew instead",
            TaskStatus::Proposed => "has not started",
            TaskStatus::Replaced => return Err(replaced(call, &t)),
            TaskStatus::Active => "is under way",
            TaskStatus::Done => "is done; offer new work instead",
            _ if call.ledger.tried(t.id).map_err(e)? => "was tried again already",
            _ => return Ok(named(&t)),
        };
        Err(format!("{} {why}", t.id))
    },
};

/// The work whose card is brought to the box, unless this answer puts something else there: the
/// newest that the answer before offered, while it can start (`Conversation::brought_back` in the
/// terminal). A card from before that stays where it is in the talk.
fn in_front(call: &Call<'_>, talk: TaskId) -> Result<Option<TaskId>, theseus_ledger::Error> {
    let run = call.ledger.run_of(call.execution.id)?;
    let message = run
        .map(|r| call.ledger.message_of(r))
        .transpose()?
        .flatten();
    let Some(message) = message.filter(|m| m.conversation == talk) else {
        return Ok(None);
    };
    let log = call.ledger.talk(talk)?;
    let said = log.iter().filter(|l| l.kind == TalkKind::Said);
    let Some(before) = said.take_while(|l| l.id < message.id).last() else {
        return Ok(None);
    };
    let put_off = |t: &Task| {
        let mut said = log.iter();
        said.any(|l| l.kind == TalkKind::NotYet && l.offer == Some(t.id))
    };
    let done = |id: &TaskId| {
        let task = call.ledger.task(*id);
        task.is_ok_and(|t| t.status == TaskStatus::Done)
    };
    let mut offers = call.ledger.offers(before.id)?.into_iter().rev();
    Ok(offers
        .find(|t| t.status == TaskStatus::Proposed && !put_off(t) && t.after.iter().all(done))
        .map(|t| t.id))
}

/// Work offered in a conversation and not started: put off, or offered in an earlier one.
pub static OFFERED: Wants = Wants {
    ts: "TaskId",
    fields: false,
    read: |call, v| {
        let t = task(call, v)?;
        if t.status == TaskStatus::Replaced {
            return Err(replaced(call, &t));
        }
        let talk = t
            .parent
            .filter(|p| call.ledger.is_conversation(*p).unwrap_or(false));
        let Some(talk) = talk.filter(|_| t.status == TaskStatus::Proposed) else {
            return Err(format!(
                "{} is {}; only work offered in a conversation and not started can be started here",
                t.id, t.status
            ));
        };
        for before in &t.after {
            let before = call.ledger.task(*before).map_err(|e| e.to_string())?;
            if before.status != TaskStatus::Done {
                return Err(format!(
                    "{} comes after {} \"{}\", which is {}, so it cannot start yet; its card offers it once that is done",
                    t.id, before.id, before.title, before.status
                ));
            }
        }
        if in_front(call, talk).map_err(|e| e.to_string())? == Some(t.id) {
            return Err(format!(
                "the card of {} is already in front of them, just above the box; tell them to pick “{}” there",
                t.id, call.lang.act.start_it
            ));
        }
        Ok(named(&t))
    },
};

/// Started work with parts that wait for the sovereign. The command names every one of them, so
/// the card starts what it shows and no more (Parts.tla `StartParts`).
pub static SPLIT: Wants = Wants {
    ts: "TaskId",
    fields: false,
    read: |call, v| {
        let t = task(call, v)?;
        let waiting = call.ledger.waiting_parts().map_err(|e| e.to_string())?;
        let parts: Vec<_> = waiting.iter().filter(|p| p.work == t.id).collect();
        let all = theseus_ledger::picked_with(parts.iter().copied());
        if all.is_empty() {
            return Err(match parts.iter().find_map(|p| p.barred) {
                Some(bar) => format!(
                    "what waits of {} comes after {bar}, which has to be over and done first",
                    t.id
                ),
                None => format!("no part of {} waits to be started", t.id),
            });
        }
        let ids: Vec<_> = all.iter().map(ToString::to_string).collect();
        let mut titles = Vec::new();
        for id in &all {
            let part = call.ledger.task(*id).map_err(|e| e.to_string())?;
            let mut about = Vec::new();
            if !parts.iter().any(|p| p.task == *id) {
                about.push(Phrase::of(|l| l.can.once_more));
            }
            if part.serves != t.serves {
                let goal = call.canon.and_then(|c| c.bundle().read(&part.serves));
                let goal = goal
                    .and_then(|g| g.title.as_deref())
                    .unwrap_or(&part.serves);
                about.push(Phrase::of(|l| l.can.for_goal(&goal)));
            }
            titles.push((part.title, about));
        }
        Ok(Arg {
            typed: ids.join(" "),
            called: Phrase::with(|lang| {
                let part = |(title, about): &(String, Vec<Phrase>)| {
                    let about: Vec<_> = about.iter().map(|a| a.is(lang)).collect();
                    match about.is_empty() {
                        true => format!("“{title}”"),
                        false => format!("“{title}” ({})", about.join(", ")),
                    }
                };
                let all: Vec<_> = titles.iter().map(part).collect();
                lang.can.parts_of(&t.title, &all.join(", "))
            }),
            ..Arg::default()
        })
    },
};

/// Another conversation than this one.
pub static TALK: Wants = Wants {
    ts: "TaskId",
    fields: false,
    read: |call, v| {
        let t = task(call, v)?;
        let earlier = call
            .ledger
            .earlier_conversations()
            .map_err(|e| e.to_string())?;
        let first = earlier
            .iter()
            .find(|m| m.conversation == t.id)
            .ok_or_else(|| format!("{} is not an earlier conversation", t.id))?;
        let words: Vec<&str> = first
            .text
            .as_deref()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        let mut called: String = words.join(" ").chars().take(60).collect();
        if called.len() < words.join(" ").len() {
            called.push('…');
        }
        Ok(Arg {
            typed: t.id.to_string(),
            called: quoted(&called),
            ..Arg::default()
        })
    },
};

/// Anything that has a reason behind it: a record, a Task, or something the World holds.
pub static RECORD: Wants = Wants {
    ts: "Ref | TaskId | ConceptId",
    fields: false,
    read: |call, v| {
        let s = text(v)?;
        if s.starts_with("task/") {
            return Ok(named(&task(call, v)?));
        }
        let known = match s.parse::<Ref>() {
            Ok(r) => call.ledger.origin_of(&r).is_ok_and(|o| o.is_some()),
            Err(_) => call.canon.is_some_and(|c| c.bundle().read(s).is_some()),
        };
        if !known {
            return Err(format!("{s} does not exist"));
        }
        Ok(Arg {
            typed: s.to_owned(),
            called: s.into(),
            ..Arg::default()
        })
    },
};

/// Something the World holds, by its ConceptId.
pub static CONCEPT: Wants = Wants {
    ts: "ConceptId",
    fields: false,
    read: |call, v| {
        let s = text(v)?;
        let held = call.canon.and_then(|c| c.bundle().read(s));
        let concept = held.ok_or_else(|| format!("{s} does not exist"))?;
        Ok(Arg {
            typed: s.to_owned(),
            called: quoted(concept.title.as_deref().unwrap_or(s)),
            ..Arg::default()
        })
    },
};

/// Dollars, as the user or the model writes them: `2`, `$2.50`.
pub fn dollars(text: &str) -> Result<f64, String> {
    let n = text.trim().trim_start_matches('$').parse::<f64>().ok();
    n.filter(|n| n.is_finite() && *n >= 0.01 && *n <= 1e6)
        .ok_or_else(|| format!("{text:?} is not a number of dollars, such as 2 or 2.50"))
}

/// What a day may cost.
pub static DOLLARS: Wants = Wants {
    ts: "number /* US dollars */",
    fields: false,
    read: |_, v| {
        let n = dollars(&v.as_str().map_or_else(|| v.to_string(), str::to_owned))?;
        Ok(Arg {
            typed: format!("{n:.2}"),
            called: format!("${n:.2}").into(),
            ..Arg::default()
        })
    },
};

/// Words of the sovereign's, on one line.
pub static WORDS: Wants = Wants {
    ts: "string",
    fields: false,
    read: |_, v| {
        let text = text(v)?.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || text.chars().count() > TEXT {
            return Err(format!("needs 1 to {TEXT} characters of text"));
        }
        Ok(Arg {
            called: quoted(&text),
            typed: text,
            ..Arg::default()
        })
    },
};

/// `{ goal, by?, doneWhen? }`, or the words alone, as a goal that is set `soon` or not.
fn goal(v: &Value, soon: bool) -> Result<Arg, String> {
    let part = |name: &str| match &v[name] {
        Value::Null => Ok(None),
        part => text(part)
            .map(|s| Some(s.split_whitespace().collect::<Vec<_>>().join(" ")))
            .map_err(|_| format!("`{name}` is a string")),
    };
    let order = match v {
        Value::String(words) => GoalOrder {
            words: words.split_whitespace().collect::<Vec<_>>().join(" "),
            soon,
            by: None,
            done_when: None,
        },
        _ => GoalOrder {
            words: part("goal")?.ok_or("needs { goal: string }")?,
            soon,
            by: part("by")?,
            done_when: part("doneWhen")?,
        },
    };
    let typed = order.to_string();
    // the card says one thing and the command must do the same
    if GoalOrder::parse(&typed).map_err(|e| e.en().to_owned())? != order {
        return Err("say it without \" | \"".into());
    }
    Ok(Arg {
        called: Phrase::with(|lang| order.called(lang)),
        typed,
        ..Arg::default()
    })
}

const GOAL: &str = "string | { goal: string; by?: string /* YYYY-MM-DD */; doneWhen?: string }";

/// A goal in the sovereign's words, and what they said about when and how it is reached.
pub static AIM: Wants = Wants {
    ts: GOAL,
    fields: false,
    read: |_, v| goal(v, false),
};

/// The same, for the next days or weeks.
pub static AIM_SOON: Wants = Wants {
    ts: GOAL,
    fields: false,
    read: |_, v| goal(v, true),
};

fn set_goal(call: &Call<'_>, v: &Value, over: bool) -> Result<Arg, String> {
    let s = text(v)?;
    let held = call.canon.and_then(|c| c.bundle().read(s));
    let c = held.ok_or_else(|| format!("{s} does not exist"))?;
    if !c.is_type("Goal") || c.is_vision() {
        return Err(format!("{s} is not a goal"));
    }
    if c.is_over() != over {
        let how = if over {
            "is under way"
        } else {
            "was reached or dropped already"
        };
        return Err(format!("{s} {how}"));
    }
    if over && c.status == Some(Status::Deprecated) {
        return Err(format!("{s} was dropped for good; offer it as a new goal"));
    }
    Ok(Arg {
        typed: s.to_owned(),
        called: quoted(c.title.as_deref().unwrap_or(s)),
        ..Arg::default()
    })
}

/// A goal that is under way.
pub static UNDER_WAY: Wants = Wants {
    ts: "ConceptId",
    fields: false,
    read: |call, v| set_goal(call, v, false),
};

/// A goal that was reached or dropped.
pub static OVER: Wants = Wants {
    ts: "ConceptId",
    fields: false,
    read: |call, v| set_goal(call, v, true),
};

/// `petition/N` and an answer to it that the sovereign gave: their own words, never the model's.
pub static ANSWER: Wants = Wants {
    ts: "string /* \"petition/N their words\" */",
    fields: false,
    read: |call, v| {
        let line = text(v)?.split_whitespace().collect::<Vec<_>>().join(" ");
        let (id, answer) = line
            .split_once(' ')
            .ok_or("needs \"petition/N their words\"")?;
        let n = id.strip_prefix("petition/").and_then(|n| n.parse().ok());
        let id = theseus_ledger::PetitionId(n.ok_or("needs \"petition/N their words\"")?);
        let e = |e: theseus_ledger::Error| e.to_string();
        let p = call.ledger.petition(id).map_err(e)?;
        if p.answer.is_some() {
            return Err(format!("{id} is answered already"));
        }
        if p.asks_verdict() {
            return Err(format!(
                "{id} takes a yes or a no, which they pick on its own card: say where it is, and offer nothing"
            ));
        }
        let run = call.ledger.run_of(call.execution.id).map_err(e)?;
        let run = run.ok_or("only in a conversation")?;
        let message = call.ledger.message_of(run).map_err(e)?;
        let said = message.and_then(|m| m.text).unwrap_or_default();
        let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
        if !said.to_lowercase().contains(&answer.to_lowercase()) {
            return Err(
                "the answer must be words of theirs, copied from their last message".into(),
            );
        }
        // unlike a choice of the question's own, what the work makes of these is open
        let own = |o: &String| o.to_lowercase() == answer.to_lowercase();
        let note = (!p.options.is_empty() && !p.options.iter().any(own))
            .then(|| Phrase::of(|l| l.can.none_of_its_choices));
        Ok(Arg {
            called: Phrase::with(|l| l.can.answer_to(&answer, &p.question.is(l))),
            typed: line,
            note,
            ..Arg::default()
        })
    },
};

/// A change to the World that waits for the sovereign.
pub static PROPOSAL: Wants = Wants {
    ts: "string /* \"proposal/N\" */",
    fields: false,
    read: |call, v| {
        let s = text(v)?;
        let n = s.strip_prefix("proposal/").and_then(|n| n.parse().ok());
        let id = ProposalId(n.ok_or_else(|| format!("{s:?} is not \"proposal/N\""))?);
        let p = call.ledger.proposal(id).map_err(|e| e.to_string())?;
        if !p.waits() && !p.unfinished() {
            return Err(format!("{id} is decided already"));
        }
        let held = call.canon.and_then(|c| c.bundle().read(&p.target));
        let title = held.and_then(|c| c.title.as_deref());
        Ok(Arg {
            typed: id.to_string(),
            called: quoted(title.or(p.title()).unwrap_or(&p.target)),
            ..Arg::default()
        })
    },
};

/// A rule for how work is done, in words of theirs that the host looks up ([`keep`]).
pub static RULE: Wants = Wants {
    ts: "said: string; when: \"all work\" | string; means?: string; replaces?: RuleId",
    fields: true,
    read: keep::keep,
};

/// A rule they keep.
pub static KEPT: Wants = Wants {
    ts: "RuleId",
    fields: false,
    read: keep::rule,
};

/// The first goal, which only a project without a World can be offered.
const FIRST: &str = "goal.first";

/// What makes no sense before there is a World: there is no work, and nothing is known yet.
const NEEDS_WORLD: [&str; 28] = [
    "tell",
    "goal.soon",
    "goal.done",
    "goal.drop",
    "goal.reopen",
    "keep",
    "forget",
    "goal",
    "open.proposal",
    "open.proposals",
    "answer",
    "dispatch",
    "start",
    "start.parts",
    "task",
    "stop",
    "stop.all",
    "resume",
    "again",
    "dream.now",
    "dream.off",
    "dream.on",
    "log.seal",
    "open.knowledge",
    "open.goals",
    "open.work",
    "read",
    "history",
];

/// What can be offered now. `world`: the project has one.
fn actions(world: bool) -> impl Iterator<Item = &'static Action> {
    ACTIONS.iter().filter(move |a| match world {
        true => a.name != FIRST,
        false => !NEEDS_WORLD.contains(&a.name),
    })
}

// There is no entry for `/approve` or `/reject`: a change to the World is decided where it can be
// read, so Theseus opens it and leaves the rest to the sovereign.
pub static ACTIONS: &[Action] = &[
    Action {
        name: FIRST,
        wants: Some(&WORDS),
        line: "/genesis {}",
        button: |l| l.can.goal_first_button,
        says: |l, it| l.can.goal_first_says(it),
        note: Some(|l| l.can.goal_first_note.into()),
        look: false,
    },
    Action {
        name: "goal",
        wants: Some(&AIM),
        line: "/goal {}",
        button: |l| l.can.goal_button,
        says: |l, it| l.can.goal_says(it),
        note: Some(|l| l.can.goal_note.into()),
        look: false,
    },
    Action {
        name: "goal.soon",
        wants: Some(&AIM_SOON),
        line: "/goal {}",
        button: |l| l.can.goal_button,
        says: |l, it| l.can.goal_soon_says(it),
        note: Some(|l| l.can.goal_soon_note.into()),
        look: false,
    },
    Action {
        name: "goal.done",
        wants: Some(&UNDER_WAY),
        line: "/goal done {}",
        button: |l| l.can.goal_done_button,
        says: |l, it| l.can.goal_done_says(it),
        note: Some(|l| l.can.goal_done_note.into()),
        look: false,
    },
    Action {
        name: "goal.drop",
        wants: Some(&UNDER_WAY),
        line: "/goal drop {}",
        button: |l| l.can.goal_drop_button,
        says: |l, it| l.can.goal_drop_says(it),
        note: Some(|l| l.can.goal_drop_note.into()),
        look: false,
    },
    Action {
        name: "goal.reopen",
        wants: Some(&OVER),
        line: "/goal reopen {}",
        button: |l| l.can.goal_reopen_button,
        says: |l, it| l.can.goal_reopen_says(it),
        note: Some(|l| l.can.goal_reopen_note.into()),
        look: false,
    },
    Action {
        name: "keep",
        wants: Some(&RULE),
        line: "/always {}",
        button: |l| l.can.keep_button,
        says: |l, it| l.can.keep_says(it),
        note: Some(|l| l.can.keep_note.into()),
        look: false,
    },
    Action {
        name: "forget",
        wants: Some(&KEPT),
        line: "/forget {}",
        button: |l| l.can.forget_button,
        says: |l, it| l.can.forget_says(it),
        note: Some(|l| l.can.forget_note.into()),
        look: false,
    },
    Action {
        name: "open.proposal",
        wants: Some(&PROPOSAL),
        line: "/proposals {}",
        button: |l| l.can.open_it,
        says: |l, it| l.can.open_proposal_says(it),
        note: None,
        look: true,
    },
    Action {
        name: "open.proposals",
        wants: None,
        line: "/proposals",
        button: |l| l.can.open_them,
        says: |l, _| l.can.open_proposals_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "answer",
        wants: Some(&ANSWER),
        line: "/answer {}",
        button: |l| l.can.answer_button,
        says: |l, it| l.can.answer_says(it),
        note: Some(|l| l.can.answer_note.into()),
        look: false,
    },
    Action {
        name: "dispatch",
        wants: None,
        line: "/dispatch",
        button: |l| l.can.dispatch_button,
        says: |l, _| l.can.dispatch_says.into(),
        note: Some(|l| l.can.dispatch_note.into()),
        look: false,
    },
    Action {
        name: "start",
        wants: Some(&OFFERED),
        line: "/start {}",
        button: |l| l.can.start_button,
        says: |l, it| l.can.start_says(it),
        note: Some(|l| l.can.start_note.into()),
        look: false,
    },
    Action {
        name: "start.parts",
        wants: Some(&SPLIT),
        line: "/start {}",
        button: |l| l.can.start_parts_button,
        says: |l, it| l.can.start_parts_says(it),
        note: Some(|l| l.can.start_parts_note.into()),
        look: false,
    },
    Action {
        name: "task",
        wants: Some(&WORDS),
        line: "/task {}",
        button: |l| l.can.task_button,
        says: |l, it| l.can.task_says(it),
        note: None,
        look: false,
    },
    Action {
        name: "tell",
        wants: Some(&TELL),
        line: "/tell {}",
        button: |l| l.can.tell_button,
        says: |l, it| l.can.tell_says(it),
        note: Some(|l| l.can.tell_note.into()),
        look: false,
    },
    Action {
        name: "stop",
        wants: Some(&WORK),
        line: "/stop {}",
        button: |l| l.can.stop_button,
        says: |l, it| l.can.stop_says(it),
        note: Some(|l| l.can.stop_note.into()),
        look: false,
    },
    Action {
        name: "stop.all",
        wants: None,
        line: "/stop all",
        button: |l| l.can.stop_all_button,
        says: |l, _| l.can.stop_all_says.into(),
        note: Some(|l| l.can.stop_all_note.into()),
        look: false,
    },
    Action {
        name: "resume",
        wants: None,
        line: "/resume",
        button: |l| l.can.resume_button,
        says: |l, _| l.can.resume_says.into(),
        note: Some(|l| l.can.resume_note.into()),
        look: false,
    },
    Action {
        name: "again",
        wants: Some(&UNDONE),
        line: "/again {}",
        button: |l| l.can.again_button,
        says: |l, it| l.can.again_says(it),
        note: Some(|l| l.can.again_note.into()),
        look: false,
    },
    Action {
        name: "show.budget",
        wants: None,
        line: "/budget",
        button: |l| l.can.show_it,
        says: |l, _| l.can.show_budget_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "budget.day",
        wants: Some(&DOLLARS),
        line: "/budget day {}",
        button: |l| l.can.budget_day_button,
        says: |l, it| l.can.budget_day_says(it),
        note: Some(|l| l.can.budget_day_note(&day_begins())),
        look: false,
    },
    Action {
        name: "budget.none",
        wants: None,
        line: "/budget day none",
        button: |l| l.can.budget_none_button,
        says: |l, _| l.can.budget_none_says.into(),
        note: None,
        look: false,
    },
    Action {
        name: "open.models",
        wants: None,
        line: "/models",
        button: |l| l.can.open_it,
        says: |l, _| l.can.open_models_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "show.crew",
        wants: None,
        line: "/crew",
        button: |l| l.can.show_it,
        says: |l, _| l.can.show_crew_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "autonomy.ask",
        wants: None,
        line: "/autonomy ask",
        button: |l| l.can.autonomy_ask_button,
        says: |l, _| l.can.autonomy_ask_says.into(),
        note: Some(|l| l.can.autonomy_ask_note.into()),
        look: false,
    },
    Action {
        name: "autonomy.pilot",
        wants: None,
        line: "/autonomy pilot",
        button: |l| l.can.autonomy_pilot_button,
        says: |l, _| l.can.autonomy_pilot_says.into(),
        note: Some(|l| l.can.autonomy_pilot_note.into()),
        look: false,
    },
    Action {
        name: "autonomy.auto",
        wants: None,
        line: "/autonomy auto",
        button: |l| l.can.autonomy_auto_button,
        says: |l, _| l.can.autonomy_auto_says.into(),
        note: Some(|l| l.can.autonomy_auto_note.into()),
        look: false,
    },
    Action {
        name: "autonomy.yolo",
        wants: None,
        line: "/autonomy yolo",
        button: |l| l.can.autonomy_yolo_button,
        says: |l, _| l.can.autonomy_yolo_says.into(),
        note: Some(|l| l.can.yolo_asks.into()),
        look: false,
    },
    Action {
        name: "autonomy.show",
        wants: None,
        line: "/autonomy",
        button: |l| l.can.show_it,
        says: |l, _| l.can.autonomy_show_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "language.ko",
        wants: None,
        line: "/language ko",
        button: |l| l.can.language_ko_button,
        says: |l, _| l.can.language_ko_says.into(),
        note: Some(|l| l.can.language_note.into()),
        look: false,
    },
    Action {
        name: "language.en",
        wants: None,
        line: "/language en",
        button: |l| l.can.language_en_button,
        says: |l, _| l.can.language_en_says.into(),
        note: Some(|l| l.can.language_note.into()),
        look: false,
    },
    Action {
        name: "language.auto",
        wants: None,
        line: "/language auto",
        button: |l| l.can.language_auto_button,
        says: |l, _| l.can.language_auto_says.into(),
        note: Some(|l| l.can.language_auto_note.into()),
        look: false,
    },
    Action {
        name: "language.show",
        wants: None,
        line: "/language",
        button: |l| l.can.show_it,
        says: |l, _| l.can.language_show_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "panel.hide",
        wants: None,
        line: "/panel off",
        button: |l| l.can.panel_hide_button,
        says: |l, _| l.can.panel_hide_says.into(),
        note: Some(|l| l.can.panel_hide_note.into()),
        look: false,
    },
    Action {
        name: "panel.show",
        wants: None,
        line: "/panel on",
        button: |l| l.can.panel_show_button,
        says: |l, _| l.can.panel_show_says.into(),
        note: Some(|l| l.can.panel_show_note.into()),
        look: false,
    },
    Action {
        name: "shield.on",
        wants: None,
        line: "/shield on",
        button: |l| l.can.shield_on_button,
        says: |l, _| l.can.shield_on_says.into(),
        note: Some(|l| l.can.shield_on_note.into()),
        look: false,
    },
    Action {
        name: "shield.off",
        wants: None,
        line: "/shield off",
        button: |l| l.can.shield_off_button,
        says: |l, _| l.can.shield_off_says.into(),
        note: Some(|l| l.can.shield_off_note.into()),
        look: false,
    },
    Action {
        name: "shield.show",
        wants: None,
        line: "/shield",
        button: |l| l.can.show_it,
        says: |l, _| l.can.shield_show_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "improve.auto",
        wants: None,
        line: "/improve hull auto",
        button: |l| l.can.improve_auto_button,
        says: |l, _| l.can.improve_auto_says.into(),
        note: Some(|l| l.can.improve_auto_note.into()),
        look: false,
    },
    Action {
        name: "improve.ask",
        wants: None,
        line: "/improve hull sovereign",
        button: |l| l.can.improve_ask_button,
        says: |l, _| l.can.improve_ask_says.into(),
        note: Some(|l| l.can.improve_ask_note.into()),
        look: false,
    },
    Action {
        name: "improve.show",
        wants: None,
        line: "/improve",
        button: |l| l.can.show_it,
        says: |l, _| l.can.improve_show_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "dream.now",
        wants: None,
        line: "/dream now",
        button: |l| l.can.dream_now_button,
        says: |l, _| l.can.dream_now_says.into(),
        note: Some(|l| l.can.dream_now_note.into()),
        look: false,
    },
    Action {
        name: "dream.off",
        wants: None,
        line: "/dream off",
        button: |l| l.can.dream_off_button,
        says: |l, _| l.can.dream_off_says.into(),
        note: Some(|l| l.can.dream_off_note.into()),
        look: false,
    },
    Action {
        name: "dream.on",
        wants: None,
        line: "/dream on",
        button: |l| l.can.dream_on_button,
        says: |l, _| l.can.dream_on_says.into(),
        note: Some(|l| l.can.dream_on_note.into()),
        look: false,
    },
    Action {
        name: "log.seal",
        wants: None,
        line: "/log seal",
        button: |l| l.can.log_seal_button,
        says: |l, _| l.can.log_seal_says.into(),
        note: Some(|l| l.can.log_seal_note.into()),
        look: false,
    },
    Action {
        name: "new",
        wants: None,
        line: "/new",
        button: |l| l.can.new_button,
        says: |l, _| l.can.new_says.into(),
        note: Some(|l| l.can.new_note.into()),
        look: false,
    },
    Action {
        name: "back",
        wants: Some(&TALK),
        line: "/back {}",
        button: |l| l.can.back_button,
        says: |l, it| l.can.back_says(it),
        note: Some(|l| l.can.back_note.into()),
        look: false,
    },
    Action {
        name: "open.knowledge",
        wants: None,
        line: "/open knowledge",
        button: |l| l.can.open_it,
        says: |l, _| l.can.open_knowledge_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "open.goals",
        wants: None,
        line: "/open goals",
        button: |l| l.can.open_it,
        says: |l, _| l.can.open_goals_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "open.work",
        wants: None,
        line: "/open work",
        button: |l| l.can.open_it,
        says: |l, _| l.can.open_work_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "open.history",
        wants: None,
        line: "/open history",
        button: |l| l.can.open_it,
        says: |l, _| l.can.open_history_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "read",
        wants: Some(&CONCEPT),
        line: "/read {}",
        button: |l| l.can.open_it,
        says: |l, it| l.can.read_says(it),
        note: None,
        look: true,
    },
    Action {
        name: "history",
        wants: Some(&CONCEPT),
        line: "/history {}",
        button: |l| l.can.open_it,
        says: |l, it| l.can.history_says(it),
        note: None,
        look: true,
    },
    Action {
        name: "fonts.install",
        wants: None,
        line: "/fonts install",
        button: |l| l.can.fonts_install_button,
        says: |l, _| l.can.fonts_install_says.into(),
        note: Some(|l| l.can.fonts_install_note.into()),
        look: false,
    },
    Action {
        name: "fonts.show",
        wants: None,
        line: "/fonts",
        button: |l| l.can.show_it,
        says: |l, _| l.can.fonts_show_says.into(),
        note: None,
        look: true,
    },
    Action {
        name: "fonts.korean",
        wants: None,
        line: "/fonts set",
        button: |l| l.can.fonts_korean_button,
        says: |l, _| l.can.fonts_korean_says.into(),
        note: Some(|l| l.can.fonts_korean_note.into()),
        look: true,
    },
    Action {
        name: "fonts.undo",
        wants: None,
        line: "/fonts undo",
        button: |l| l.can.fonts_undo_button,
        says: |l, _| l.can.fonts_undo_says.into(),
        note: Some(|l| l.can.fonts_undo_note.into()),
        look: false,
    },
    Action {
        name: "changes",
        wants: Some(&WORK),
        line: "/changes {}",
        button: |l| l.can.changes_button,
        says: |l, it| l.can.changes_says(it),
        note: None,
        look: true,
    },
    Action {
        name: "open.talk",
        wants: Some(&WORK),
        line: "/talk {}",
        button: |l| l.can.open_it,
        says: |l, it| l.can.talk_says(it),
        note: None,
        look: true,
    },
    Action {
        name: "why",
        wants: Some(&RECORD),
        line: "/why {}",
        button: |l| l.can.open_it,
        says: |l, it| l.can.why_says(it),
        note: Some(|l| l.can.why_note.into()),
        look: true,
    },
];

/// When a day of the ledger (UTC) begins on the clock of whoever reads it: `09:00`.
pub fn day_begins() -> String {
    let tomorrow = chrono::Utc::now().date_naive() + chrono::Days::new(1);
    let begins = tomorrow.and_time(chrono::NaiveTime::MIN).and_utc();
    let here = begins.with_timezone(&chrono::Local);
    here.format("%H:%M").to_string()
}

impl Action {
    fn option(&self, with: Option<&Arg>) -> ActOption {
        ActOption {
            name: self.name.to_owned(),
            line: with.map_or_else(
                || self.line.to_owned(),
                |a| self.line.replace("{}", &a.typed),
            ),
            button: Phrase::with(self.button),
            says: Phrase::with(|lang| match with {
                Some(a) => (self.says)(lang, &a.called.is(lang)),
                None => (self.says)(lang, &""),
            }),
            note: with
                .and_then(|a| a.note.clone())
                .or_else(|| self.note.map(Phrase::with))
                .unwrap_or_default(),
            look: self.look,
            keeps: with.and_then(|a| a.keeps.clone()),
            tells: with.and_then(|a| a.tells.clone()),
        }
    }
}

/// What the card says that offers `name`, an action that takes nothing along.
pub fn card(name: &str) -> Option<ActOption> {
    let action = ACTIONS.iter().find(|a| a.name == name)?;
    action.wants.is_none().then(|| action.option(None))
}

/// What is done to one piece of work: never a choice between two of them, so each is on a card of
/// its own and picking one leaves the other open.
const APART: [&str; 5] = ["start", "start.parts", "stop", "again", "tell"];

fn read(call: &Call<'_>, asked: &Value) -> Result<ActOption, String> {
    let name = asked["do"]
        .as_str()
        .ok_or("each action is { do: string, with?: string }")?;
    let mut can = actions(call.canon.is_some());
    let action = can.find(|a| a.name == name).ok_or_else(|| {
        let names: Vec<&str> = actions(call.canon.is_some()).map(|a| a.name).collect();
        format!(
            "{name:?} is not something the bridge can do now; it can do {}",
            names.join(", ")
        )
    })?;
    let with = match (&asked["with"], action.wants) {
        (Value::Null, Some(wants)) if wants.fields => {
            Some((wants.read)(call, asked).map_err(|e| format!("{name}: {e}"))?)
        }
        (_, Some(wants)) if wants.fields => {
            return Err(format!("{name} takes no `with`, but {{ {} }}", wants.ts));
        }
        (Value::Null, None) => None,
        (_, None) => return Err(format!("{name} takes no `with`")),
        (Value::Null, Some(wants)) => {
            return Err(format!("{name} needs {{ with: {} }}", wants.ts));
        }
        (v, Some(wants)) => Some((wants.read)(call, v).map_err(|e| format!("{name}: {e}"))?),
    };
    Ok(action.option(with.as_ref()))
}

/// `bridge.offer`: checks what is offered against the table and records the card. It never runs
/// anything.
pub(crate) fn offer(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let bad = |m: String| ScriptError::new("TypeError", format!("{OFFER}: {m}"));
    let asked = match args.first() {
        Some(Value::Array(all)) => all.as_slice(),
        Some(one @ Value::Object(_)) => std::slice::from_ref(one),
        _ => {
            return Err(bad(
                "needs an action, or an array of them to choose from".into()
            ));
        }
    };
    if asked.is_empty() || asked.len() > OPTIONS {
        return Err(bad(format!("a card offers 1 to {OPTIONS} actions")));
    }
    let mut options: Vec<ActOption> = Vec::new();
    for a in asked {
        let option = read(call, a).map_err(bad)?;
        if options.iter().any(|o| o.line == option.line) {
            return Err(bad(format!("{} is offered twice on one card", option.name)));
        }
        options.push(option);
    }
    let twice = |name: &str| options.iter().filter(|o| o.name == name).count() > 1;
    if let Some(name) = APART.iter().find(|name| twice(name)) {
        return Err(bad(format!(
            "one pick closes a card, so {name} takes a card for each piece of work, in a call of its own"
        )));
    }
    let look = options.iter().any(|o| o.look);
    if options.len() > 1 && options.iter().any(|o| o.keeps.is_some()) {
        return Err(bad("a rule goes on a card of its own".into()));
    }
    if look && options.len() > 1 {
        return Err(bad(
            "what only opens something goes on its own, in a call of its own".into(),
        ));
    }
    call.ledger
        .offer_acts(call.execution.id, call.seq, &options)
        .map_err(|e| ScriptError::new("LedgerError", e.to_string()))?;
    if look {
        return Ok(json!(
            "The bridge opens it once you have answered; Esc brings them back."
        ));
    }
    let buttons: Vec<_> = options
        .iter()
        .map(|o| format!("“{}”", o.button.is(call.lang)))
        .collect();
    Ok(json!(format!(
        "On a card under your answer, with the buttons {} and “{}”. Nothing has happened: only their pick does it.",
        buttons.join(", "),
        call.lang.card.not_now
    )))
}

/// What Theseus has to know to speak of buttons, when they are not in the language its
/// instructions name them in.
pub fn spoken(lang: Lang) -> Option<String> {
    let names: [fn(&Texts) -> &'static str; 5] = [
        |l| l.act.start_it,
        |l| l.act.not_yet,
        |l| l.card.not_now,
        |l| l.act.approve,
        |l| l.act.reject,
    ];
    let names = names.map(|name| format!("“{}” reads “{}”", name(&Lang::En), name(&lang)));
    (lang != Lang::En).then(|| {
        format!(
            "the buttons and notices of the bridge are in {} now; name a button by what stands on it: {}",
            lang.name(),
            names.join(", ")
        )
    })
}

/// The table as the model sees it. `world`: the project has one.
pub(crate) fn declarations(world: bool) -> String {
    let mut out = String::from(
        "// What the bridge can do for the sovereign, on a card they choose from.\ntype Action =\n",
    );
    let last = actions(world).last().map(|a| a.name);
    for a in actions(world) {
        let with = a.wants.map_or_else(String::new, |w| match w.fields {
            true => format!("; {}", w.ts),
            false => format!("; with: {}", w.ts),
        });
        let end = if Some(a.name) == last { ";" } else { "" };
        let look = if a.look { "opens at once: " } else { "" };
        let _ = writeln!(
            out,
            "  | {{ do: \"{}\"{with} }}{end} // {look}{}. {}",
            a.name,
            (a.says)(Lang::En, &"{}"),
            a.note.map_or_else(String::new, |note| note(Lang::En))
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use unicode_width::UnicodeWidthStr;

    use super::*;

    #[test]
    fn before_there_is_a_world_no_work_can_be_offered() {
        let names = |world| actions(world).map(|a| a.name).collect::<Vec<_>>();
        for name in NEEDS_WORLD {
            assert!(names(true).contains(&name), "{name} is not in the table");
            assert!(!names(false).contains(&name), "{name}");
        }
        assert!(names(false).contains(&FIRST) && !names(true).contains(&FIRST));
        assert!(declarations(false).trim_end().contains("}; //"));
        assert!(!declarations(false).contains("do: \"task\""));
    }

    #[test]
    fn every_entry_is_whole() {
        for (i, a) in ACTIONS.iter().enumerate() {
            let n = a.name;
            assert!(ACTIONS[..i].iter().all(|b| b.name != n), "{n} twice");
            assert!(a.line.starts_with('/'), "{n}");
            assert_eq!(a.line.contains("{}"), a.wants.is_some(), "{n}");
            for lang in Lang::ALL {
                let says = (a.says)(lang, &"{}");
                assert_eq!(a.wants.is_some(), says.contains("{}"), "{n}");
                assert!((a.button)(lang).width() <= 16, "{n}: a long button");
            }
            // the words are for people who never read the docs
            let note = a.note.map_or_else(String::new, |note| note(Lang::En));
            let says = (a.says)(Lang::En, &"{}");
            let words = format!("{} {says} {note}", (a.button)(Lang::En)).to_lowercase();
            for jargon in [
                "canon",
                "petition",
                "voyage",
                "ledger",
                "sovereign",
                "deck",
                " l1",
                " l2",
            ] {
                assert!(!words.contains(jargon), "{n} says {jargon}");
            }
        }
    }
}
