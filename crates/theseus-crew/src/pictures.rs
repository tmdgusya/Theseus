//! Pictures in what a model is shown (`spec/Pictures.tla`).
//!
//! A transcript names a picture by its hash and [`Sight`] puts the bytes in when a request is
//! made, so an attempt on another model, a run taken up after a crash and a replay all send what
//! the first one sent. What a run leaves out is replaced by a note to its model, and on record.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use theseus_ai::Message;
use theseus_host::ledger::{
    Attachment, AttachmentId, Ledger, RunId, SessionEntry, TaskId, content_hash,
};
use theseus_pictures::{BYTES_PER_REQUEST, PER_REQUEST};

use crate::{Failure, fail};

/// Why a picture is left out, as the sovereign reads it.
pub(crate) const OLD: &str = "only the latest pictures are sent again";
pub(crate) const SPENT: &str = "a picture goes only with the 3 messages after its own";
pub(crate) const PAST: &str = "that part of the conversation is not sent any more";
const UNASKED: &str = "it was started by itself, on a provider that was not sent it before";

/// A picture a run could show, and why it does not.
pub(crate) type Shown = (Attachment, Option<String>);

/// A user message as a transcript keeps it: each picture after its tag, then `text`.
pub(crate) fn message(pictures: &[Attachment], text: &str) -> Value {
    let mut content = Vec::new();
    for p in pictures {
        content.push(json!({ "type": "text", "text": p.tag() }));
        content.push(json!({
            "type": "image", "mime_type": p.media_type, "attachment": p.id, "sha256": p.image,
        }));
    }
    content.push(json!({ "type": "text", "text": text }));
    json!({ "role": "user", "content": content })
}

/// Whether a message of `transcript` shows `picture`.
pub(crate) fn is_in(transcript: &[SessionEntry], picture: &Attachment) -> bool {
    let mut blocks = transcript
        .iter()
        .filter_map(|e| e.body["content"].as_array())
        .flatten();
    blocks.any(|b| b["attachment"] == json!(picture.id))
}

/// What one run shows its model.
pub(crate) struct Sight<'a> {
    ledger: &'a Ledger,
    left_out: BTreeMap<AttachmentId, String>,
}

impl<'a> Sight<'a> {
    /// Settles, and records, which of `pictures` go to `run`'s model. `blind`: its name, when it
    /// sees none.
    pub fn of(
        ledger: &'a Ledger,
        run: RunId,
        pictures: Vec<Shown>,
        blind: Option<&str>,
    ) -> Result<Sight<'a>, Failure> {
        let sends: Vec<_> = pictures
            .into_iter()
            .map(|(p, why)| (p.id, why.or_else(|| blind.map(blind_words))))
            .collect();
        ledger.record_image_sends(run, &sends).map_err(fail)?;
        let left_out = sends
            .into_iter()
            .filter_map(|(id, why)| Some((id, why?)))
            .collect();
        Ok(Sight { ledger, left_out })
    }

    /// A message of a transcript as the model gets it.
    pub fn message(&self, mut body: Value) -> Result<Message, Failure> {
        if let Some(content) = body["content"].as_array_mut() {
            for block in content {
                if block["type"] == "image" && block.get("sha256").is_some() {
                    *block = self.block(block)?;
                }
            }
        }
        serde_json::from_value(body).map_err(fail)
    }

    fn block(&self, block: &Value) -> Result<Value, Failure> {
        let id = AttachmentId(block["attachment"].as_i64().unwrap_or_default());
        if let Some(why) = self.left_out.get(&id) {
            return Ok(json!({
                "type": "text",
                "text": format!("[This picture is not shown to you: {why}. Say so when it matters.]"),
            }));
        }
        let hash = block["sha256"].as_str().unwrap_or_default();
        let bytes = self.ledger.image(hash).map_err(fail)?;
        Ok(json!({
            "type": "image", "mime_type": block["mime_type"], "data": STANDARD.encode(bytes),
        }))
    }
}

/// An event for people and logs: a message in it names its pictures by their hash, without the
/// bytes.
pub fn without_bytes(event: &mut Value) {
    let content = event.pointer_mut("/message/content");
    for block in content.and_then(Value::as_array_mut).into_iter().flatten() {
        if block["type"] != "image" {
            continue;
        }
        let bytes = block["data"].as_str().and_then(|d| STANDARD.decode(d).ok());
        if let (Some(bytes), Some(block)) = (bytes, block.as_object_mut()) {
            block.remove("data");
            block.insert("sha256".into(), content_hash(&bytes).into());
        }
    }
}

/// Why a model named `name` is not shown a picture.
pub(crate) fn blind_words(name: &str) -> String {
    format!("{name} takes no pictures")
}

/// How many of the oldest messages in `each`, given as the number and the bytes of their pictures,
/// have theirs left out so that a request can carry the rest. The last keeps its own.
pub(crate) fn aged(each: &[(usize, u64)]) -> usize {
    let fits = |from: usize| {
        let of = &each[from..];
        of.iter().map(|m| m.0).sum::<usize>() <= PER_REQUEST
            && of.iter().map(|m| m.1).sum::<u64>() <= BYTES_PER_REQUEST as u64
    };
    let last = each.len().saturating_sub(1);
    (0..last).find(|from| fits(*from)).unwrap_or(last)
}

/// The pictures that go along to the crew of `task`, which runs on `model` (`provider/id`). A
/// picture leaves for a provider only by the sovereign's own hand: they sent it there, or they
/// started this work. What yolo starts by itself does not take one to a provider that is new to it.
pub(crate) fn taken_along(
    ledger: &Ledger,
    task: TaskId,
    model: &str,
) -> Result<Vec<Shown>, Failure> {
    let pictures = ledger.pictures_offered(task).map_err(fail)?;
    let started = ledger.started(task).map_err(fail)?;
    if started.is_some_and(|s| s.standing.is_none()) {
        return Ok(pictures.into_iter().map(|p| (p, None)).collect());
    }
    let provider = |model: &str| model.split('/').next().unwrap_or_default().to_owned();
    let mut out = Vec::new();
    for p in pictures {
        let mut known = false;
        for send in ledger.sends_of(p.id).map_err(fail)? {
            let planks = ledger.run(send.run).map_err(fail)?.plank_set.0;
            known |= send.left_out.is_none()
                && planks.get("model").map(|m| provider(m)) == Some(provider(model));
        }
        out.push((p, (!known).then(|| UNASKED.to_owned())));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_pictures_make_room() {
        assert_eq!(aged(&[]), 0);
        assert_eq!(aged(&[(4, 1), (0, 0), (4, 1)]), 0);
        assert_eq!(aged(&[(4, 1), (4, 1), (1, 1)]), 1);
        // a message's own stay, as many as they are
        assert_eq!(aged(&[(1, 1), (9, 1)]), 1);
        let heavy = BYTES_PER_REQUEST as u64;
        assert_eq!(aged(&[(1, 1), (1, heavy)]), 1);
        assert_eq!(aged(&[(1, heavy)]), 0);
    }
}
