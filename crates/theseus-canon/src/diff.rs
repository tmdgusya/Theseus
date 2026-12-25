/// One line of a change as people read it: what stays around it, what goes, what comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLine<'a> {
    Same(&'a str),
    Gone(&'a str),
    New(&'a str),
    /// This many unchanged lines are left out.
    Skip(usize),
}

/// Unchanged lines shown on each side of a change.
const CONTEXT: usize = 3;
/// Past this many cells of work, the changed middle is shown whole: all that goes, all that comes.
const CELLS: usize = 4_000_000;

/// The lines that turn `before` into `after`, with the unchanged stretches between them cut short.
/// Empty when nothing changes.
pub fn diff<'a>(before: &'a str, after: &'a str) -> Vec<DiffLine<'a>> {
    let (a, b): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let mut lines: Vec<DiffLine<'a>> = a[..head].iter().map(|l| DiffLine::Same(l)).collect();
    middle(
        &a[head..a.len() - tail],
        &b[head..b.len() - tail],
        &mut lines,
    );
    lines.extend(a[a.len() - tail..].iter().map(|l| DiffLine::Same(l)));
    cut(&lines)
}

/// [`diff`] as lines of text: `+` comes, `-` goes.
pub fn diff_text(before: &str, after: &str) -> String {
    let line = |l: &DiffLine<'_>| match l {
        DiffLine::Same(l) => format!("  {l}").trim_end().to_owned() + "\n",
        DiffLine::Gone(l) => format!("- {l}\n"),
        DiffLine::New(l) => format!("+ {l}\n"),
        DiffLine::Skip(n) => format!("  … {n} lines\n"),
    };
    diff(before, after).iter().map(line).collect()
}

/// How many lines come, and how many go.
pub fn tally(lines: &[DiffLine<'_>]) -> (usize, usize) {
    let count = |f: fn(&DiffLine<'_>) -> bool| lines.iter().filter(|l| f(l)).count();
    (
        count(|l| matches!(l, DiffLine::New(_))),
        count(|l| matches!(l, DiffLine::Gone(_))),
    )
}

/// The longest common subsequence of `a` and `b`, walked into lines.
fn middle<'a>(a: &[&'a str], b: &[&'a str], out: &mut Vec<DiffLine<'a>>) {
    let w = b.len() + 1;
    if a.len().saturating_mul(b.len()) > CELLS {
        out.extend(a.iter().map(|l| DiffLine::Gone(l)));
        out.extend(b.iter().map(|l| DiffLine::New(l)));
        return;
    }
    // common[i * w + j]: the length for a[i..] and b[j..]
    let mut common = vec![0u32; (a.len() + 1) * w];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i * w + j] = if a[i] == b[j] {
                common[(i + 1) * w + j + 1] + 1
            } else {
                common[(i + 1) * w + j].max(common[i * w + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(DiffLine::Same(a[i]));
            (i, j) = (i + 1, j + 1);
        } else if j == b.len() || (i < a.len() && common[(i + 1) * w + j] >= common[i * w + j + 1])
        {
            out.push(DiffLine::Gone(a[i]));
            i += 1;
        } else {
            out.push(DiffLine::New(b[j]));
            j += 1;
        }
    }
}

fn cut<'a>(lines: &[DiffLine<'a>]) -> Vec<DiffLine<'a>> {
    let changed: Vec<usize> = (0..lines.len())
        .filter(|&i| !matches!(lines[i], DiffLine::Same(_)))
        .collect();
    let near = |i: usize| {
        let next = changed.partition_point(|&c| c < i);
        let close = |c: Option<&usize>| c.is_some_and(|c| c.abs_diff(i) <= CONTEXT);
        close(changed.get(next)) || close(next.checked_sub(1).and_then(|p| changed.get(p)))
    };
    let mut out = Vec::new();
    if changed.is_empty() {
        return out;
    }
    for (i, line) in lines.iter().enumerate() {
        if near(i) {
            out.push(*line);
        } else if let Some(DiffLine::Skip(n)) = out.last_mut() {
            *n += 1;
        } else {
            out.push(DiffLine::Skip(1));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use DiffLine::{Gone, New, Same, Skip};

    #[test]
    fn a_change_shows_with_the_lines_around_it() {
        assert_eq!(diff("a\nb\n", "a\nb\n"), []);
        assert_eq!(diff("", "a\nb\n"), [New("a"), New("b")]);
        assert_eq!(
            diff(
                "1\n2\n3\n4\n5\n6\n7\n8\n9\n",
                "1\n2\n3\n4\nfive\n6\n7\n8\n9\n"
            ),
            [
                Skip(1),
                Same("2"),
                Same("3"),
                Same("4"),
                Gone("5"),
                New("five"),
                Same("6"),
                Same("7"),
                Same("8"),
                Skip(1)
            ]
        );
        assert_eq!(
            diff("a\nb\nc\nd\n", "x\nb\nd\ny\n"),
            [
                Gone("a"),
                New("x"),
                Same("b"),
                Gone("c"),
                Same("d"),
                New("y")
            ]
        );
    }
}
