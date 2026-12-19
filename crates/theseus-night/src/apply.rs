//! Apply (dreaming.md §4, Dreaming.tla `Apply`): after the dream woke, once nobody sails, the
//! shipyard takes its next step for every improvement in motion. The keeper calls it only when
//! the spec enables `Apply`, so planks never change while someone sails.

use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{Value, json};
use theseus_dream::spec::Phase;
use theseus_dream::{Applier, Cx, Done, DreamError, DreamRecord};
use theseus_improve::{Advance, Health, ImprovementId, Stage, Store, Watch};
use theseus_ledger::Ref;

use crate::{OrDream, Shipwright};

/// The keeper's applier: the night's shipyard, under the dream's `apply` execution.
pub struct Apply(pub(crate) Rc<RefCell<Shipwright>>);

impl Applier for Apply {
    fn role(&self) -> &str {
        "shipwright"
    }

    fn apply(&mut self, cx: &mut Cx<'_>, record: &DreamRecord) -> Result<Done, DreamError> {
        let mut w = self.0.borrow_mut();
        let yard = &mut w.yard;
        // Where each improvement of this dream was proposed, for the lines that cite it.
        let proposed: Vec<(String, Ref)> = record
            .phases
            .iter()
            .filter(|p| p.phase == Phase::Rehearse)
            .flat_map(|p| {
                p.summary["proposed"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            })
            .filter_map(|p| {
                Some((
                    p["improvement"].as_str()?.to_owned(),
                    p["call"].as_str()?.parse().ok()?,
                ))
            })
            .collect();
        let origin = |id: ImprovementId| {
            proposed
                .iter()
                .find(|(i, _)| *i == id.to_string())
                .map(|(_, r)| *r)
        };
        let mut lines = Vec::new();

        // The watch over what earlier nights applied: kept, or rolled back.
        let watching: Vec<ImprovementId> = yard
            .store
            .improvements()
            .or_dream()?
            .into_iter()
            .filter(|i| {
                matches!(
                    i.stage,
                    Stage::Applied {
                        health: Health::Watching,
                        ..
                    }
                )
            })
            .map(|i| i.id)
            .collect();
        for id in watching {
            let (seq, seen) = cx.call(
                "improve.watch",
                &json!({ "improvement": id.to_string() }),
                |_| {
                    Ok(match yard.watch(id) {
                        Ok(Watch::Waiting { .. }) => Value::Null,
                        Ok(Watch::Kept { post, baseline }) => json!(format!(
                            "Kept {id}: real runs on it succeeded {post}, against {baseline} before."
                        )),
                        Ok(Watch::RolledBack {
                            post,
                            baseline,
                            plank,
                        }) => json!(format!(
                            "Rolled back {id}: real runs on it succeeded {post}, against {baseline} before{}.",
                            plank.map_or(String::new(), |p| format!("; {}@v{} restores the old text", p.name, p.version))
                        )),
                        Ok(Watch::Asked {
                            post, baseline, petition,
                        }) => json!(format!(
                            "Waiting for the Captain: {id} regressed ({post} against {baseline}); rolling it back is asked in {petition}."
                        )),
                        Ok(Watch::Settled(_)) => Value::Null,
                        Err(e) => json!(format!("Could not watch {id}: {e}.")),
                    })
                },
            )?;
            if let Some(text) = seen.as_str() {
                lines.push(
                    json!({ "text": text, "cites": [Ref::Call(cx.execution(), seq).to_string()] }),
                );
            }
        }

        // SelfImprove.tla SelfProgress: every improvement in motion takes its next step.
        let (seq, healed) = cx.call(
            "improve.heal",
            &json!({ "dream": record.run.to_string() }),
            |_| {
                let steps: Vec<Value> = yard
                    .heal()
                    .into_iter()
                    .map(|(id, advance)| step(&yard.store, id, advance))
                    .collect();
                Ok(json!(steps))
            },
        )?;
        let here = Ref::Call(cx.execution(), seq);
        for s in healed.as_array().into_iter().flatten() {
            let Some(text) = s["text"].as_str() else {
                continue;
            };
            let mut cites = vec![here.to_string()];
            if let Some(id) = s["improvement"].as_i64()
                && let Some(r) = origin(ImprovementId(id))
            {
                cites.push(r.to_string());
            }
            if let Some(p) = s["petition"].as_str() {
                cites.push(p.to_owned());
            }
            lines.push(json!({ "text": text, "cites": cites }));
        }
        Ok(Done {
            summary: if lines.is_empty() {
                Value::Null
            } else {
                json!({ "lines": lines, "applied": healed })
            },
            cut: Vec::new(),
        })
    }
}

/// One step the shipyard took, as a line of the night watch.
fn step(store: &Store, id: ImprovementId, advance: theseus_improve::Result<Advance>) -> Value {
    let title = store
        .improvement(id)
        .map(|i| format!("{id} \"{}\" ({})", i.title, i.layer()))
        .unwrap_or_else(|_| id.to_string());
    let (text, petition, plank) = match advance {
        Ok(Advance::Applied(p)) => (
            format!(
                "Applied {title} as {}@v{}; real runs on it are watched.",
                p.name, p.version
            ),
            None,
            Some(format!("{}@v{}", p.name, p.version)),
        ),
        Ok(Advance::Asked(p)) => (
            format!("Waiting for the Captain: {title} needs approval, asked in {p}."),
            Some(Ref::Petition(p).to_string()),
            None,
        ),
        Ok(Advance::Rejected(r)) => (format!("Rejected {title}: {r:?}."), None, None),
        Ok(Advance::RolledBack(p)) => (
            format!(
                "Rolled back {title}{}.",
                p.map_or(String::new(), |p| format!(" to {}@v{}", p.name, p.version))
            ),
            None,
            None,
        ),
        Ok(Advance::AwaitingGates | Advance::Settled(_)) => return Value::Null,
        Err(e) => (format!("Could not advance {title}: {e}."), None, None),
    };
    json!({ "improvement": id.0, "text": text, "petition": petition, "plank": plank })
}
