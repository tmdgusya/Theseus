//! M0 spec counterexample, as a stub: a TLC counterexample trace read as a scenario, the steps a
//! spec's actions took to break one of its properties. A scenario's actions can be driven
//! against the implementation, which must refuse the step the broken spec took (see the
//! `tlc_counterexample_replays_as_a_refused_scenario` test). Births of `spec_cex` fantasies wait
//! for a TLC runner to admit them with.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

/// What TLC says was broken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "name", rename_all = "lowercase")]
pub enum Violation {
    Invariant(String),
    /// An action or temporal property; `None` when TLC does not name it.
    Property(Option<String>),
    Deadlock,
}

/// One state of the trace and the action that reached it (`None` for the initial state).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    pub action: Option<String>,
    /// Each variable's value, as TLC printed it.
    pub state: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Scenario {
    pub module: Option<String>,
    pub violation: Violation,
    pub steps: Vec<Step>,
}

impl Scenario {
    /// Reads TLC's output for a violated property. Lines before the error and after the trace
    /// (statistics, timings) are ignored.
    pub fn parse(text: &str) -> Result<Scenario, String> {
        let mut violation = None;
        let mut module = None;
        let mut steps: Vec<Step> = Vec::new();
        let mut last_var: Option<String> = None;
        for line in text.lines() {
            if let Some(v) = parse_violation(line) {
                violation.get_or_insert(v);
                continue;
            }
            if let Some(header) = state_header(line) {
                let action = match header {
                    "Initial predicate" => None,
                    h => {
                        if module.is_none() {
                            module = h.rsplit_once(" of module ").map(|(_, m)| m.to_owned());
                        }
                        h.split_whitespace().next().map(str::to_owned)
                    }
                };
                steps.push(Step {
                    action,
                    state: BTreeMap::new(),
                });
                last_var = None;
                continue;
            }
            let Some(step) = steps.last_mut() else {
                continue;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                last_var = None;
                continue;
            }
            let assignment = trimmed.strip_prefix("/\\ ").unwrap_or(trimmed);
            match assignment.split_once(" = ") {
                Some((var, value))
                    if is_identifier(var) && (trimmed.starts_with("/\\") || last_var.is_none()) =>
                {
                    step.state.insert(var.to_owned(), value.to_owned());
                    last_var = Some(var.to_owned());
                }
                _ => match &last_var {
                    // A value TLC wrapped over several lines.
                    Some(var) => {
                        let value = step.state.entry(var.clone()).or_default();
                        value.push(' ');
                        value.push_str(trimmed);
                    }
                    None => {
                        if !steps.last().is_some_and(|s| s.state.is_empty()) {
                            break;
                        }
                    }
                },
            }
        }
        let violation = violation.ok_or("no violation reported: not a TLC counterexample")?;
        if steps.is_empty() {
            return Err("the counterexample has no states".to_owned());
        }
        Ok(Scenario {
            module,
            violation,
            steps,
        })
    }

    /// The actions taken, in order, after the initial state.
    pub fn actions(&self) -> Vec<&str> {
        self.steps
            .iter()
            .filter_map(|s| s.action.as_deref())
            .collect()
    }

    /// The scenario as canonical JSON: what a `spec_cex` fantasy's `fixture_ref` would hold.
    pub fn fixture_ref(&self) -> Value {
        serde_json::to_value(self).expect("a scenario serializes")
    }
}

fn parse_violation(line: &str) -> Option<Violation> {
    let rest = line.strip_prefix("Error: ")?;
    if let Some(name) = rest
        .strip_prefix("Invariant ")
        .and_then(|r| r.strip_suffix(" is violated."))
    {
        return Some(Violation::Invariant(name.to_owned()));
    }
    if let Some(name) = rest
        .strip_prefix("Action property ")
        .and_then(|r| r.strip_suffix(" is violated."))
    {
        return Some(Violation::Property(Some(name.to_owned())));
    }
    if rest.starts_with("Temporal properties were violated") {
        return Some(Violation::Property(None));
    }
    rest.starts_with("Deadlock reached")
        .then_some(Violation::Deadlock)
}

/// `State 3: <Generate line 49, col 3 to ... of module Fantasy>` → the text inside `<>`.
fn state_header(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("State ")?;
    let (n, header) = rest.split_once(": ")?;
    n.parse::<u32>().ok()?;
    header.strip_prefix('<')?.strip_suffix('>')
}

fn is_identifier(s: &str) -> bool {
    s.chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACE: &str = include_str!("../tests/fixtures/anchor_is_real.tlc");

    #[test]
    fn reads_a_real_tlc_counterexample() {
        let s = Scenario::parse(TRACE).unwrap();
        assert_eq!(s.module.as_deref(), Some("Fantasy"));
        assert_eq!(s.violation, Violation::Invariant("AnchorIsReal".into()));
        assert_eq!(s.actions(), ["WakingRun", "Propose", "GateRun", "Generate"]);
        assert_eq!(s.steps.len(), 5);
        assert_eq!(s.steps[0].state["execs"], "<<>>");
        assert_eq!(
            s.steps[4].state["fants"],
            r#"<<[status |-> "born", anchor |-> 2, refOk |-> FALSE, emptyFails |-> FALSE]>>"#
        );
    }

    #[test]
    fn joins_values_tlc_wraps_and_names_other_violations() {
        let text = "Error: Deadlock reached.\nError: The behavior up to this point is:\n\
                    State 1: <Initial predicate>\n/\\ x = <<1,\n      2>>\n/\\ y = 0\n\n\
                    State 2: <Step line 4, col 1 to line 5, col 2 of module M>\n/\\ x = <<>>\n/\\ y = 1\n\n\
                    123 states generated\n";
        let s = Scenario::parse(text).unwrap();
        assert_eq!(s.violation, Violation::Deadlock);
        assert_eq!(s.module.as_deref(), Some("M"));
        assert_eq!(s.steps[0].state["x"], "<<1, 2>>");
        assert_eq!(s.actions(), ["Step"]);
        assert!(Scenario::parse("Model checking completed. No error has been found.").is_err());
    }
}
