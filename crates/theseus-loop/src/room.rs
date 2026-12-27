//! What of a transcript goes out with a request when all of it is more than the model can take.
//! The transcript itself stays whole.
//!
//! - What somebody said to the model is always shown, whole.
//! - Results of old steps are folded first: how they began and ended stays, with what failed and
//!   the number of the record that has all of it, which a script opens with `exec.read`. What the
//!   model said and ran stays as it was.
//! - Then the oldest steps are left out, each one whole, so no call ever stands without its
//!   result. In their place is a note: how many they were, what the model said at each and why it
//!   ran what it ran, and where their records are.
//! - Results of the newest few steps are folded only when that was not enough. The newest step
//!   always stays, whole.
//! - It is brought down to half the room at once. What is sent then begins the same for many
//!   requests, and a provider's cache still finds it.
//! - A result that would fill much of the room by itself is cut in the middle, like a long console.
//!
//! It depends on the transcript and the model alone, so a loop that resumes shows the same
//! (`spec/Folding.tla`).

use std::ops::Range;

use serde_json::{Value, json};
use theseus_ai::{AssistantContent, AssistantMessage, Message, Model, UserContent};

/// Bytes to a token. No two models count alike, and none is asked: prose has more to one, code and
/// other scripts than Latin have about this many.
const BYTES: u64 = 3;
/// About what a picture takes, in tokens.
const PICTURE: u64 = 2_000;
/// What stands around a call, and around its result, in tokens. Folded steps are short and many, so
/// it adds up.
const CALL: u64 = 16;
/// The most that is told of one step that is left out, in characters.
const LINE: usize = 240;
/// The newest steps, whose results are folded last.
const KEEP: usize = 5;
/// A shorter result is not folded, in characters.
const SHORT: usize = 1_000;
/// What a fold keeps of each end, and of an error, in characters.
const END: usize = 200;
const ERROR: usize = 600;

/// How much a model can be sent, in tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Room(u64);

impl Room {
    /// What `model` can take beside its answer, less a third for each of the `refused` times a
    /// provider said that this was still too much.
    pub(crate) fn of(model: &Model, refused: u32) -> Room {
        let window = match u64::from(model.context_window) {
            0 => return Room(u64::MAX), // nobody knows
            window => window,
        };
        let answer = u64::from(model.max_output).min(window / 2);
        Room((0..refused).fold(window - answer, |room, _| room * 2 / 3))
    }

    /// What of `messages` is sent, beside `fixed` tokens of other things.
    pub(crate) fn show(self, fixed: u64, messages: &[&Message]) -> Vec<Message> {
        let room = self.0.saturating_sub(fixed);
        let widest = (room / 4 * BYTES) as usize;
        let mut shown: Vec<Message> = messages.iter().map(|m| cut_result(m, widest)).collect();
        let steps = steps(&shown);
        let less = |n: usize| {
            let step: &Range<usize> = &steps[n];
            step.clone()
                .map(|i| match folded(messages[i], &shown[i]) {
                    Some(fold) => weight(&fold),
                    None => weight(&shown[i]),
                })
                .sum()
        };
        let mut fit = Fit::new(room / 10 * 9, room / 2, less);
        for m in &shown {
            match m {
                Message::Assistant(_) => {
                    // a request went out here, and showed what it showed
                    fit.settle();
                    fit.step(weight(m));
                }
                Message::ToolResult { .. } => fit.result(weight(m)),
                Message::User { .. } => fit.said(weight(m)),
            }
        }
        fit.settle();
        let (gone, folds) = (fit.gone, fit.folded);
        for n in (gone..steps.len()).filter(|&n| folds[n]) {
            for i in steps[n].clone() {
                if let Some(fold) = folded(messages[i], &shown[i]) {
                    shown[i] = fold;
                }
            }
        }
        match gone {
            0 => shown,
            _ => {
                let until = steps[gone - 1].end;
                // what `Fit` leaves free, less what the note says anyway
                let most = (room / 10 * BYTES).saturating_sub(700);
                without(shown, until, note(&messages[..until], gone, most))
            }
        }
    }
}

/// Where each step is: what the model answered, and the results of its calls.
fn steps(messages: &[Message]) -> Vec<Range<usize>> {
    let mut steps: Vec<Range<usize>> = Vec::new();
    for (i, m) in messages.iter().enumerate() {
        match (m, steps.last_mut()) {
            (Message::Assistant(_), _) => steps.push(i..i + 1),
            (Message::ToolResult { .. }, Some(step)) => step.end = i + 1,
            _ => {}
        }
    }
    steps
}

/// Which steps are folded and which are left out: `Settle` of `spec/Folding.tla`.
struct Fit<F> {
    /// Past `most` it is brought down to `down_to`.
    most: u64,
    down_to: u64,
    /// What a step takes once its results are folded; what it took before, if that saves nothing.
    less: F,
    held: u64,
    sizes: Vec<u64>,
    folded: Vec<bool>,
    /// How many of the oldest are left out.
    gone: usize,
}

impl<F: Fn(usize) -> u64> Fit<F> {
    fn new(most: u64, down_to: u64, less: F) -> Self {
        Fit {
            most,
            down_to,
            less,
            held: 0,
            sizes: Vec::new(),
            folded: Vec::new(),
            gone: 0,
        }
    }

    fn said(&mut self, size: u64) {
        self.held += size;
    }

    fn step(&mut self, size: u64) {
        self.held += size;
        self.sizes.push(size);
        self.folded.push(false);
    }

    fn result(&mut self, size: u64) {
        self.held += size;
        if let Some(step) = self.sizes.last_mut() {
            *step += size;
        }
    }

    /// Right before a request.
    fn settle(&mut self) {
        self.settle_keeping(KEEP);
    }

    fn settle_keeping(&mut self, keep: usize) {
        if self.held <= self.most {
            return;
        }
        self.fold(keep);
        self.leave_out(keep);
        self.fold(1);
        self.leave_out(1);
    }

    /// Folds the oldest results first, those of the newest `keep` steps not at all.
    fn fold(&mut self, keep: usize) {
        for n in self.gone..self.sizes.len().saturating_sub(keep) {
            if self.held <= self.down_to {
                return;
            }
            if self.folded[n] {
                continue;
            }
            let less = (self.less)(n);
            if less < self.sizes[n] {
                self.held -= self.sizes[n] - less;
                self.sizes[n] = less;
                self.folded[n] = true;
            }
        }
    }

    fn leave_out(&mut self, keep: usize) {
        while self.held > self.down_to && self.gone + keep < self.sizes.len() {
            self.held -= self.sizes[self.gone];
            self.gone += 1;
        }
    }
}

/// `messages` with `note` where the steps before `until` stood. What was said among them comes
/// before it, in one message with it: some providers take no two in a row.
fn without(messages: Vec<Message>, until: usize, note: String) -> Vec<Message> {
    let mut said: Vec<UserContent> = Vec::new();
    let mut out = Vec::new();
    let mut note = Some(note);
    for (i, m) in messages.into_iter().enumerate() {
        if i == until {
            said.extend(note.take().map(|text| UserContent::Text { text }));
        }
        match m {
            Message::User { content } if out.is_empty() => said.extend(content),
            _ if i < until => {}
            m => {
                if out.is_empty() {
                    out.push(Message::User {
                        content: std::mem::take(&mut said),
                    });
                }
                out.push(m);
            }
        }
    }
    out
}

/// What stands in the place of the first `steps` steps, which are in `messages`: at most about
/// `most` bytes of what the model said at each, the newest ones.
fn note(messages: &[&Message], steps: usize, most: u64) -> String {
    let mut told: Vec<(String, Vec<String>)> = Vec::new();
    let mut heard = 0;
    for m in messages {
        match m {
            Message::Assistant(a) => told.push((words(a), Vec::new())),
            Message::ToolResult { content, .. } => {
                if let Some((_, records)) = told.last_mut() {
                    records.extend(record(content));
                    records.extend(exits(content));
                }
            }
            Message::User { .. } => heard += 1,
        }
    }
    let mut lines = Vec::new();
    let mut bytes = 0;
    for (i, (words, records)) in told.iter().enumerate().rev() {
        let records = match records.is_empty() {
            true => String::new(),
            false => format!(" ({})", records.join(", ")),
        };
        let line = format!("- step {}{records}: {words}\n", i + 1);
        bytes += line.len() as u64;
        if bytes > most && !lines.is_empty() {
            lines.push(format!("- steps 1 to {} came before those\n", i + 1));
            break;
        }
        lines.push(line);
    }
    lines.reverse();
    let answered = match heard {
        0 | 1 => "",
        _ => {
            " What was said to you above came before or during them: where it wanted an answer, you \
             answered it then."
        }
    };
    format!(
        "[Your first {steps} steps are not shown to you any more: there is no room for them. They \
         are done, and nothing of them is lost; do not do them over. Where you need something \
         from one, `exec.read` opens its record, and says how it was then.{answered} What you said at each, the newest last:\n{}]",
        lines.concat()
    )
}

/// What the model said in a step and why it ran its scripts, on one line; else how its script
/// begins.
fn words(a: &AssistantMessage) -> String {
    let one_line = |text: &str| {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        match line.char_indices().nth(LINE) {
            Some((at, _)) => format!("{}…", &line[..at]),
            None => line,
        }
    };
    let whys = a.tool_calls().filter_map(|c| c.arguments["why"].as_str());
    let said: Vec<String> = std::iter::once(a.text())
        .chain(whys.map(str::to_owned))
        .filter(|s| !s.trim().is_empty())
        .collect();
    if !said.is_empty() {
        return one_line(&said.join(" "));
    }
    let mut scripts = a.tool_calls().filter_map(|c| c.arguments["code"].as_str());
    format!("(only a script) {}", one_line(scripts.next().unwrap_or("")))
}

/// Where the record of a result is, as [`crate::render`] wrote it.
fn record(content: &[UserContent]) -> Option<String> {
    let UserContent::Text { text } = content.first()? else {
        return None;
    };
    // one that was cut in the middle is no JSON any more, and it begins the same
    let at = text.find("\"ref\":\"")? + "\"ref\":\"".len();
    Some(text[at..].split('"').next()?.to_owned())
}

/// The exit codes in a result that were not 0, as [`crate::render`] wrote them.
fn exits(content: &[UserContent]) -> Option<String> {
    let exit = result(content)?.get("exit")?.as_array()?.clone();
    let codes: Vec<String> = exit.iter().map(Value::to_string).collect();
    Some(format!("exit {}", codes.join(", ")))
}

/// What [`crate::render`] wrote. `None` for the word of the loop itself on a call that never ran.
fn result(content: &[UserContent]) -> Option<Value> {
    match content.first()? {
        UserContent::Text { text } => serde_json::from_str(text).ok(),
        UserContent::Image { .. } => None,
    }
}

/// `message`, of which `shown` is what the model would see, with its result folded, if that takes
/// less.
fn folded(message: &Message, shown: &Message) -> Option<Message> {
    let Message::ToolResult {
        call_id,
        tool,
        content,
        is_error,
    } = message
    else {
        return None;
    };
    let UserContent::Text { text } = content.first()? else {
        return None;
    };
    if text.chars().nth(SHORT).is_none() {
        return None;
    }
    let was = result(content)?;
    let reference = was["ref"].as_str()?;
    let mut kept = json!({ "ref": reference });
    if let Some(exit) = was.get("exit") {
        kept["exit"] = exit.clone();
    }
    if let Some(error) = was.get("error") {
        kept["error"] = error.clone();
        if let Some(message) = error["message"].as_str() {
            kept["error"]["message"] = json!(first(message, ERROR));
        }
    }
    let mut all = String::new();
    lay("", &was["value"], &mut all);
    lay("console", &was["console"], &mut all);
    let long = all.chars().count();
    let ends = match all.char_indices().nth(long.saturating_sub(END)) {
        Some((at, _)) if long > 2 * END => {
            format!(
                "It began:\n{}\nand ended:\n{}",
                first(&all, END),
                &all[at..]
            )
        }
        _ => all,
    };
    kept["folded"] = json!(format!(
        "This result is not shown whole any more ({long} characters); exec.read(\"{reference}\") \
         opens it. {ends}"
    ));
    let text = UserContent::Text {
        text: kept.to_string(),
    };
    let fold = Message::ToolResult {
        call_id: call_id.clone(),
        tool: tool.clone(),
        content: std::iter::once(text)
            .chain(content[1..].iter().cloned())
            .collect(),
        is_error: *is_error,
    };
    (weight(&fold) < weight(shown)).then_some(fold)
}

fn first(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// `value` to be read: text as it is, each part under its name.
fn lay(name: &str, value: &Value, out: &mut String) {
    let mut line = |text: &str| {
        if !name.is_empty() {
            out.push_str(name);
            out.push_str(": ");
        }
        out.push_str(text);
        out.push('\n');
    };
    match value {
        Value::Null => {}
        Value::String(text) => line(text.trim_end()),
        Value::Object(parts) => parts.iter().for_each(|(name, part)| lay(name, part, out)),
        Value::Array(parts) => parts.iter().for_each(|part| lay(name, part, out)),
        other => line(&other.to_string()),
    }
}

/// `message`; of a result with more than `most` bytes both ends.
fn cut_result(message: &Message, most: usize) -> Message {
    let mut message = message.clone();
    let Message::ToolResult { content, .. } = &mut message else {
        return message;
    };
    let whole = record(content);
    for c in content.iter_mut() {
        if let UserContent::Text { text } = c {
            *text = crate::render::cut(text, most, whole.as_deref());
        }
    }
    message
}

/// About how many tokens `message` takes.
pub(crate) fn weight(message: &Message) -> u64 {
    let told = |content: &[UserContent]| -> u64 {
        let each = content.iter().map(|c| match c {
            UserContent::Text { text } => tokens(text),
            UserContent::Image { .. } => PICTURE,
        });
        each.sum()
    };
    let opaque = |o: &Option<Value>| o.as_ref().map_or(0, |o| tokens(&o.to_string()));
    let size = match message {
        Message::User { content } => told(content),
        Message::ToolResult {
            content, call_id, ..
        } => told(content) + tokens(&call_id.0) + CALL,
        Message::Assistant(a) => {
            let each = a.content.iter().map(|c| match c {
                AssistantContent::Text { text, opaque: o }
                | AssistantContent::Thinking { text, opaque: o } => tokens(text) + opaque(o),
                AssistantContent::ToolCall(call) => {
                    let arguments = tokens(&call.arguments.to_string());
                    arguments + opaque(&call.opaque) + tokens(&call.id.0) + CALL
                }
            });
            each.sum()
        }
    };
    size + 8 // its role
}

/// About how many tokens `text` takes.
pub(crate) fn tokens(text: &str) -> u64 {
    (text.len() as u64).div_ceil(BYTES)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use theseus_ai::{MockApi, ToolCall, ToolCallId};

    use super::*;

    /// A step with `calls` calls whose results are `long` bytes each.
    fn step(n: usize, calls: usize, long: usize) -> Vec<Message> {
        let calls: Vec<ToolCall> = (0..calls)
            .map(|c| ToolCall {
                id: ToolCallId(format!("c{n}-{c}")),
                name: "run".into(),
                arguments: json!({ "code": format!("step({n})") }),
                opaque: None,
            })
            .collect();
        let mut content = vec![AssistantContent::Text {
            text: format!("Said at {n}."),
            opaque: None,
        }];
        content.extend(calls.iter().cloned().map(AssistantContent::ToolCall));
        let answer = AssistantMessage {
            content,
            stop_reason: theseus_ai::StopReason::ToolUse,
            usage: theseus_ai::Usage::default(),
            model: MockApi::model().reference(),
            response_id: None,
        };
        let results = calls.iter().map(|c| {
            let text = json!({ "ref": format!("exec/{n}"), "value": "x".repeat(long) });
            Message::tool_result(c, text.to_string(), false)
        });
        std::iter::once(Message::Assistant(answer))
            .chain(results)
            .collect()
    }

    fn text(m: &Message) -> String {
        let (Message::User { content } | Message::ToolResult { content, .. }) = m else {
            return String::new();
        };
        let texts = content.iter().filter_map(|c| match c {
            UserContent::Text { text } => Some(text.as_str()),
            UserContent::Image { .. } => None,
        });
        texts.collect::<Vec<_>>().join("\n")
    }

    fn show(room: u64, messages: &[Message]) -> Vec<Message> {
        Room(room).show(0, &messages.iter().collect::<Vec<_>>())
    }

    /// What every provider asks of a request, and what nobody may lose.
    fn holds(all: &[Message], shown: &[Message], room: u64) {
        assert!(matches!(shown[0], Message::User { .. }));
        let mut open: Vec<ToolCallId> = Vec::new();
        for (i, m) in shown.iter().enumerate() {
            match m {
                Message::ToolResult { call_id, .. } => assert_eq!(*call_id, open.remove(0)),
                _ => assert!(open.is_empty(), "a call without its result before {i}"),
            }
            if let Message::Assistant(a) = m {
                open.extend(a.tool_calls().map(|c| c.id.clone()));
            }
        }
        assert!(open.is_empty());
        let said: Vec<String> = shown.iter().map(text).collect();
        for m in all.iter().filter(|m| matches!(m, Message::User { .. })) {
            assert!(said.iter().any(|s| s.contains(&text(m))), "{}", text(m));
        }
        let newest = all.iter().rfind(|m| matches!(m, Message::Assistant(_)));
        let last = shown.iter().rfind(|m| matches!(m, Message::Assistant(_)));
        assert_eq!(newest, last);
        let size: u64 = shown.iter().map(weight).sum();
        assert!(size <= room, "{size} of {room}");
    }

    #[test]
    fn a_long_transcript_fits_and_keeps_what_was_said_and_the_newest_steps() {
        let room = 20_000;
        let mut all = vec![Message::user("Do the work.")];
        let mut starts = Vec::new();
        for n in 1..=300 {
            all.extend(step(n, 1 + n % 3, 40 * (n % 60)));
            if n % 75 == 0 {
                all.push(Message::user(format!("Heard at {n}.")));
            }
            let shown = show(room, &all);
            holds(&all, &shown, room);
            starts.push(text(&shown[0]));
        }
        let shown = text(&show(room, &all)[0]);
        assert!(shown.starts_with("Do the work.\nHeard at 75."), "{shown}");
        assert!(shown.contains("answered it then"), "{shown}");
        assert!(shown.contains("(exec/2"), "{shown}");
        assert!(shown.contains("steps 1 to "), "{shown}");
        // it begins the same for many requests in a row
        let changes = starts.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes < 30, "{changes} beginnings in 300 requests");
        // nothing is left out before it has to be
        assert_eq!(starts[0], "Do the work.");
    }

    #[test]
    fn what_a_request_showed_is_what_the_next_one_begins_with() {
        let mut all = vec![Message::user("Go.")];
        let mut before: Vec<Message> = Vec::new();
        let mut kept = 0;
        for n in 1..=200 {
            all.extend(step(n, 1, 300));
            let shown = show(6_000, &all);
            kept += usize::from(shown.starts_with(&before));
            before = shown;
        }
        assert!(kept > 180, "{kept} of 200 requests went on from the last");
    }

    #[test]
    fn a_step_left_out_is_told_by_what_was_said_and_why_it_ran() {
        let told = |said: &str, arguments: Value| {
            let mut all = step(1, 1, 10);
            let Message::Assistant(a) = &mut all[0] else {
                unreachable!()
            };
            a.content = vec![
                AssistantContent::Text {
                    text: said.into(),
                    opaque: None,
                },
                AssistantContent::ToolCall(ToolCall {
                    id: ToolCallId("c1-0".into()),
                    name: "run".into(),
                    arguments,
                    opaque: None,
                }),
            ];
            note(&all.iter().collect::<Vec<_>>(), 1, 1_000)
        };
        let why = "To see whether the order\nof locks is the cause.";
        let both = told("Now the lock.", json!({ "why": why, "code": "x()" }));
        let line =
            "- step 1 (exec/1): Now the lock. To see whether the order of locks is the cause.\n";
        assert!(both.contains(line), "{both}");
        let only = told(" ", json!({ "why": why, "code": "x()" }));
        assert!(only.contains("(exec/1): To see whether"), "{only}");
        // a model that gave none, or something else: as it was before there was a `why`
        for none in [
            json!({ "code": "x()" }),
            json!({ "why": " ", "code": "x()" }),
            json!({ "why": 7, "code": "x()" }),
        ] {
            let without = told("", none);
            assert!(
                without.contains("(exec/1): (only a script) x()"),
                "{without}"
            );
        }
    }

    #[test]
    fn a_result_that_fills_the_room_is_cut_and_names_its_record() {
        let mut all = vec![Message::user("Read it.")];
        all.extend(step(1, 1, 1_000_000));
        let shown = show(9_000, &all);
        holds(&all, &shown, 9_000);
        let result = text(&shown[2]);
        assert!(result.contains("all of it is in exec/1"), "{result}");
        assert_eq!(shown.len(), 3);
    }

    #[test]
    fn a_step_without_words_is_told_by_its_script() {
        let mut all = vec![Message::user("Go.")];
        for n in 1..=20 {
            let mut s = step(n, 1, 900);
            if let Message::Assistant(a) = &mut s[0] {
                a.content.remove(0);
            }
            all.extend(s);
        }
        let shown = text(&show(4_000, &all)[0]);
        assert!(shown.contains("(only a script) step(13)"), "{shown}");
    }

    #[test]
    fn the_room_leaves_space_for_the_answer_and_shrinks_when_it_is_refused() {
        let mut model = MockApi::model();
        (model.context_window, model.max_output) = (200_000, 64_000);
        assert_eq!(Room::of(&model, 0), Room(136_000));
        assert_eq!(Room::of(&model, 1), Room(136_000 * 2 / 3));
        // some catalogs say that the answer may fill the whole window
        model.max_output = 200_000;
        assert_eq!(Room::of(&model, 0), Room(100_000));
        model.context_window = 0;
        assert_eq!(Room::of(&model, 5), Room(u64::MAX));
    }

    /// The world of `spec/Folding.cfg`.
    const BIG: u64 = 6;
    const NEWEST: usize = 2;

    /// A step of that world, and whether somebody said something right after it.
    type Did = (bool, bool);

    /// `Settle` as the specification has it, word for word: what is folded, how many are gone.
    fn settle(
        tr: &[Did],
        (mut folded, mut gone): (Vec<usize>, usize),
        room: u64,
    ) -> (Vec<usize>, usize) {
        let n = tr.len();
        let sum = |folded: &[usize], gone: usize| -> u64 {
            let steps = (gone..n).map(|s| match tr[s].0 && !folded.contains(&s) {
                true => 1 + BIG,
                false => 2,
            });
            1 + steps.sum::<u64>() + tr.iter().filter(|s| s.1).count() as u64
        };
        if sum(&folded, gone) < room {
            return (folded, gone);
        }
        for keep in [NEWEST, 1] {
            let last = n.saturating_sub(keep);
            while sum(&folded, gone) > room / 2 {
                let Some(oldest) = (gone..last).find(|s| tr[*s].0 && !folded.contains(s)) else {
                    break;
                };
                folded.push(oldest);
            }
            while sum(&folded, gone) > room / 2 && n > gone + keep {
                gone += 1;
            }
        }
        (folded, gone)
    }

    /// Every transcript of the specification's world, and some longer: the code folds and leaves
    /// out what the specification does.
    #[test]
    fn it_folds_and_leaves_out_as_the_specification_does() {
        let (mut folds, mut drops, mut both) = (0, 0, 0);
        for room in [12, 16, 28] {
            for n in 0..=6_u32 {
                for way in 0..4_u32.pow(n) {
                    let tr: Vec<Did> = (0..n)
                        .map(|s| way >> (2 * s) & 3)
                        .map(|w| (w & 1 == 1, w & 2 == 2))
                        .collect();
                    let mut fit = Fit::new(room - 1, room / 2, |_| 2);
                    fit.said(1);
                    let mut spec = (Vec::new(), 0);
                    for (s, (big, said)) in tr.iter().enumerate() {
                        fit.settle_keeping(NEWEST);
                        spec = settle(&tr[..s], spec, room);
                        fit.step(1);
                        fit.result(if *big { BIG } else { 1 });
                        if *said {
                            fit.said(1);
                        }
                    }
                    fit.settle_keeping(NEWEST);
                    spec = settle(&tr, spec, room);
                    let mut want = spec.0;
                    want.sort_unstable();
                    let got: Vec<usize> = (0..tr.len()).filter(|&s| fit.folded[s]).collect();
                    assert_eq!((got, fit.gone), (want.clone(), spec.1), "{tr:?} in {room}");
                    let kept = want.iter().any(|&s| s >= spec.1);
                    folds += usize::from(kept);
                    drops += usize::from(spec.1 > 0);
                    both += usize::from(kept && spec.1 > 0);
                }
            }
        }
        assert!(
            folds > 1_000 && drops > 1_000 && both > 1_000,
            "{folds} {drops} {both}"
        );
    }

    fn is_fold(m: &Message) -> bool {
        text(m).contains("not shown whole any more")
    }

    /// The numbers of the steps whose results are `shown` folded, and of those shown whole.
    fn by_number(shown: &[Message]) -> (Vec<usize>, Vec<usize>) {
        let results = shown
            .iter()
            .filter(|m| matches!(m, Message::ToolResult { .. }));
        let (folds, whole): (Vec<&Message>, Vec<&Message>) = results.partition(|m| is_fold(m));
        let number = |m: &&Message| {
            let Message::ToolResult { content, .. } = m else {
                unreachable!()
            };
            record(content).unwrap()[5..].parse().unwrap()
        };
        (
            folds.iter().map(number).collect(),
            whole.iter().map(number).collect(),
        )
    }

    #[test]
    fn old_results_are_folded_before_any_step_is_left_out() {
        let room = 20_000;
        let mut all = vec![Message::user("Do the work.")];
        let (mut only_folds, mut before) = (0, Vec::new());
        for n in 1..=200 {
            all.extend(step(n, 1, 4_000));
            let shown = show(room, &all);
            holds(&all, &shown, room);
            let (folds, whole) = by_number(&shown);
            let gone = n - folds.len() - whole.len();
            // the newest five are whole, and what is folded is older than what is not
            assert!(whole.len() >= 5.min(n), "{whole:?} of {n}");
            assert!(folds.iter().all(|f| f < &whole[0]));
            assert_eq!(gone > 0, text(&shown[0]).contains("not shown to you"));
            only_folds += usize::from(gone == 0 && !folds.is_empty());
            // script, reason and words of a folded step are as they were
            for m in shown.iter().filter(|m| matches!(m, Message::Assistant(_))) {
                assert!(all.contains(m));
            }
            before.push(shown);
        }
        // for a while that is enough
        assert!(only_folds >= 5, "{only_folds}");
        let on = before
            .windows(2)
            .filter(|w| w[1].starts_with(&w[0]))
            .count();
        assert!(on > 160, "{on} of 200 requests went on from the last");
        // another process that has the transcript alone sends the same
        assert_eq!(show(room, &all), *before.last().unwrap());
    }

    #[test]
    fn a_few_results_that_fill_the_room_are_folded_but_for_the_newest() {
        let mut all = vec![Message::user("Go.")];
        for n in 1..=4 {
            all.extend(step(n, 1, 13_000));
        }
        let shown = show(15_000, &all);
        holds(&all, &shown, 15_000);
        let (folds, whole) = by_number(&shown);
        assert_eq!((folds, whole), (vec![1, 2, 3], vec![4]));
    }

    #[test]
    fn a_fold_keeps_what_failed_both_ends_and_the_way_to_the_rest() {
        let call = step(7, 1, 0);
        let Message::Assistant(a) = &call[0] else {
            unreachable!()
        };
        let call = a.tool_calls().next().unwrap();
        let result = |v: Value| Message::tool_result(call, v.to_string(), true);
        let folded = |v: Value| {
            let m = result(v);
            serde_json::from_str::<Value>(&text(&folded(&m, &m).unwrap_or(m))).unwrap()
        };
        let output = format!(
            "running 38 tests\n{}database is \"locked\" (5)\n",
            "ok\n".repeat(900)
        );
        let sh = folded(json!({ "ref": "exec/41", "exit": [101],
            "value": { "code": 101, "stdout": output, "stderr": "" } }));
        assert_eq!(
            (&sh["ref"], &sh["exit"]),
            (&json!("exec/41"), &json!([101]))
        );
        let told = sh["folded"].as_str().unwrap();
        assert!(told.contains("exec.read(\"exec/41\")"), "{told}");
        assert!(told.contains("code: 101\n"), "{told}");
        assert!(told.contains("stdout: running 38 tests\nok\n"), "{told}");
        assert!(told.ends_with("database is \"locked\" (5)\n"), "{told}");
        assert!(sh.to_string().len() < 900);

        let error = json!({ "name": "TypeError", "message": "가".repeat(5_000) });
        let failed = folded(json!({ "ref": "exec/8", "error": error, "console": "begun" }));
        assert_eq!(failed["error"]["name"], "TypeError");
        assert_eq!(
            failed["error"]["message"].as_str().unwrap().chars().count(),
            ERROR + 1
        );
        assert!(
            failed["folded"]
                .as_str()
                .unwrap()
                .ends_with("console: begun\n")
        );

        // nothing to gain, or no way back to it
        for as_it_was in [
            json!({ "ref": "exec/9", "value": "x".repeat(900) }),
            json!({ "value": "x".repeat(9_000) }),
        ] {
            assert_eq!(folded(as_it_was.clone()), as_it_was);
        }
    }

    #[test]
    fn a_step_left_out_says_how_its_command_ended() {
        let mut all = step(3, 1, 0);
        let Message::ToolResult { content, .. } = &mut all[1] else {
            unreachable!()
        };
        let was = json!({ "ref": "exec/3", "exit": [101, 2], "value": 1 });
        content[0] = UserContent::Text {
            text: was.to_string(),
        };
        let told = note(&all.iter().collect::<Vec<_>>(), 1, 1_000);
        assert!(
            told.contains("- step 1 (exec/3, exit 101, 2): Said at 3."),
            "{told}"
        );
    }
}
