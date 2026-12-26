//! Pictures that go with a message (`spec/Pictures.tla`): the bytes, kept once by their hash, the
//! message each went with, and which run sent it where.

use rusqlite::{Connection, OptionalExtension, Params, Row, params};
use serde::{Deserialize, Serialize};
use theseus_lang::Phrase;

use crate::proposals::{has_table, words_column};
use crate::{AttachmentId, Error, Ledger, MessageId, Ref, Result, RunId, TaskId, content_hash};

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
    pub left_out: Option<Phrase>,
    pub at: String,
}

const COLUMNS: &str = "a.id, a.message, a.number, a.name, a.image, i.media_type, i.width, i.height,
    length(i.bytes), a.path, a.original";
const FROM: &str = "attachments a JOIN images i ON i.hash = a.image";

/// The pictures that `wanted`, a condition on `a`, holds for; none on a ledger older than pictures.
fn read(conn: &Connection, wanted: &str, params: impl Params) -> Result<Vec<Attachment>> {
    if !has_table(conn, "attachments")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM {FROM} WHERE {wanted} ORDER BY a.message, a.number"
    ))?;
    let rows = stmt.query_map(params, |r| Ok(attachment_row(r)))?;
    rows.map(|r| r?).collect()
}

/// The pictures that went with `message`, in the order of their numbers.
pub fn pictures_of(conn: &Connection, message: MessageId) -> Result<Vec<Attachment>> {
    read(conn, "a.message = ?1", [message.0])
}

/// The pictures that go along to the crew of `task`: those of the latest message with any that the
/// answer which offered it was shown. Work a crew hands on has none.
pub fn pictures_offered(conn: &Connection, task: TaskId) -> Result<Vec<Attachment>> {
    let shown = "SELECT s.attachment FROM line l
           JOIN tasks t ON t.id = l.id
           JOIN run_calls c ON c.execution_id = t.created_by_execution
           JOIN runs r ON r.id = c.run_id
           JOIN conversations v ON v.task_id = r.task_id
           JOIN image_sends s ON s.run_id = r.id AND s.left_out IS NULL";
    read(
        conn,
        &format!(
            "a.id IN (
               WITH RECURSIVE line (id) AS (
                 SELECT ?1 UNION SELECT y.of FROM tries y JOIN line ON y.task_id = line.id),
               shown (id) AS ({shown})
               SELECT p.id FROM attachments p JOIN shown USING (id)
               WHERE p.message = (SELECT max(q.message) FROM attachments q JOIN shown USING (id)))"
        ),
        [task.0],
    )
}

/// The runs that showed a picture to their model or left it out, oldest first.
pub fn picture_sends(conn: &Connection, attachment: AttachmentId) -> Result<Vec<ImageSend>> {
    sends(conn, "attachment", attachment.0)
}

/// The pictures `run` showed its model, and those it left out.
pub fn pictures_shown(conn: &Connection, run: RunId) -> Result<Vec<ImageSend>> {
    sends(conn, "run_id", run.0)
}

fn sends(conn: &Connection, by: &str, id: i64) -> Result<Vec<ImageSend>> {
    if !has_table(conn, "image_sends")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT run_id, attachment, left_out, {}, at FROM image_sends WHERE {by} = ?1
         ORDER BY run_id, attachment",
        words_column(conn, "image_sends")?
    ))?;
    let rows = stmt.query_map([id], |r| {
        Ok(ImageSend {
            run: RunId(r.get(0)?),
            attachment: AttachmentId(r.get(1)?),
            left_out: match r.get::<_, Option<String>>(2)? {
                Some(why) => Some(Phrase::recorded(
                    why,
                    r.get::<_, Option<String>>(3)?.as_deref(),
                )),
                None => None,
            },
            at: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What `run` left out that the last run of its Task which had it to show did not, and why: what is
/// news to the sovereign.
pub fn newly_left_out(conn: &Connection, run: RunId) -> Result<Vec<(Attachment, Phrase)>> {
    let mut out = Vec::new();
    for send in pictures_shown(conn, run)? {
        let Some(why) = send.left_out else { continue };
        let known: bool = conn.query_row(
            "SELECT COALESCE((SELECT s.left_out IS NOT NULL
               FROM image_sends s JOIN runs r ON r.id = s.run_id
               WHERE s.attachment = ?1 AND s.run_id < ?2
                 AND r.task_id = (SELECT task_id FROM runs WHERE id = ?2)
               ORDER BY s.run_id DESC LIMIT 1), 0)",
            params![send.attachment.0, run.0],
            |r| r.get(0),
        )?;
        if !known {
            let of = read(conn, "a.id = ?1", [send.attachment.0])?;
            out.extend(of.into_iter().map(|a| (a, why.clone())));
        }
    }
    Ok(out)
}

/// The pictures of earlier messages that go along with the one `run` answers, and did not with the
/// last one: from here on they are paid for again, which is news to the sovereign.
pub fn newly_sent_again(conn: &Connection, run: RunId) -> Result<Vec<Attachment>> {
    if !has_table(conn, "image_sends")? {
        return Ok(Vec::new());
    }
    read(
        conn,
        "a.id IN (SELECT s.attachment FROM image_sends s
           WHERE s.run_id = ?1 AND s.left_out IS NULL)
         AND a.message < (SELECT message FROM run_messages WHERE run_id = ?1)
         AND NOT COALESCE((SELECT s.left_out IS NULL
           FROM image_sends s JOIN run_messages m USING (run_id)
           WHERE s.attachment = a.id AND s.run_id < ?1 AND m.message > a.message
           ORDER BY s.run_id DESC LIMIT 1), 0)",
        [run.0],
    )
}

/// The pictures of an earlier message, to say again with a new one.
pub fn said_again(conn: &Connection, message: MessageId) -> Result<Vec<NewAttachment>> {
    let again = |a: Attachment| {
        Ok(NewAttachment {
            bytes: picture_bytes(conn, &a.image)?,
            number: a.number,
            name: a.name,
            media_type: a.media_type,
            width: a.width,
            height: a.height,
            path: a.path,
            original: a.original,
        })
    };
    pictures_of(conn, message)?.into_iter().map(again).collect()
}

/// The bytes with this hash, checked against it: what is sent again is what was sent.
pub fn picture_bytes(conn: &Connection, hash: &str) -> Result<Vec<u8>> {
    let sql = "SELECT bytes FROM images WHERE hash = ?1";
    let bytes: Vec<u8> = conn
        .query_row(sql, [hash], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Error::Invalid(format!("no picture {hash}")))?;
    if content_hash(&bytes) != hash {
        return Err(Error::Told(Phrase::of(|l| {
            l.records.changed_picture(&hash)
        })));
    }
    Ok(bytes)
}

impl Ledger {
    /// [`Ledger::say`] with pictures, in one commit (Pictures.tla `Say`). `model`: the one the
    /// sovereign picked for this message, in place of the role's. `pasted`: the pieces of `text`
    /// that they pasted.
    pub fn say_with(
        &self,
        conversation: TaskId,
        text: &str,
        about: Option<Ref>,
        pictures: &[NewAttachment],
        model: Option<&str>,
        pasted: &[String],
    ) -> Result<MessageId> {
        let tx = self.write()?;
        let message = self.say(conversation, text, about)?;
        for words in pasted.iter().filter(|w| !w.trim().is_empty()) {
            tx.execute(
                "INSERT INTO pasted (message, words) VALUES (?1, ?2)",
                params![message.0, words],
            )?;
        }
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

    /// [`pictures_of`].
    pub fn attachments(&self, message: MessageId) -> Result<Vec<Attachment>> {
        pictures_of(&self.conn, message)
    }

    /// The pictures that went with the messages of `conversation`, oldest first.
    pub fn attachments_in(&self, conversation: TaskId) -> Result<Vec<Attachment>> {
        let said = "a.message IN (SELECT id FROM talk WHERE conversation = ?1)";
        read(&self.conn, said, [conversation.0])
    }

    pub fn attachment(&self, id: AttachmentId) -> Result<Attachment> {
        read(&self.conn, "a.id = ?1", [id.0])?
            .pop()
            .ok_or_else(|| Error::Missing(id.to_string()))
    }

    /// [`picture_bytes`].
    pub fn image(&self, hash: &str) -> Result<Vec<u8>> {
        picture_bytes(&self.conn, hash)
    }

    /// [`pictures_offered`].
    pub fn pictures_offered(&self, task: TaskId) -> Result<Vec<Attachment>> {
        pictures_offered(&self.conn, task)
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
        sends: &[(AttachmentId, Option<Phrase>)],
    ) -> Result<()> {
        // most messages have no picture, and an answer need not wait for the disk to say so
        if sends.is_empty() {
            return Ok(());
        }
        let tx = self.write()?;
        for (attachment, left_out) in sends {
            tx.execute(
                "INSERT INTO image_sends (run_id, attachment, left_out, words) SELECT ?1, ?2, ?3, ?4
                 WHERE NOT EXISTS (SELECT 1 FROM image_sends WHERE run_id = ?1 AND attachment = ?2)",
                params![
                    run.0,
                    attachment.0,
                    left_out.as_ref().map(Phrase::en),
                    left_out.as_ref().and_then(Phrase::record),
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// [`pictures_shown`].
    pub fn image_sends(&self, run: RunId) -> Result<Vec<ImageSend>> {
        pictures_shown(&self.conn, run)
    }

    /// [`picture_sends`].
    pub fn sends_of(&self, attachment: AttachmentId) -> Result<Vec<ImageSend>> {
        picture_sends(&self.conn, attachment)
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
