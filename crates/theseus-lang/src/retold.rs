//! What a record says in English, told again in another language.

use std::borrow::Cow;
use std::fmt::Display;

use crate::Lang;

/// `text` in `lang`, if it is what `say` makes in English of some words put into it, each once and
/// in that order.
pub fn retold<const N: usize>(
    text: &str,
    lang: Lang,
    say: impl Fn(Lang, [&dyn Display; N]) -> String,
) -> Option<String> {
    let gaps: [char; N] = std::array::from_fn(|i| char::from(i as u8 + 1));
    let form = say(Lang::En, gaps.each_ref().map(|gap| gap as &dyn Display));
    let mut fixed = form.split(gaps);
    let mut rest = text.strip_prefix(fixed.next()?)?;
    let mut words = [""; N];
    for (i, word) in words.iter_mut().enumerate() {
        let after = fixed.next()?;
        let (said, more) = match i + 1 == N {
            true => (rest.strip_suffix(after)?, ""),
            false => rest.split_once(after)?,
        };
        (*word, rest) = (said, more);
    }
    Some(say(lang, words.each_ref().map(|word| word as &dyn Display)))
}

/// What a dream saw in the records of the day, by the title it gives the page about it.
pub fn seen(title: &str, lang: Lang) -> Cow<'_, str> {
    let (en, to) = (&Lang::En.reason, &lang.reason);
    if title == en.diverged {
        return to.diverged.into();
    }
    if title == en.declined {
        return to.declined.into();
    }
    if title == en.lessons {
        return to.lessons.into();
    }
    let status = |said: &str| {
        let (en, to) = (&Lang::En.status, &lang.status);
        let all = [
            (en.done, to.done),
            (en.partial, to.partial),
            (en.blocked, to.blocked),
            (en.failed, to.failed),
        ];
        let known = all.into_iter().find(|(word, _)| *word == said);
        known.map_or(said.to_owned(), |(_, word)| word.to_owned())
    };
    retold(title, lang, |l, [name, error]| {
        l.reason.call_failed(name, error)
    })
    .or_else(|| retold(title, lang, |l, [error]| l.reason.threw(error)))
    .or_else(|| {
        let said = title.strip_prefix(&en.reported(&""))?;
        Some(to.reported(&status(said)))
    })
    .map_or(title.into(), Cow::from)
}
