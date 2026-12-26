//! `/why picture/3` and `theseus why picture/3`: where a picture came from, and where it went.

use std::fmt::Write as _;

use theseus_host::ledger::{Attachment, AttachmentId, Error, ImageSend, Ledger, Talk};
use theseus_lang::{Lang, Phrase, padded};

use crate::print::{inline, short_model};

/// The picture that `target` names.
pub fn target(target: &str) -> Option<AttachmentId> {
    let id = target.strip_prefix("picture/")?.parse().ok()?;
    Some(AttachmentId(id))
}

/// `[Image 1: error.png] picture/3`.
pub fn named(a: &Attachment) -> String {
    format!("{} {}", inline(&a.tag()), a.id)
}

pub fn why(ledger: &Ledger, id: AttachmentId) -> Result<Phrase, Error> {
    // read once, said in every language
    let known = Known::read(ledger, id)?;
    Ok(Phrase::with(|lang| known.told(lang)))
}

struct Known {
    a: Attachment,
    said: Talk,
    /// The model each time, the run, when, and why it was left out.
    sends: Vec<(String, ImageSend)>,
}

impl Known {
    fn read(ledger: &Ledger, id: AttachmentId) -> Result<Known, Error> {
        let a = ledger.attachment(id)?;
        let said = ledger.message(a.message)?;
        let mut sends = Vec::new();
        for send in ledger.sends_of(id)? {
            let run = ledger.run(send.run)?;
            let model = match run.plank_set.0.get("model") {
                Some(reference) => format!("{} ({reference})", short_model(&run.model)),
                None => short_model(&run.model),
            };
            sends.push((format!("{model} · {} · ", run.id), send));
        }
        Ok(Known { a, said, sends })
    }

    fn told(&self, lang: Lang) -> String {
        let (t, a, said) = (&lang.went, &self.a, &self.said);
        let mut out = format!("{} · {}\n", a.id, inline(&a.tag()));
        let mut line = |name: &str, value: String| {
            let _ = writeln!(out, "  {}{value}", padded(name, 11));
        };
        let words = inline(said.text.as_deref().unwrap_or_default());
        line(
            t.went_with,
            format!("{} \"{words}\" · {}", a.message, said.at),
        );
        let from = a.path.as_deref().map(inline);
        line(t.from, from.unwrap_or_else(|| t.clipboard.into()));
        let o = &a.original;
        let (size, sent) = (t.bytes(&o.size), t.bytes(&a.size));
        let shape = format!("{} · {}x{}", o.media_type, o.width, o.height);
        line("", format!("{shape} · {size} · sha256 {}", o.hash));
        let shape = format!("{} · {}x{}", a.media_type, a.width, a.height);
        line(t.sent_as, format!("{shape} · {sent} · sha256 {}", a.image));
        line("", t.anew.into());
        for (to, send) in &self.sends {
            match &send.left_out {
                None => line(t.sent_to, format!("{to}{}", send.at)),
                Some(why) => line(t.kept_from, format!("{to}{}", inline(why.is(lang)))),
            }
        }
        if self.sends.is_empty() {
            let _ = writeln!(out, "  {}", t.nobody);
        }
        out
    }
}
