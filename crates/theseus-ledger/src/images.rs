//! Pictures that go with a message (`spec/Pictures.tla`): the bytes, kept once by their hash, the
//! message each went with, and which run sent it where.

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::{
    AttachmentId, Error, Ledger, MessageId, Ref, Result, RunId, TaskId, content_hash,
};

/// What a picture was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Original {
    pub hash: String,
    pub media_type: String,
    /// In bytes.
    pub size: u64,
    pub width: u32,
    pub height: u32,
}

/// A picture to say with a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAttachment {
    /// From 1, as its tag in the message has it.
    pub number: u32,
    pub name: String,
    pub media_type: String,
    pub width: u32,
    pub height: u32,
    /// What is sent.
    pub bytes: Vec<u8>,
    /// `None`: it came from the clipboard.
    pub path: Option<String>,
    pub original: Original,
}

/// A picture that went with a message, without its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub id: AttachmentId,
    pub message: MessageId,
    pub number: u32,
    pub name: String,
    /// [`content_hash`] of the bytes; [`Ledger::image`] has them.
    pub image: String,
    pub media_type: String,
    pub width: u32,
    pub height: u32,
    /// In bytes.
    pub size: u64,
    pub path: Option<String>,
    pub original: Original,
}

/// The tag that stands for a picture in the text of its message.
pub fn image_tag(number: u32, name: &str) -> String {
    format!("[Image {number}: {name}]")
}

impl NewAttachment {
    pub fn tag(&self) -> String {
        image_tag(self.number, &self.name)
    }
}

impl Attachment {
    pub fn tag(&self) -> String {
        image_tag(self.number, &self.name)
    }
}

/// A picture that a run showed its model, or left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageSend {
    pub run: RunId,
    pub attachment: AttachmentId,
    /// Why the model was not shown it. `None`: it was.
    pub left_out: Option<String>,
    pub at: String,
}

const COLUMNS: &str = "a.id, a.message, a.number, a.name, a.image, i.media_type, i.width, i.height,
    length(i.bytes), a.path, a.original";
const FROM: &str = "attachments a JOIN images i ON i.hash = a.image";

impl Ledger {
    /// [`Ledger::say`] with pictures, in one commit (Pictures.tla `Say`). `model`: the one the
    /// sovereign picked for this message, in place of the role's.
    pub fn say_with(
        &self,
        conversation: TaskId,
        text: &str,
        about: Option<Ref>,
        pictures: &[NewAttachment],
        model: Option<&str>,
    ) -> Result<MessageId> {
        let tx = self.write()?;
        let message = self.say(conversation, text, about)?;
        for p in pictures {
            let hash = content_hash(&p.bytes);
            tx.execute(
                "INSERT INTO images (hash, media_type, width, height, bytes)
                 SELECT ?1, ?2, ?3, ?4, ?5
                 WHERE NOT EXISTS (SELECT 1 FROM images WHERE hash = ?1)",
                params![hash, p.media_type, p.width, p.height, p.bytes],
            )?;
            tx.execute(
                "INSERT INTO attachments (message, number, name, image, path, original)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    message.0,
                    p.number,
                    p.name,
                    hash,
                    p.path,
                    serde_json::to_string(&p.original)?
                ],
            )?;
        }
        if let Some(model) = model {
            tx.execute(
                "INSERT INTO message_models (message, model) VALUES (?1, ?2)",
                params![message.0, model],
            )?;
        }
        tx.commit()?;
        Ok(message)
    }

    /// The pictures that went with `message`, in the order of their numbers.
    pub fn attachments(&self, message: MessageId) -> Result<Vec<Attachment>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM {FROM} WHERE a.message = ?1 ORDER BY a.number"
        ))?;
        let rows = stmt.query_map([message.0], |r| Ok(attachment_row(r)))?;
        rows.map(|r| r?).collect()
    }

    pub fn attachment(&self, id: AttachmentId) -> Result<Attachment> {
        self.conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM {FROM} WHERE a.id = ?1"),
                [id.0],
                |r| Ok(attachment_row(r)),
            )
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no {id}")))?
    }

    /// The bytes with this hash, checked against it: what is sent again is what was sent.
    pub fn image(&self, hash: &str) -> Result<Vec<u8>> {
        let bytes: Vec<u8> = self
            .conn
            .query_row("SELECT bytes FROM images WHERE hash = ?1", [hash], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no picture {hash}")))?;
        if content_hash(&bytes) != hash {
            return Err(Error::Invalid(format!(
                "the picture {hash} is not what it was; it is not sent"
            )));
        }
        Ok(bytes)
    }

    /// The pictures of an earlier message, to say again with a new one.
    pub fn said_again(&self, message: MessageId) -> Result<Vec<NewAttachment>> {
        let again = |a: Attachment| {
            Ok(NewAttachment {
                bytes: self.image(&a.image)?,
                number: a.number,
                name: a.name,
                media_type: a.media_type,
                width: a.width,
                height: a.height,
                path: a.path,
                original: a.original,
            })
        };
        self.attachments(message)?.into_iter().map(again).collect()
    }

    /// The model the sovereign picked for `message` alone.
    pub fn message_model(&self, message: MessageId) -> Result<Option<String>> {
        let sql = "SELECT model FROM message_models WHERE message = ?1";
        Ok(self
            .conn
            .query_row(sql, [message.0], |r| r.get(0))
            .optional()?)
    }

    /// Records what `run` shows its model and what it leaves out, before it asks. A run taken up
    /// again shows the same, so what is on record already stays.
    pub fn record_image_sends(
        &self,
        run: RunId,
        sends: &[(AttachmentId, Option<String>)],
    ) -> Result<()> {
        let tx = self.write()?;
        for (attachment, left_out) in sends {
            tx.execute(
                "INSERT INTO image_sends (run_id, attachment, left_out) SELECT ?1, ?2, ?3
                 WHERE NOT EXISTS (SELECT 1 FROM image_sends WHERE run_id = ?1 AND attachment = ?2)",
                params![run.0, attachment.0, left_out],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// What `run` showed its model, and what it left out.
    pub fn image_sends(&self, run: RunId) -> Result<Vec<ImageSend>> {
        self.sends("run_id", run.0)
    }

    /// The runs that carried a picture or left it out, oldest first.
    pub fn sends_of(&self, attachment: AttachmentId) -> Result<Vec<ImageSend>> {
        self.sends("attachment", attachment.0)
    }

    fn sends(&self, by: &str, id: i64) -> Result<Vec<ImageSend>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT run_id, attachment, left_out, at FROM image_sends WHERE {by} = ?1
             ORDER BY run_id, attachment"
        ))?;
        let rows = stmt.query_map([id], |r| {
            Ok(ImageSend {
                run: RunId(r.get(0)?),
                attachment: AttachmentId(r.get(1)?),
                left_out: r.get(2)?,
                at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn attachment_row(r: &Row) -> Result<Attachment> {
    Ok(Attachment {
        id: AttachmentId(r.get(0)?),
        message: MessageId(r.get(1)?),
        number: r.get(2)?,
        name: r.get(3)?,
        image: r.get(4)?,
        media_type: r.get(5)?,
        width: r.get(6)?,
        height: r.get(7)?,
        size: r.get(8)?,
        path: r.get(9)?,
        original: serde_json::from_str(&r.get::<_, String>(10)?)?,
    })
}
