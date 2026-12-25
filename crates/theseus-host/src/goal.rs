//! A goal as the sovereign sets it: their words, and what they may add to them. It is one line, so
//! that a card can say exactly what will be set and `/goal` can take the same by hand:
//! `Tidy the notes | soon | by 2027-01-08 | done when nothing is left in the inbox`.

use std::fmt;

/// Longest text of a goal and of what it is done by, in characters.
const TEXT: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalOrder {
    pub words: String,
    /// For the next days or weeks: a Voyage. Otherwise an epoch.
    pub soon: bool,
    /// `YYYY-MM-DD`.
    pub by: Option<String>,
    pub done_when: Option<String>,
}

/// What can be decided about a goal that was set (Goals.tla `Reach`, `Drop`, `Reopen`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalStep {
    Reach,
    Drop,
    Reopen,
}

impl GoalStep {
    pub const ALL: [GoalStep; 3] = [GoalStep::Reach, GoalStep::Drop, GoalStep::Reopen];

    /// What is typed after `/goal`.
    pub fn verb(self) -> &'static str {
        match self {
            GoalStep::Reach => "done",
            GoalStep::Drop => "drop",
            GoalStep::Reopen => "reopen",
        }
    }

    /// The `theseus.state` it leaves the goal in.
    pub fn state(self) -> &'static str {
        match self {
            GoalStep::Reach => "done",
            GoalStep::Drop => "abandoned",
            GoalStep::Reopen => "active",
        }
    }

    /// `done goals/x.md`: a step and the page of its goal. Anything else is the words of a goal.
    pub fn parse(line: &str) -> Option<(GoalStep, &str)> {
        let (verb, id) = line.trim().split_once(' ')?;
        let step = GoalStep::ALL.into_iter().find(|s| s.verb() == verb)?;
        let id = id.trim();
        let page = id.ends_with(".md") && !id.contains(char::is_whitespace);
        page.then_some((step, id))
    }
}

/// `text` as a day of the calendar, written `YYYY-MM-DD`.
fn is_day(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let [y, m, d] = parts.as_slice() else {
        return false;
    };
    let digits = |p: &str, n: usize| p.len() == n && p.bytes().all(|b| b.is_ascii_digit());
    if !(digits(y, 4) && digits(m, 2) && digits(d, 2)) {
        return false;
    }
    let (y, m, d): (u32, u32, u32) = match (y.parse(), m.parse(), d.parse()) {
        (Ok(y), Ok(m), Ok(d)) => (y, m, d),
        _ => return false,
    };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    (1..=days).contains(&d)
}

impl GoalOrder {
    /// Reads the line. What is not one of the additions belongs to the words.
    pub fn parse(line: &str) -> Result<GoalOrder, String> {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut order = GoalOrder {
            words: String::new(),
            soon: false,
            by: None,
            done_when: None,
        };
        let mut rest = line.as_str();
        while let Some((before, last)) = rest.rsplit_once(" | ") {
            if last == "soon" && !order.soon {
                order.soon = true;
            } else if let Some(day) = last.strip_prefix("by ")
                && order.by.is_none()
            {
                if !is_day(day) {
                    return Err(format!("{day:?} is not a day; write it as 2027-01-31"));
                }
                order.by = Some(day.to_owned());
            } else if let Some(when) = last.strip_prefix("done when ")
                && order.done_when.is_none()
            {
                order.done_when = Some(when.to_owned());
            } else {
                break;
            }
            rest = before;
        }
        order.words = rest.to_owned();
        for text in [Some(&order.words), order.done_when.as_ref()]
            .into_iter()
            .flatten()
        {
            if text.is_empty() || text.chars().count() > TEXT {
                return Err(format!("a goal needs 1 to {TEXT} characters of text"));
            }
        }
        Ok(order)
    }

    /// The goal as a card calls it.
    pub fn called(&self) -> String {
        let mut more = Vec::new();
        if let Some(day) = &self.by {
            more.push(format!("by {day}"));
        }
        if let Some(when) = &self.done_when {
            more.push(format!("done when “{when}”"));
        }
        match more.is_empty() {
            true => format!("“{}”", self.words),
            false => format!("“{}” ({})", self.words, more.join(", ")),
        }
    }
}

impl fmt::Display for GoalOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.words)?;
        if self.soon {
            f.write_str(" | soon")?;
        }
        if let Some(day) = &self.by {
            write!(f, " | by {day}")?;
        }
        if let Some(when) = &self.done_when {
            write!(f, " | done when {when}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_reads_back_as_it_was_written() {
        for line in [
            "Tidy the notes",
            "Tidy the notes | soon",
            "표가 좁은 터미널에서도 온전하다 | soon | by 2028-02-29 | done when 80칸에서 잘리지 않는다",
            "Choose a | b",
        ] {
            assert_eq!(GoalOrder::parse(line).unwrap().to_string(), line);
        }
        let g = GoalOrder::parse("a | b | by 2027-01-31").unwrap();
        assert_eq!((g.words.as_str(), g.soon), ("a | b", false));
        for bad in ["x | by Friday", "x | by 2027-02-29", ""] {
            assert!(GoalOrder::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_step_names_a_page_and_everything_else_is_words() {
        let step = GoalStep::parse("done goals/x.md");
        assert_eq!(step, Some((GoalStep::Reach, "goals/x.md")));
        for words in ["done with it", "drop the old site.md today", "Finish x.md"] {
            assert_eq!(GoalStep::parse(words), None, "{words}");
        }
    }
}
