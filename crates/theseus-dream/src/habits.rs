//! ② Abstract: forming habits (dreaming.md §3). Successful waking scripts are reduced to their
//! shape with the oxc AST (names, literals and types erased; host calls kept), and shapes done
//! often enough become procedure candidates. A cluster of one exact shape becomes a procedure
//! whose parameters are the literals that varied across its runs (DreamCoder's library learning,
//! by anti-unification); near shapes become a candidate around their most common member.

use std::collections::{BTreeMap, BTreeSet};

use oxc::allocator::Allocator;
use oxc::ast::AstKind;
use oxc::ast::ast::Expression;
use oxc::ast_visit::Visit;
use oxc::parser::{ParseOptions, Parser};
use oxc::span::{GetSpan, SourceType};
use serde_json::json;
use theseus_ledger::{Ref, content_hash};

use crate::DreamError;
use crate::spec::Phase;
use crate::step::{Cx, Done, Step, StepEnd, StepFuture};
use crate::view::Waking;

/// Shapes shorter than this are too small to be a habit.
const MIN_TOKENS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotKind {
    String,
    Number,
    Boolean,
}

impl SlotKind {
    fn ts(self) -> &'static str {
        match self {
            SlotKind::String => "string",
            SlotKind::Number => "number",
            SlotKind::Boolean => "boolean",
        }
    }
}

/// A literal in a script: where it is and what it says.
#[derive(Clone, Debug)]
struct Slot {
    start: usize,
    end: usize,
    kind: SlotKind,
    value: String,
}

/// A script's structure: what is left once names, literals and types are erased.
#[derive(Clone, Debug)]
pub struct Shape {
    tokens: Vec<String>,
    slots: Vec<Slot>,
    /// The host functions it calls, in order.
    calls: Vec<String>,
    hash: String,
}

struct Shaper<'h> {
    host: &'h BTreeSet<&'static str>,
    code: &'h str,
    tokens: Vec<String>,
    slots: Vec<Slot>,
    calls: Vec<String>,
    in_types: usize,
}

impl Shaper<'_> {
    fn host_call(&mut self, name: String) -> String {
        let token = format!("host:{name}");
        self.calls.push(name);
        token
    }
}

impl<'a> Visit<'a> for Shaper<'_> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        let ty = format!("{:?}", kind.ty());
        if ty.starts_with("TS") {
            self.in_types += 1;
        }
        if self.in_types > 0 {
            return;
        }
        let span = kind.span();
        let code = self.code;
        // A literal's value is its text as written: two runs differ where their sources do.
        let slot = |kind| {
            let (start, end) = (span.start as usize, span.end as usize);
            Slot {
                start,
                end,
                kind,
                value: code.get(start..end).unwrap_or_default().to_owned(),
            }
        };
        let token = match kind {
            AstKind::StaticMemberExpression(m) => match &m.object {
                Expression::Identifier(object) => {
                    let name = format!("{}.{}", object.name.as_str(), m.property.name.as_str());
                    if self.host.contains(name.as_str()) {
                        self.host_call(name)
                    } else {
                        ty
                    }
                }
                _ => ty,
            },
            AstKind::CallExpression(c) => match &c.callee {
                Expression::Identifier(f) if self.host.contains(f.name.as_str()) => {
                    self.host_call(f.name.as_str().to_owned())
                }
                _ => ty,
            },
            AstKind::StringLiteral(_) => {
                self.slots.push(slot(SlotKind::String));
                ty
            }
            AstKind::NumericLiteral(_) => {
                self.slots.push(slot(SlotKind::Number));
                ty
            }
            AstKind::BooleanLiteral(_) => {
                self.slots.push(slot(SlotKind::Boolean));
                ty
            }
            _ => ty,
        };
        self.tokens.push(token);
    }

    fn leave_node(&mut self, kind: AstKind<'a>) {
        if format!("{:?}", kind.ty()).starts_with("TS") {
            self.in_types -= 1;
        }
    }
}

impl Shape {
    /// The shape of a TypeScript script, or `None` if it does not parse.
    pub fn of(code: &str) -> Option<Shape> {
        let host: BTreeSet<&'static str> = theseus_host::host_functions().collect();
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, code, SourceType::ts().with_module(true))
            .with_options(ParseOptions {
                allow_return_outside_function: true,
                ..ParseOptions::default()
            })
            .parse();
        if parsed.diagnostics.has_errors() {
            return None;
        }
        let mut shaper = Shaper {
            host: &host,
            code,
            tokens: Vec::new(),
            slots: Vec::new(),
            calls: Vec::new(),
            in_types: 0,
        };
        shaper.visit_program(&parsed.program);
        let hash = content_hash(shaper.tokens.join("\n").as_bytes())[..16].to_owned();
        Some(Shape {
            tokens: shaper.tokens,
            slots: shaper.slots,
            calls: shaper.calls,
            hash,
        })
    }

    pub fn hash(&self) -> &str {
        &self.hash
    }

    fn grams(&self) -> BTreeSet<&[String]> {
        self.tokens.windows(3).collect()
    }

    /// Jaccard similarity of the two shapes' token 3-grams.
    pub fn similarity(&self, other: &Shape) -> f64 {
        let (a, b) = (self.grams(), other.grams());
        let union = a.union(&b).count();
        if union == 0 {
            return 1.0;
        }
        a.intersection(&b).count() as f64 / union as f64
    }
}

/// `canon.search` then `log.write` → `canonSearchThenLogWrite`.
fn name_of(calls: &[String]) -> String {
    let mut steps: Vec<&str> = Vec::new();
    for c in calls {
        if steps.last() != Some(&c.as_str()) {
            steps.push(c);
        }
    }
    if steps.is_empty() {
        return "script".into();
    }
    let camel = |s: &str| {
        s.split('.')
            .enumerate()
            .map(|(i, part)| {
                let mut chars = part.chars();
                match chars.next() {
                    Some(c) if i > 0 => c.to_ascii_uppercase().to_string() + chars.as_str(),
                    Some(c) => c.to_string() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect::<String>()
    };
    let mut name = camel(steps[0]);
    for s in &steps[1..] {
        let part = camel(s);
        let mut chars = part.chars();
        if let Some(c) = chars.next() {
            name.push_str("Then");
            name.push(c.to_ascii_uppercase());
            name.push_str(chars.as_str());
        }
    }
    name
}

/// The procedure one exact shape makes: literals that differ across the runs become parameters.
/// A procedure is declared ahead of every script, so a procedure named as a host function (a
/// habit of one `sh` call is named `sh`) would replace that function in every script it runs
/// ahead of, and call itself.
fn unshadowed(name: String) -> String {
    let taken = name == "report"
        || theseus_host::host_functions().any(|f| f.split('.').next() == Some(name.as_str()));
    if taken {
        format!("{name}Routine")
    } else {
        name
    }
}

fn parameterize(name: &str, members: &[(&Waking, &Shape)]) -> (String, String) {
    let (exemplar, shape) = members[0];
    let mut params = Vec::new();
    let mut holes: Vec<(usize, usize, String)> = Vec::new();
    for (i, slot) in shape.slots.iter().enumerate() {
        let varies = members
            .iter()
            .any(|(_, s)| s.slots.get(i).is_none_or(|o| o.value != slot.value));
        if varies {
            let param = format!("p{}", params.len() + 1);
            params.push(format!("{param}: {}", slot.kind.ts()));
            holes.push((slot.start, slot.end, param));
        }
    }
    let mut body = exemplar.code().to_owned();
    for (start, end, param) in holes.iter().rev() {
        if body.is_char_boundary(*start) && body.is_char_boundary(*end) {
            body.replace_range(*start..*end, param);
        }
    }
    let signature = format!("({}) => Promise<unknown>", params.join(", "));
    let indented: String = body
        .trim_end()
        .lines()
        .map(|l| format!("  {l}\n"))
        .collect();
    let source = format!(
        "async function {name}({}): Promise<unknown> {{\n{indented}}}\n",
        params.join(", ")
    );
    (signature, source)
}

pub struct Abstract;

impl Step for Abstract {
    fn phase(&self) -> Phase {
        Phase::Abstract
    }

    fn role(&self) -> &str {
        "shipwright"
    }

    fn run<'a>(&'a self, cx: &'a mut Cx<'_>) -> StepFuture<'a> {
        Box::pin(async move { abstract_habits(cx) })
    }
}

fn find(parent: &mut [usize], i: usize) -> usize {
    let mut root = i;
    while parent[root] != root {
        root = parent[root];
    }
    parent[i] = root;
    root
}

fn abstract_habits(cx: &mut Cx<'_>) -> Result<StepEnd, DreamError> {
    let scripts = cx.view.successes(&cx.dream.window_to)?;
    let shaped: Vec<(&Waking, Shape)> = scripts
        .iter()
        .filter_map(|w| Some((w, Shape::of(w.code())?)))
        .filter(|(_, s)| s.tokens.len() >= MIN_TOKENS)
        .collect();
    // Exact shapes first, then shapes joined by similarity.
    let mut by_hash: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, (_, s)) in shaped.iter().enumerate() {
        by_hash.entry(s.hash()).or_default().push(i);
    }
    let reps: Vec<&Vec<usize>> = by_hash.values().collect();
    let mut parent: Vec<usize> = (0..reps.len()).collect();
    for a in 0..reps.len() {
        for b in a + 1..reps.len() {
            let (sa, sb) = (&shaped[reps[a][0]].1, &shaped[reps[b][0]].1);
            if sa.similarity(sb) >= cx.config.similarity {
                let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                parent[rb] = ra;
            }
        }
    }
    let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for g in 0..reps.len() {
        let root = find(&mut parent, g);
        clusters.entry(root).or_default().push(g);
    }
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut candidates = Vec::new();
    let mut cites = Vec::new();
    for groups in clusters.values() {
        let size: usize = groups.iter().map(|g| reps[*g].len()).sum();
        if size < cx.config.repeats {
            continue;
        }
        if cx.preempted() {
            return Ok(StepEnd::Yielded);
        }
        // The most common exact shape leads; its oldest run is the exemplar.
        let lead = *groups
            .iter()
            .max_by_key(|g| (reps[**g].len(), std::cmp::Reverse(reps[**g][0])))
            .expect("a cluster has a group");
        let members: Vec<(&Waking, &Shape)> = reps[lead]
            .iter()
            .map(|i| (shaped[*i].0, &shaped[*i].1))
            .collect();
        let mut runs: Vec<Ref> = groups
            .iter()
            .flat_map(|g| reps[*g].iter().map(|i| Ref::Exec(shaped[*i].0.id())))
            .collect();
        runs.sort_by_key(|r| r.to_string());
        let base = unshadowed(name_of(&members[0].1.calls));
        let mut name = base.clone();
        let mut n = 2;
        while !names.insert(name.clone()) {
            name = format!("{base}{n}");
            n += 1;
        }
        let (signature, source) = if groups.len() == 1 {
            parameterize(&name, &members)
        } else {
            parameterize(&name, &members[..1])
        };
        let shape = members[0].1.hash().to_owned();
        let candidate = json!({
            "name": name,
            "signature": signature,
            "source": source,
            "shape": shape,
            "exact": groups.len() == 1,
            "calls": members[0].1.calls,
            "derived_from_runs": runs,
        });
        let store = cx.store;
        let run = cx.dream.run;
        cx.call("procedure.stage", &json!({ "shape": shape }), |_| {
            store.put_procedure(run, &shape, &candidate)?;
            Ok(json!(name))
        })?;
        cites.extend(runs.iter().copied());
        candidates.push(candidate);
    }
    let staged: Vec<&str> = candidates
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect();
    let line = match staged.len() {
        0 => format!(
            "Habits: no script shape repeated {} times among {} successful waking scripts.",
            cx.config.repeats,
            shaped.len()
        ),
        n => format!(
            "Habits: {n} procedure candidate{} staged ({}), from {} successful waking scripts.",
            if n == 1 { "" } else { "s" },
            staged.join(", "),
            shaped.len()
        ),
    };
    Ok(StepEnd::Done(Done {
        summary: json!({ "line": line, "cites": cites, "scripts": shaped.len(), "candidates": candidates }),
        cut: Vec::new(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_procedure_never_takes_a_host_function_name() {
        assert_eq!(unshadowed(name_of(&["sh".into()])), "shRoutine");
        assert_eq!(unshadowed(name_of(&["fs.read".into()])), "fsRead");
        assert_eq!(unshadowed("fs".into()), "fsRoutine");
        assert_eq!(unshadowed("report".into()), "reportRoutine");
    }
}
