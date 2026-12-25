//! Code in ink alone: a comment steps back, a keyword stands out, and the rest is plain. Red
//! means "act now" and there is no fourth colour, so weight does what colour does elsewhere.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Plain,
    Keyword,
    /// Comments, and the lines a diff takes away.
    Quiet,
}

struct Lang {
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    /// What opens and closes a string.
    quotes: &'static str,
    words: &'static str,
}

const C_LIKE: Lang = Lang {
    line: &["//"],
    block: Some(("/*", "*/")),
    quotes: "\"'`",
    words: "abstract as async auto await bool boolean break case catch char class const continue \
            default defer delete do double else enum export extends extern final finally float \
            for from func function go goto if implements import in instanceof int interface let \
            long map namespace new null nil override package private protected public range \
            readonly return select short sizeof static struct super switch template this throw \
            throws true false try type typedef typeof undefined union unsigned using val var \
            virtual void volatile when while with yield fun object sealed data guard protocol \
            extension init self",
};
const RUST: Lang = Lang {
    // a lone ' is a lifetime as often as a char
    quotes: "\"",
    words: "as async await break const continue crate dyn else enum extern false fn for if impl in \
            let loop match mod move mut pub ref return self Self static struct super trait true \
            type union unsafe use where while",
    ..C_LIKE
};
const PYTHON: Lang = Lang {
    line: &["#"],
    block: None,
    quotes: "\"'",
    words: "and as assert async await break case class continue def del elif else except False \
            finally for from global if import in is lambda match None nonlocal not or pass raise \
            return True try while with yield begin end module require then unless do self",
};
const SHELL: Lang = Lang {
    words: "case do done elif else esac export fi for function if in local return select set then \
            until while source",
    ..PYTHON
};
/// Settings: comments matter, words do not.
const CONFIG: Lang = Lang {
    words: "true false null yes no",
    ..PYTHON
};
const SQL: Lang = Lang {
    line: &["--"],
    block: Some(("/*", "*/")),
    quotes: "'\"",
    words: "add all alter and as asc begin between by case check commit constraint create cross \
            default delete desc distinct drop else end exists foreign from full group having if in \
            index inner insert into is join key left like limit not null offset on or order outer \
            primary references returning right rollback select set table then union unique update \
            values view when where with",
};
const JSON: Lang = Lang {
    words: "true false null",
    ..C_LIKE
};
const CSS: Lang = Lang {
    line: &[],
    words: "",
    ..C_LIKE
};
const MARKUP: Lang = Lang {
    line: &[],
    block: Some(("<!--", "-->")),
    quotes: "\"",
    words: "",
};
const TLA: Lang = Lang {
    line: &["\\*"],
    block: Some(("(*", "*)")),
    quotes: "\"",
    words: "ASSUME BOOLEAN CASE CHOOSE CONSTANT CONSTANTS DOMAIN ELSE ENABLED EXCEPT EXTENDS FALSE \
            IF IN INSTANCE LET LOCAL MODULE OTHER SF_ STRING SUBSET THEN THEOREM TRUE UNCHANGED \
            UNION VARIABLE VARIABLES WF_ WITH",
};

fn lang(name: &str) -> Option<&'static Lang> {
    Some(match name {
        "rust" | "rs" => &RUST,
        "python" | "py" | "ruby" | "rb" | "elixir" | "ex" => &PYTHON,
        "sh" | "bash" | "zsh" | "fish" | "shell" | "console" | "dockerfile" | "make"
        | "makefile" => &SHELL,
        "toml" | "yaml" | "yml" | "ini" | "conf" | "nix" => &CONFIG,
        "json" | "jsonc" | "json5" => &JSON,
        "sql" => &SQL,
        "css" | "scss" => &CSS,
        "html" | "xml" | "svg" => &MARKUP,
        "tla" | "tla+" => &TLA,
        "js" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" | "c" | "h" | "cpp" | "c++"
        | "cc" | "cs" | "csharp" | "java" | "kotlin" | "kt" | "go" | "swift" | "scala" | "dart"
        | "php" | "zig" => &C_LIKE,
        _ => return None,
    })
}

/// `text` line by line, each cut into pieces of one tone. A language nobody knows here is plain.
pub(super) fn tones(name: &str, text: &str) -> Vec<Vec<(String, Tone)>> {
    let name = name.to_ascii_lowercase();
    if matches!(name.as_str(), "diff" | "patch") {
        return text
            .split('\n')
            .map(|l| {
                let tone = match l.as_bytes().first() {
                    Some(b'+') => Tone::Keyword,
                    Some(b'-' | b'@') => Tone::Quiet,
                    _ => Tone::Plain,
                };
                vec![(l.to_owned(), tone)]
            })
            .collect();
    }
    let Some(lang) = lang(&name) else {
        return text
            .split('\n')
            .map(|l| vec![(l.to_owned(), Tone::Plain)])
            .collect();
    };
    let mut out: Vec<Vec<(String, Tone)>> = vec![Vec::new()];
    let mut put = |piece: &str, tone: Tone| {
        for (i, part) in piece.split('\n').enumerate() {
            if i > 0 {
                out.push(Vec::new());
            }
            let Some(line) = out.last_mut().filter(|_| !part.is_empty()) else {
                continue;
            };
            match line.last_mut() {
                Some((last, t)) if *t == tone => last.push_str(part),
                _ => line.push((part.to_owned(), tone)),
            }
        }
    };
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut rest = text;
    // `#` and `--` begin a comment at the start of a word only: `$#`, `a#b`
    let mut before = ' ';
    while let Some(ch) = rest.chars().next() {
        let (len, tone) = if let Some((open, close)) = lang.block
            && let Some(body) = rest.strip_prefix(open)
        {
            let end = body.find(close).map_or(body.len(), |i| i + close.len());
            (open.len() + end, Tone::Quiet)
        } else if lang.line.iter().any(|c| rest.starts_with(c))
            && (ch != '#' || before.is_whitespace())
            // a URL is no comment
            && !(ch == '/' && before == ':')
        {
            (rest.find('\n').unwrap_or(rest.len()), Tone::Quiet)
        } else if lang.quotes.contains(ch) {
            (string(rest, ch), Tone::Plain)
        } else if is_word(ch) {
            let len = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
            let word = &rest[..len];
            let known = lang
                .words
                .split_ascii_whitespace()
                .any(|w| w == word || (std::ptr::eq(lang, &SQL) && w.eq_ignore_ascii_case(word)));
            (len, if known { Tone::Keyword } else { Tone::Plain })
        } else {
            (ch.len_utf8(), Tone::Plain)
        };
        let (piece, tail) = rest.split_at(len);
        put(piece, tone);
        before = piece.chars().next_back().unwrap_or(' ');
        rest = tail;
    }
    out
}

/// How long the string that opens `text` is. One that never closes ends with its line, unless
/// it is a template.
fn string(text: &str, quote: char) -> usize {
    let mut escaped = false;
    for (i, c) in text.char_indices().skip(1) {
        match c {
            '\n' if quote != '`' => return i,
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            c if c == quote => return i + c.len_utf8(),
            _ => {}
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(lang: &str, text: &str) -> Vec<(String, Tone)> {
        tones(lang, text).remove(0)
    }

    #[test]
    fn comments_step_back_and_keywords_stand_out() {
        assert_eq!(
            line("rust", "let a = \"// if\"; // fn"),
            [
                ("let".to_owned(), Tone::Keyword),
                (" a = \"// if\"; ".to_owned(), Tone::Plain),
                ("// fn".to_owned(), Tone::Quiet),
            ]
        );
        assert_eq!(line("sh", "echo $# a#b # c")[1].0, "# c");
        assert_eq!(line("sql", "select 1")[0].1, Tone::Keyword);
        assert_eq!(line("brainfuck", "if // x").len(), 1);
    }

    #[test]
    fn nothing_written_is_lost() {
        for lang in ["rust", "py", "sql", "js", "tla", "diff", "html", "none"] {
            let text = "a 'b\n/* c\n d */ `e\nf` \"g\\\" h\n\n<!-- i -- (* j\n# k é한";
            let back: Vec<String> = tones(lang, text)
                .iter()
                .map(|l| l.iter().map(|p| p.0.as_str()).collect())
                .collect();
            assert_eq!(back.join("\n"), text, "{lang}");
        }
    }
}
