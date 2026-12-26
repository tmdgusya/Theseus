//! Pages that say a rule the sovereign did not decide, and the cards that ask about them. Work is
//! held to what they picked, by the ledger (Canon.tla `HeldTo`); nothing here changes that before
//! they pick.

use theseus_genesis::{Full, HeldRule, Loose, Rules, Stands};
use theseus_lang::Lang;
use theseus_ledger::{ProposalId, RulePick, RuleWords, Seen, content_hash};

use crate::app::{Choice, Tui};
use rusqlite::Connection;
use theseus_canon::Bundle;

/// How the pages stand to the ledger.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Weighed {
    pub rules: Rules,
    /// Those they were not asked about yet, or not since the page changed ([`Rules::unasked`]).
    loose: Vec<Loose>,
    otherwise: Vec<HeldRule>,
}

impl Weighed {
    /// Compares the pages with the ledger. `None`: it cannot be read now.
    pub fn read(conn: &Connection, world: &Bundle) -> Option<Weighed> {
        let rules = Rules::read(conn, world).ok()?;
        let (loose, otherwise) = rules.unasked(conn).ok()?;
        let (loose, otherwise) = (loose.into_iter().cloned(), otherwise.into_iter().cloned());
        Some(Weighed {
            loose: loose.collect(),
            otherwise: otherwise.collect(),
            rules,
        })
    }
}

#[derive(Default)]
pub(crate) struct Kept {
    pub weighed: Weighed,
    /// The rules nobody picked here that they were not asked about yet.
    pub loose: Vec<Loose>,
    /// Those whose page reads otherwise than they decided, and that they were not asked about.
    pub otherwise: Vec<HeldRule>,
    /// The branch that a pick about one is committed to.
    pub branch: Option<String>,
    /// Picked on this screen, and being carried out.
    sent: Vec<Seen>,
    /// The look that shows what became of those.
    told: Option<u64>,
}

/// The pages on a card, as they read when it was drawn. A pick is for those words: when one of the
/// pages reads otherwise, it is a pick on another card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shown {
    /// The change that made the rule; `None`: the card of every rule nobody picked here.
    pub of: Option<ProposalId>,
    /// What tells these pages from any others.
    hash: [u8; 32],
}

impl Shown {
    fn made(of: Option<ProposalId>, pages: &[Seen]) -> Shown {
        let all: String = (pages.iter())
            .map(|s| format!("{}\n{}\n", s.page, s.hash))
            .collect();
        let hash = content_hash(all.as_bytes());
        let mut at = hash.bytes();
        Shown {
            of,
            hash: std::array::from_fn(|_| at.next().unwrap_or_default()),
        }
    }

    pub fn rule(rule: &HeldRule) -> Shown {
        Shown::made(Some(rule.decided), &[rule.seen()])
    }

    pub fn loose(rules: &[Loose]) -> Shown {
        Shown::made(None, &rules.iter().map(Loose::seen).collect::<Vec<_>>())
    }
}

/// What can be picked on such a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnPage {
    Hold,
    Restore,
    Drop,
    Leave,
}

/// The buttons of the card about one rule whose page was changed. `fits`: there is room for the
/// words the page has now.
pub(crate) fn choices_of(rule: &HeldRule, fits: bool, lang: Lang) -> Vec<(Choice, &'static str)> {
    let t = &lang.rules;
    let picks = match &rule.page {
        Stands::Otherwise(Some(_)) => [
            (OnPage::Restore, t.mine_back),
            (OnPage::Hold, t.take_new),
            (OnPage::Leave, t.leave_page),
        ],
        _ => [
            (OnPage::Restore, t.put_back),
            (OnPage::Drop, t.drop),
            (OnPage::Leave, t.leave_page),
        ],
    };
    let shown = Shown::rule(rule);
    (picks.into_iter())
        .filter(|(pick, _)| fits || *pick != OnPage::Hold)
        .map(|(pick, word)| (Choice::Rule(shown, pick), word))
        .collect()
}

/// The one that changes nothing stands first: the arrows go there, and somebody else wrote these.
/// `fit`: how many of them there is room for.
pub(crate) fn choices_about(
    loose: &[Loose],
    fit: usize,
    lang: Lang,
) -> Vec<(Choice, &'static str)> {
    let shown = Shown::loose(loose);
    let hold = match fit {
        0 => None,
        n if n < loose.len() => Some(lang.rules.hold_fitting),
        _ => Some(lang.rules.hold),
    };
    let hold = hold.map(|word| (Choice::Rule(shown, OnPage::Hold), word));
    [(Choice::Rule(shown, OnPage::Leave), lang.rules.leave_out)]
        .into_iter()
        .chain(hold)
        .collect()
}

impl Tui {
    /// The pages were compared with the ledger again, or what was picked came to its end.
    pub(crate) fn weigh_rules(&mut self, weighed: Option<Weighed>) {
        if self.kept.told.is_some_and(|look| look <= self.came) {
            self.kept.told = None;
            self.kept.sent.clear();
        }
        if let Some(weighed) = weighed {
            self.dirty |= weighed != self.kept.weighed;
            self.kept.weighed = weighed;
        }
        let new = |seen: Seen| !self.kept.sent.contains(&seen);
        let all = &self.kept.weighed;
        let loose = all.loose.iter().filter(|l| new(l.seen())).cloned();
        let otherwise = all.otherwise.iter().filter(|h| new(h.seen())).cloned();
        let (loose, otherwise): (Vec<_>, Vec<_>) = (loose.collect(), otherwise.collect());
        let branch = self.git.branch();
        self.dirty |= loose != self.kept.loose
            || otherwise != self.kept.otherwise
            || branch != self.kept.branch;
        (self.kept.loose, self.kept.otherwise) = (loose, otherwise);
        self.kept.branch = branch;
    }

    pub(crate) fn rule_choices(&self) -> Vec<Choice> {
        let mut out = Vec::new();
        if !self.kept.loose.is_empty() {
            let fit = self.room_for_loose().iter().filter(|r| r.is_ok()).count();
            out.extend(choices_about(&self.kept.loose, fit, self.lang));
        }
        for rule in &self.kept.otherwise {
            out.extend(choices_of(rule, self.room_for(rule).is_ok(), self.lang));
        }
        out.into_iter().map(|(c, _)| c).collect()
    }

    /// Whether each rule nobody picked here can be kept, if all that can are.
    pub(crate) fn room_for_loose(&self) -> Vec<Result<(), Full>> {
        self.kept.weighed.rules.room_for(&self.kept.loose)
    }

    /// Whether the words that the page of `rule` has now can be kept in its place.
    pub(crate) fn room_for(&self, rule: &HeldRule) -> Result<(), Full> {
        match &rule.page {
            Stands::Otherwise(Some(way)) => self.kept.weighed.rules.room(&rule.id, way),
            _ => Ok(()),
        }
    }

    /// The pages that the card of `of` is about now.
    pub(crate) fn pages_on(&self, of: Option<ProposalId>) -> Vec<Seen> {
        match of {
            None => self.kept.loose.iter().map(Loose::seen).collect(),
            Some(id) => (self.kept.otherwise.iter())
                .filter(|h| h.decided == id)
                .map(HeldRule::seen)
                .collect(),
        }
    }

    pub(crate) fn pick_rule(&mut self, shown: Shown, pick: OnPage) {
        if Shown::made(shown.of, &self.pages_on(shown.of)) != shown {
            self.missed();
            return;
        }
        let as_said = |way: &theseus_canon::Way| {
            RulePick::Hold(RuleWords {
                said: way.said.clone(),
                means: way.means.clone(),
                when: way.when.clone(),
            })
        };
        let word = |way: Option<&theseus_canon::Way>| match (pick, way) {
            (OnPage::Hold, Some(way)) => as_said(way),
            (OnPage::Restore, _) => RulePick::Restore,
            (OnPage::Drop, _) => RulePick::Drop,
            _ => RulePick::Leave,
        };
        let picks: Vec<(Seen, RulePick)> = match shown.of {
            // one there is no room for is not held, and is asked about again
            None => (self.kept.loose.iter())
                .zip(self.room_for_loose())
                .filter(|(_, room)| pick != OnPage::Hold || room.is_ok())
                .map(|(l, _)| (l.seen(), word(Some(&l.way))))
                .collect(),
            Some(id) => (self.kept.otherwise.iter())
                .filter(|h| h.decided == id)
                .map(|h| match &h.page {
                    Stands::Otherwise(way) => (h.seen(), word(way.as_ref())),
                    _ => (h.seen(), word(None)),
                })
                .collect(),
        };
        let sent: Vec<Seen> = picks.iter().map(|(seen, _)| seen.clone()).collect();
        let reply = self.has_engine(move |b| b.settle_rules(&picks));
        if reply.is_ok() {
            self.kept.sent.extend(sent);
        }
        self.hear(reply);
        self.weigh_rules(None);
        self.refresh();
    }

    /// The engine said something: what was sent has come to its end, or will not, and then the card
    /// is there again.
    pub(crate) fn rules_heard(&mut self) {
        if self.kept.sent.is_empty() {
            return;
        }
        let look = self.look_again();
        self.kept.told = Some(look);
        if look <= self.came {
            self.weigh_rules(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    use theseus_canon::Way;
    use theseus_ledger::{EntryId, Ledger, PetitionId, TaskId};

    use super::*;
    use crate::{Bridge, Reply, TuiOptions};

    type Picked = Rc<RefCell<Vec<(Seen, RulePick)>>>;

    #[derive(Clone, Default)]
    struct Picks(Picked);

    impl Bridge for Picks {
        fn submit(&mut self, _: &str) -> Reply {
            Ok("".into())
        }
        fn decide(&mut self, _: TaskId, _: bool, _: bool) -> Reply {
            Ok("".into())
        }
        fn answer_petition(&mut self, _: PetitionId, _: &str) -> Reply {
            Ok("".into())
        }
        fn request_correction(&mut self, _: EntryId, _: &str) -> Reply {
            Ok("".into())
        }
        fn settle_rules(&mut self, picks: &[(Seen, RulePick)]) -> Reply {
            self.0.borrow_mut().extend_from_slice(picks);
            Ok("".into())
        }
    }

    fn way(said: &str) -> Way {
        Way {
            said: said.into(),
            means: None,
            when: theseus_canon::ALL_WORK.into(),
            said_in: None,
        }
    }

    /// The page says `said`: that of a rule they keep, or one that nobody picked here.
    fn weighed(said: &str, held: bool) -> Weighed {
        let id: theseus_canon::ConceptId = "always/rule-1.md".parse().unwrap();
        let hash = content_hash(said.as_bytes());
        let mut all = Weighed::default();
        if held {
            all.otherwise.push(HeldRule {
                id,
                way: way("never push"),
                decided: ProposalId(1),
                text: String::new(),
                at: String::new(),
                page: Stands::Otherwise(Some(way(said))),
                besides: String::new(),
                hash,
            });
        } else {
            all.loose.push(Loose {
                id,
                way: way(said),
                besides: String::new(),
                hash,
            });
        }
        all
    }

    /// The page is written again between the card and the key: that key was for the words they read,
    /// whether the new ones are on the screen already or not.
    #[test]
    fn a_pick_is_only_ever_for_the_words_that_were_shown() {
        for held in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let db = dir.path().join("ledger.sqlite");
            let l = Ledger::open(&db).unwrap();
            let talk = l.open_conversation("Talk", "world.md").unwrap();
            l.say(talk, "Hello", None).unwrap();
            let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
            let picks = Picks::default();
            let mut opts = TuiOptions::new(&db, world, Box::new(picks.clone()));
            opts.motion = false;
            opts.splash = false;
            let mut tui = Tui::new(opts).unwrap();
            let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
            let mut show = |tui: &mut Tui| {
                term.draw(|f| tui.render(f)).unwrap();
                tui.aim_shown();
                term.backend().to_string()
            };
            let says = |tui: &mut Tui, said: &str| {
                tui.outside(|t| t.weigh_rules(Some(weighed(said, held))));
            };
            let hold = |tui: &Tui| {
                let of = tui.rule_choices().into_iter();
                { of }.find(|c| matches!(c, Choice::Rule(_, OnPage::Hold)))
            };
            let later = |n| Instant::now() + Duration::from_millis(n);
            let enter = |tui: &mut Tui, at| assert!(tui.key_at(KeyEvent::from(KeyCode::Enter), at));

            says(&mut tui, "push only on Fridays");
            assert!(show(&mut tui).contains("push only on Fridays"));
            assert!(tui.key_at(KeyEvent::from(KeyCode::Null), later(1000)));
            let read = hold(&tui).expect("the card is there");
            for drawn in [false, true] {
                tui.chat.pick = Some(read);
                says(&mut tui, &format!("push at any time {drawn}"));
                if drawn {
                    show(&mut tui);
                }
                enter(&mut tui, later(1));
                assert_eq!(*picks.0.borrow(), [], "held: {held}, drawn: {drawn}");
                assert!(tui.notice.as_ref().unwrap().0.contains("changed just now"));
                // however long they wait, that pick stays on what they had read
                tui.pick_rule(
                    match read {
                        Choice::Rule(shown, _) => shown,
                        _ => unreachable!(),
                    },
                    OnPage::Hold,
                );
                assert_eq!(*picks.0.borrow(), []);
            }

            let now = show(&mut tui);
            assert!(now.contains("push at any time true"), "{now}");
            tui.chat.pick = hold(&tui);
            show(&mut tui);
            enter(&mut tui, later(1000));
            let picks = picks.0.borrow();
            let [(seen, RulePick::Hold(words))] = &picks[..] else {
                panic!("{picks:?}")
            };
            assert_eq!(words.said, "push at any time true");
            assert_eq!(seen.hash, content_hash(words.said.as_bytes()));
        }
    }

    /// `n` words, each of which is only once in them.
    fn many(n: usize, of: &str) -> Vec<String> {
        (0..n).map(|i| format!("{of}{i:05}")).collect()
    }

    /// So many rules there is room for.
    const FIT: usize = 12;

    /// Whatever the page says and however little fits: no pick goes out before all the words it
    /// takes were on the screen, and the buttons stand right under them.
    #[test]
    fn no_pick_goes_out_for_words_that_were_never_on_the_screen() {
        let lines = |n| many(n, "note").join("\n");
        let besides = [
            String::new(),
            lines(12),
            lines(60),
            many(2300, "note").join(" "),
            "x".repeat(20_000),
        ];
        let rules = [many(1, "rule"), many(12, "rule"), many(240, "rule")];
        let sizes = [(100, 24), (80, 24), (100, 30), (41, 13)];
        let all = (besides.iter()).flat_map(|b| rules.iter().map(move |r| (b, r)));
        // the longest of both only by themselves
        let all = all.filter(|(b, r)| b.len() < 200 || r.len() < 200);
        for ((besides, rule), (w, h)) in all.flat_map(|x| sizes.map(|size| (x, size))) {
            for (held, several) in [(true, false), (false, false), (false, true)] {
                let dir = tempfile::tempdir().unwrap();
                let db = dir.path().join("ledger.sqlite");
                let l = Ledger::open(&db).unwrap();
                let talk = l.open_conversation("Talk", "world.md").unwrap();
                l.say(talk, "Hello", None).unwrap();
                let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
                let picks = Picks::default();
                let mut opts = TuiOptions::new(&db, world, Box::new(picks.clone()));
                (opts.motion, opts.splash) = (false, false);
                let mut tui = Tui::new(opts).unwrap();
                // one rule of many words, or a rule for each
                let mut now = weighed(&rule.join(" "), held);
                now.otherwise
                    .iter_mut()
                    .for_each(|h| h.besides.clone_from(besides));
                if several {
                    let rules = rule.iter().take(FIT);
                    now.loose = rules.flat_map(|r| weighed(r, false).loose).collect();
                }
                now.loose
                    .iter_mut()
                    .for_each(|l| l.besides.clone_from(besides));
                let takes: Vec<&String> = match several {
                    true => rule.iter().take(FIT).collect(),
                    false => rule.iter().collect(),
                };
                tui.weigh_rules(Some(now));
                let of = format!(
                    "{w}x{h}, held {held}, {} beside {}",
                    besides.len(),
                    takes.len()
                );

                let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
                let mut seen = HashSet::new();
                let mut show = |tui: &mut Tui| {
                    term.draw(|f| tui.render(f)).unwrap();
                    let now = term.backend().to_string();
                    seen.extend(now.split(|c: char| !c.is_alphanumeric()).map(str::to_owned));
                    now
                };
                let first = show(&mut tui);
                // the last words of the rule are in sight with what can be done about it
                assert!(
                    first.contains(takes[takes.len() - 1].as_str()),
                    "{of}: {first}"
                );
                let hold = |c: &Choice| matches!(c, Choice::Rule(_, OnPage::Hold));
                tui.chat.pick = tui.rule_choices().into_iter().find(hold);
                // pressed in one go with the arrow, before a frame
                for n in 0.. {
                    assert!(n < 2000, "{of}: it never goes out\n{}", show(&mut tui));
                    let hidden = tui.chat.hidden;
                    tui.key(KeyEvent::from(KeyCode::Enter));
                    if !picks.0.borrow().is_empty() {
                        assert!(!hidden, "{of}");
                        break;
                    }
                    let now = show(&mut tui);
                    let done = !tui.chat.hidden;
                    assert_eq!(now.contains("Enter show it"), !done, "{of}: {now}");
                }
                for word in takes {
                    assert!(seen.contains(word), "{of}: {word} was never drawn");
                }
                assert_eq!(picks.0.borrow().len(), tui.kept.weighed.loose.len().max(1));
            }
        }
    }

    /// What there is no room for is told right above the buttons, and no button promises it.
    #[test]
    fn a_rule_there_is_no_room_for_says_so_before_it_can_be_picked() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.sqlite");
        let l = Ledger::open(&db).unwrap();
        let talk = l.open_conversation("Talk", "world.md").unwrap();
        l.say(talk, "Hello", None).unwrap();
        let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        let picks = Picks::default();
        let mut opts = TuiOptions::new(&db, world, Box::new(picks.clone()));
        (opts.motion, opts.splash) = (false, false);
        let mut tui = Tui::new(opts).unwrap();
        let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
        let mut show = |tui: &mut Tui| {
            term.draw(|f| tui.render(f)).unwrap();
            let screen = term.backend().to_string().replace(['"', '│'], "");
            screen.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let held = |said: &str| HeldRule {
            page: Stands::AsDecided,
            way: way(said),
            ..weighed(said, true).otherwise.remove(0)
        };
        let has = |tui: &Tui, what| {
            let is = |c: &Choice| matches!(c, Choice::Rule(_, p) if *p == what);
            tui.rule_choices().iter().any(is)
        };
        let long = many(600, "rule").join(" ");

        // the page of a rule they keep, and a page nobody picked here
        for kept in [true, false] {
            tui.weigh_rules(Some(weighed(&long, kept)));
            let now = show(&mut tui);
            let (told, buttons) = now
                .split_once("too long to keep")
                .unwrap_or_else(|| panic!("{now}"));
            assert!(told.contains("rule00599"), "under its words: {now}");
            assert!(buttons.contains("Said in fewer words"), "{now}");
            assert!(!now.contains("Take the new words") && !now.contains("Hold work to it"));
            assert!(!has(&tui, OnPage::Hold));
            assert!(has(&tui, OnPage::Leave) && has(&tui, OnPage::Restore) == kept);
        }

        // two of which one fits beside what they keep: that one can be held, and no other is sent
        let mut two = weighed("ask first", false);
        two.loose
            .insert(0, weighed(&long[..1500], false).loose.remove(0));
        two.rules.held.push(held(&"k".repeat(2000)));
        tui.weigh_rules(Some(two.clone()));
        let now = show(&mut tui);
        assert!(
            now.contains("does not fit beside the one you keep"),
            "{now}"
        );
        assert!(now.contains("Hold work to what fits"), "{now}");
        let hold = |c: &Choice| matches!(c, Choice::Rule(_, OnPage::Hold));
        tui.chat.pick = tui.rule_choices().into_iter().find(hold);
        for _ in 0..20 {
            show(&mut tui);
            tui.key(KeyEvent::from(KeyCode::Enter));
        }
        let sent: Vec<_> = picks.0.borrow().clone();
        let [(_, RulePick::Hold(words))] = &sent[..] else {
            panic!("{sent:?}")
        };
        assert_eq!(words.said, "ask first");
        // the other is asked about still
        tui.weigh_rules(None);
        assert_eq!(tui.kept.loose, two.loose[..1]);
        assert!(show(&mut tui).contains("does not fit"));

        // a rule in the place of another takes its room
        let mut other = weighed(&"n".repeat(2000), true);
        other.rules.held = other.otherwise.clone();
        other.rules.held[0].way = way(&"k".repeat(2000));
        tui.weigh_rules(Some(other));
        assert!(has(&tui, OnPage::Hold));
    }

    /// A card that fits comes whole, a higher one from where it was not read; and words that come
    /// in place of others are read again.
    #[test]
    fn enter_brings_the_words_that_were_scrolled_past() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.sqlite");
        let l = Ledger::open(&db).unwrap();
        let talk = l.open_conversation("Talk", "world.md").unwrap();
        l.say(talk, &many(60, "talk").join("\n"), None).unwrap();
        let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        let picks = Picks::default();
        let mut opts = TuiOptions::new(&db, world, Box::new(picks.clone()));
        (opts.motion, opts.splash) = (false, false);
        let mut tui = Tui::new(opts).unwrap();
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut show = |tui: &mut Tui| {
            term.draw(|f| tui.render(f)).unwrap();
            tui.aim_shown();
            term.backend().to_string()
        };
        tui.chat.top = Some(0);
        tui.weigh_rules(Some(weighed("ask first", false)));
        assert!(!show(&mut tui).contains("ask first"));
        let pick = |tui: &Tui, what| {
            let is = |c: &Choice| matches!(c, Choice::Rule(_, p) if *p == what);
            tui.rule_choices().into_iter().find(is)
        };
        tui.chat.pick = pick(&tui, OnPage::Hold);
        assert!(show(&mut tui).contains("Enter show it"));
        let at = Instant::now();
        tui.key_at(KeyEvent::from(KeyCode::Enter), at);
        let now = show(&mut tui);
        for part in [
            "This project has a rule",
            "ask first",
            "Hold work to it",
            "Enter do it",
        ] {
            assert!(now.contains(part), "{part}: {now}");
        }
        // the same key, still held down
        tui.key_at(
            KeyEvent::from(KeyCode::Enter),
            at + Duration::from_millis(30),
        );
        assert_eq!(*picks.0.borrow(), []);

        // the page has other words now, below what is in sight
        tui.chat.top = Some(0);
        tui.weigh_rules(Some(weighed("never ask", false)));
        tui.chat.pick = pick(&tui, OnPage::Hold);
        show(&mut tui);
        let later = Instant::now() + Duration::from_millis(1000);
        tui.key_at(KeyEvent::from(KeyCode::Enter), later);
        assert_eq!(*picks.0.borrow(), []);
        assert!(show(&mut tui).contains("never ask"));
        // to leave a page as it is takes none of its words
        tui.weigh_rules(Some(weighed(&many(900, "rule").join(" "), false)));
        tui.chat.pick = pick(&tui, OnPage::Leave);
        tui.chat.reveal = true;
        assert!(!show(&mut tui).contains("rule00000"));
        assert!(tui.key(KeyEvent::from(KeyCode::Enter)));
        assert!(matches!(picks.0.borrow()[..], [(_, RulePick::Leave)]));
    }
}
