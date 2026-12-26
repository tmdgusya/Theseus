//! What the bridge can do, offered in a conversation (`spec/ConversationActs.tla`): the cards, what
//! the sovereign decided about each, and what came of it. That nothing is decided twice, late, or
//! without a message behind it is the schema's rule, so no caller can get around it.

use rusqlite::{Connection, OptionalExtension, Row, params};
use theseus_lang::Phrase;

use crate::{
    ActChoice, ActOffer, ActOption, Error, ExecutionId, Ledger, MessageId, OfferId, Result, Seq,
    TaskId,
};

const COLUMNS: &str =
    "o.id, o.conversation, o.message, o.execution, o.seq, o.options, o.look, o.at,
    c.option, c.at, r.ok, r.text, c.offer, r.words
    FROM action_offers o LEFT JOIN action_choices c ON c.offer = o.id
    LEFT JOIN action_outcomes r ON r.offer = o.id";

impl Ledger {
    /// Puts a card in the conversation (ConversationActs.tla `OfferAct`), from call `seq` of an
    /// execution that belongs to an answer. The same call again is the same card.
    pub fn offer_acts(
        &self,
        execution: ExecutionId,
        seq: Seq,
        options: &[ActOption],
    ) -> Result<OfferId> {
        if let Some(o) = self.act_offer_at(execution, seq)? {
            return Ok(o.id);
        }
        let message = match self.run_of(execution)? {
            Some(run) => self.message_of(run)?,
            None => None,
        };
        let message = message
            .ok_or_else(|| Error::Invalid(format!("{execution} is not answering a message")))?;
        self.conn.execute(
            "INSERT INTO action_offers (conversation, message, execution, seq, options, look)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                message.conversation.0,
                message.id.0,
                execution.0,
                seq,
                serde_json::to_string(options)?,
                options.iter().all(|o| o.look),
            ],
        )?;
        Ok(OfferId(self.conn.last_insert_rowid()))
    }

    pub fn act_offer(&self, id: OfferId) -> Result<ActOffer> {
        self.conn
            .query_row(&format!("SELECT {COLUMNS} WHERE o.id = ?1"), [id.0], |r| {
                Ok(offer_row(r))
            })
            .optional()?
            .ok_or_else(|| Error::Missing(id.to_string()))?
    }

    /// The card that call `seq` of `execution` put in the conversation.
    pub fn act_offer_at(&self, execution: ExecutionId, seq: Seq) -> Result<Option<ActOffer>> {
        self.conn
            .query_row(
                &format!("SELECT {COLUMNS} WHERE o.execution = ?1 AND o.seq = ?2"),
                params![execution.0, seq],
                |r| Ok(offer_row(r)),
            )
            .optional()?
            .transpose()
    }

    /// Every card of a conversation, oldest first.
    pub fn act_offers(&self, conversation: TaskId) -> Result<Vec<ActOffer>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} WHERE o.conversation = ?1 ORDER BY o.id"
        ))?;
        let rows = stmt.query_map([conversation.0], |r| Ok(offer_row(r)))?;
        rows.map(|r| r?).collect()
    }

    /// The cards, of every conversation, that offer to pass something on to the crew of `task`, or
    /// of the work it tries again or goes on with.
    pub fn acts_that_tell(&self, task: TaskId) -> Result<Vec<ActOffer>> {
        let mut stmt = self.conn.prepare(&format!(
            "WITH RECURSIVE same (id) AS (
               SELECT ?1 UNION SELECT t.of FROM same JOIN tries t ON t.task_id = same.id)
             SELECT {COLUMNS} WHERE EXISTS (
               SELECT 1 FROM json_each(o.options) x
               WHERE json_extract(x.value, '$.tells.task') IN same) ORDER BY o.id"
        ))?;
        let rows = stmt.query_map([task.0], |r| Ok(offer_row(r)))?;
        rows.map(|r| r?).collect()
    }

    /// The cards decided after line `from` of the conversation and before line `to` was said.
    pub fn acts_decided(
        &self,
        conversation: TaskId,
        from: MessageId,
        to: MessageId,
    ) -> Result<Vec<ActOffer>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} WHERE o.conversation = ?1 AND c.after >= ?2 AND c.after < ?3
             ORDER BY c.at, o.id"
        ))?;
        let rows = stmt.query_map([conversation.0, from.0, to.0], |r| Ok(offer_row(r)))?;
        rows.map(|r| r?).collect()
    }

    /// The cards something was chosen on that nothing is told of yet, oldest first: it is under way,
    /// or the process that had it is gone.
    pub fn acts_without_end(&self) -> Result<Vec<ActOffer>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} WHERE c.option IS NOT NULL AND r.offer IS NULL ORDER BY o.id"
        ))?;
        let rows = stmt.query_map([], |r| Ok(offer_row(r)))?;
        rows.map(|r| r?).collect()
    }

    /// The sovereign chooses `option` of a card (ConversationActs.tla `Choose`), or `None`: not now
    /// (`Decline`). Recorded before anything is done; refused for a card already decided, one that
    /// only shows something, and one that a later answer replaced.
    pub fn choose_act(&self, offer: OfferId, option: Option<usize>) -> Result<()> {
        let tx = self.write()?;
        choose(&tx, offer, option)?;
        tx.commit()?;
        Ok(())
    }

    /// PassedOn.tla `Pick`: the sovereign chooses `option` of a card, which passes something on to a
    /// crew at work. The choice, the word and what came of it are one commit, so no crash leaves a
    /// choice that reached nobody. `told`: what to say when it went. Returns what came of it: `Err`
    /// says why no crew hears it.
    pub fn pass_on(
        &self,
        offer: OfferId,
        option: usize,
        told: &Phrase,
    ) -> Result<std::result::Result<Phrase, Phrase>> {
        let card = self.act_offer(offer)?;
        let tells = card.options.get(option).and_then(|o| o.tells.as_ref());
        let tells =
            tells.ok_or_else(|| Error::Invalid(format!("{offer} passes nothing on there")))?;
        let tx = self.write()?;
        choose(&tx, offer, Some(option))?;
        let came = match self.say_from_card(&tx, offer, tells) {
            Ok(_) => Ok(told.clone()),
            Err(Error::Told(why)) => Err(why),
            Err(e) => return Err(e),
        };
        write_came(&tx, offer, &came)?;
        tx.commit()?;
        Ok(came)
    }

    /// What came of the option chosen (ConversationActs.tla `Tell`), as it was said on the bridge.
    pub fn act_came(
        &self,
        offer: OfferId,
        came: &std::result::Result<Phrase, Phrase>,
    ) -> Result<()> {
        write_came(&self.conn, offer, came)
    }
}

/// [`Ledger::choose_act`], in the caller's transaction.
fn choose(tx: &Connection, offer: OfferId, option: Option<usize>) -> Result<()> {
    let taken = tx
        .query_row(
            "SELECT 1 FROM action_choices WHERE offer = ?1",
            [offer.0],
            |_| Ok(()),
        )
        .optional()?;
    if taken.is_some() {
        return Err(Error::Told(Phrase::of(|l| l.records.decided(&offer))));
    }
    tx.execute(
        "INSERT INTO action_choices (offer, option, after)
         VALUES (?1, ?2, (SELECT max(t.id) FROM talk t JOIN action_offers o
                          ON o.conversation = t.conversation WHERE o.id = ?1))",
        params![offer.0, option.map(|n| n as i64)],
    )?;
    Ok(())
}

/// [`Ledger::act_came`], in the caller's transaction.
fn write_came(
    conn: &Connection,
    offer: OfferId,
    came: &std::result::Result<Phrase, Phrase>,
) -> Result<()> {
    let (ok, text) = match came {
        Ok(said) => (true, said),
        Err(why) => (false, why),
    };
    conn.execute(
        "INSERT INTO action_outcomes (offer, ok, text, words) VALUES (?1, ?2, ?3, ?4)",
        params![offer.0, ok, text.en(), text.record()],
    )?;
    Ok(())
}

fn offer_row(r: &Row) -> Result<ActOffer> {
    let choice = match r.get::<_, Option<i64>>(12)? {
        None => None,
        Some(_) => Some(ActChoice {
            option: r.get::<_, Option<i64>>(8)?.map(|n| n.max(0) as usize),
            at: r.get(9)?,
            came: match r.get::<_, Option<bool>>(10)? {
                None => None,
                Some(ok) => {
                    let words: Option<String> = r.get(13)?;
                    let said = Phrase::recorded(r.get(11)?, words.as_deref());
                    Some(if ok { Ok(said) } else { Err(said) })
                }
            },
        }),
    };
    Ok(ActOffer {
        id: OfferId(r.get(0)?),
        conversation: TaskId(r.get(1)?),
        message: MessageId(r.get(2)?),
        execution: ExecutionId(r.get(3)?),
        seq: r.get(4)?,
        options: serde_json::from_str(&r.get::<_, String>(5)?)?,
        look: r.get(6)?,
        at: r.get(7)?,
        choice,
    })
}
