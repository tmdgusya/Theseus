//! `/why picture/3` and `theseus why picture/3`: where a picture came from, and where it went.

use theseus_crew::Failure;
use theseus_host::ledger::{Attachment, AttachmentId, Ledger};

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

pub fn why(ledger: &Ledger, id: AttachmentId) -> Result<String, Failure> {
    let err = |e: theseus_host::ledger::Error| Failure(e.to_string());
    let a = ledger.attachment(id).map_err(err)?;
    let said = ledger.message(a.message).map_err(err)?;
    let from = match &a.path {
        Some(path) => inline(path),
        None => "the clipboard".into(),
    };
    let o = &a.original;
    let mut out = format!(
        "{id} · {}\n  went with  {} \"{}\" · {}\n  from       {from}\n             {} · {}x{} · {} bytes · sha256 {}\n  sent as    {} · {}x{} · {} bytes · sha256 {}\n             written anew: where and when it was taken, and anything else in the file, stayed here\n",
        inline(&a.tag()),
        a.message,
        inline(said.text.as_deref().unwrap_or_default()),
        said.at,
        o.media_type,
        o.width,
        o.height,
        o.size,
        o.hash,
        a.media_type,
        a.width,
        a.height,
        a.size,
        a.image,
    );
    let sends = ledger.sends_of(id).map_err(err)?;
    if sends.is_empty() {
        out.push_str("  nobody was sent it\n");
    }
    for send in sends {
        let run = ledger.run(send.run).map_err(err)?;
        let model = match run.plank_set.0.get("model") {
            Some(reference) => format!("{} ({reference})", short_model(&run.model)),
            None => short_model(&run.model),
        };
        out.push_str(&match send.left_out {
            None => format!("  sent to    {model} · {} · {}\n", run.id, send.at),
            Some(why) => format!("  kept from  {model} · {} · {}\n", run.id, inline(&why)),
        });
    }
    Ok(out)
}
