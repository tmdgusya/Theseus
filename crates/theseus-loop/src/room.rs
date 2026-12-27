//! What of a transcript goes out with a request when all of it is more than the model can take.
//! The transcript itself stays whole.
//!
//! - What somebody said to the model is always shown, whole.
//! - The oldest steps are left out first, each one whole, so no call ever stands without its
//!   result. In their place is a note: how many they were, what the model said at each and why it
//!   ran what it ran, and where their records are. The newest step always stays.
//! - Several go at once, down to half the room. What is sent then begins the same for many
//!   requests, and a provider's cache still finds it.
//! - A result that would fill much of the room by itself is cut in the middle, like a long console.
//!
//! It depends on the transcript and the model alone, so a loop that resumes shows the same.

use serde_json::Value;
use theseus_ai::{AssistantContent, AssistantMessage, Message, Model, UserContent};

/// Bytes to a token. No two models count alike, and none is asked: prose has more to one, code and
/// other scripts than Latin have about this many.
const BYTES: u64 = 3;
/// About what a picture takes, in tokens.
const PICTURE: u64 = 2_000;
/// The most that is told of one step that is left out, in characters.
const LINE: usize = 240;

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
        let messages: Vec<Message> = messages.iter().map(|m| cut_result(m, widest)).collect();
        let gone = left_out(&messages, room);
        match gone.steps {
            0 => messages,
            _ => without(messages, &gone, room),
        }
    }
}

/// Which steps are left out: the first `steps`, all of them before message `until`.
#[derive(Default)]
struct Gone {
    steps: usize,
    until: usize,
}

fn left_out(messages: &[Message], room: u64) -> Gone {
    let (most, down_to) = (room / 10 * 9, room / 2);
    // where each step ends, and what it takes
    let mut steps: Vec<(usize, u64)> = Vec::new();
    let mut held = 0;
    let mut gone = Gone::default();
    let mut settle = |held: &mut u64, steps: &[(usize, u64)]| {
        if *held <= most {
            return;
        }
        while *held > down_to && gone.steps + 1 < steps.len() {
            let (until, size) = steps[gone.steps];
            *held -= size;
            gone.steps += 1;
            gone.until = until;
        }
    };
    for (i, m) in messages.iter().enumerate() {
        let size = weight(m);
        match m {
            Message::Assistant(_) => {
                // a request went out here, and showed what it showed
                settle(&mut held, &steps);
                steps.push((i + 1, size));
            }
            Message::ToolResult { .. } => {
                if let Some(step) = steps.last_mut() {
                    *step = (i + 1, step.1 + size);
                }
            }
            Message::User { .. } => {}
        }
        held += size;
    }
    settle(&mut held, &steps);
    gone
}

/// `messages` with a note where the steps that are `gone` stood. What was said among them comes
/// before it, in one message with it: some providers take no two in a row.
fn without(messages: Vec<Message>, gone: &Gone, room: u64) -> Vec<Message> {
    // what `left_out` leaves free, less what the note says anyway
    let most = (room / 10 * BYTES).saturating_sub(700);
    let note = note(&messages[..gone.until], gone.steps, most);
    let mut said: Vec<UserContent> = Vec::new();
    let mut out = Vec::new();
    let mut note = Some(note);
    for (i, m) in messages.into_iter().enumerate() {
        if i == gone.until {
            said.extend(note.take().map(|text| UserContent::Text { text }));
        }
        match m {
            Message::User { content } if out.is_empty() => said.extend(content),
            _ if i < gone.until => {}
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
fn note(messages: &[Message], steps: usize, most: u64) -> String {
    let mut told: Vec<(String, Vec<String>)> = Vec::new();
    let mut heard = 0;
    for m in messages {
        match m {
            Message::Assistant(a) => told.push((words(a), Vec::new())),
            Message::ToolResult { content, .. } => {
                if let Some((_, records)) = told.last_mut() {
                    records.extend(record(content));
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
         from one, look at how it stands now.{answered} What you said at each, the newest last:\n{}]",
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
        Message::User { content } | Message::ToolResult { content, .. } => told(content),
        Message::Assistant(a) => {
            let each = a.content.iter().map(|c| match c {
                AssistantContent::Text { text, opaque: o }
                | AssistantContent::Thinking { text, opaque: o } => tokens(text) + opaque(o),
                AssistantContent::ToolCall(call) => {
                    tokens(&call.arguments.to_string()) + opaque(&call.opaque)
                }
            });
            each.sum()
        }
    };
    size + 8 // its role, and the ids of a call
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
        for n in 1..=600 {
            all.extend(step(n, 1 + n % 3, 40 * (n % 60)));
            if n % 150 == 0 {
                all.push(Message::user(format!("Heard at {n}.")));
            }
            let shown = show(room, &all);
            holds(&all, &shown, room);
            starts.push(text(&shown[0]));
        }
        let shown = text(&show(room, &all)[0]);
        assert!(shown.starts_with("Do the work.\nHeard at 150."), "{shown}");
        assert!(shown.contains("answered it then"), "{shown}");
        assert!(shown.contains("(exec/5"), "{shown}");
        assert!(shown.contains("steps 1 to "), "{shown}");
        // it begins the same for many requests in a row
        let changes = starts.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes < 60, "{changes} beginnings in 600 requests");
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
            note(&all, 1, 1_000)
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
        assert!(shown.contains("(only a script) step(3)"), "{shown}");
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
}
