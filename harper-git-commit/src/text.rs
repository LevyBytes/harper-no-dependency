use std::ops::Range;

use harper_scanner::Scanner;

/// Find the prose in a Git commit message.
///
/// The type of a [conventional commit](https://www.conventionalcommits.org), trailers such as
/// `Fixes: #12` at the end, comments, and everything after the scissors are left out.
pub fn text(source: &[char]) -> Vec<Range<usize>> {
    let mut scanner = Scanner::new(source);
    let mut lines = Vec::new();
    while !scanner.is_done() {
        let start = scanner.at();
        scanner.eat_line();
        let line = scanner.since(start);
        if line.first() != Some(&'#') {
            lines.push(scanner.range(start));
        } else if is_scissors(line) {
            break;
        }
        scanner.skip(1);
    }

    let footers = start_of_footers(source, &lines);
    let mut found = Vec::new();
    let mut is_in_trailer = false;
    for (number, range) in lines.into_iter().enumerate() {
        let line = &source[range.clone()];
        // A trailer goes on in the next line if that one is indented.
        is_in_trailer = is_in_trailer && is_indented(line)
            || number > 0 && is_trailer(line) && (number >= footers || names_a_person(line));
        if !is_in_trailer && !range.is_empty() {
            let prefix = if number == 0 { prefix(line) } else { 0 };
            found.push(range.start + prefix..range.end);
        }
    }

    found
}

/// The number of the line from which on there are only footers. Before them, a line such as
/// `Note: it is slow` is prose.
fn start_of_footers(source: &[char], lines: &[Range<usize>]) -> usize {
    let mut start = lines.len();
    // Whether the line after this one belongs to the footer before it.
    let mut is_continued = false;
    for (number, range) in lines.iter().enumerate().rev() {
        let line = &source[range.clone()];
        if is_footer(line) {
            start = number;
            is_continued = false;
        } else if line.iter().all(|c| c.is_whitespace() || *c == '-') {
            // GitHub writes a line of hyphens between footers.
            if is_continued {
                break;
            }
        } else if is_indented(line) {
            is_continued = true;
        } else {
            break;
        }
    }
    start
}

fn is_indented(line: &[char]) -> bool {
    matches!(line.first(), Some(' ' | '\t'))
}

/// Whether it is the line that Git writes before the changes, such as `# ---- >8 ----`.
fn is_scissors(line: &[char]) -> bool {
    line.windows(4).any(|part| part == [' ', '>', '8', ' '])
        && line[1..]
            .iter()
            .all(|c| matches!(c, ' ' | '-' | '>' | '8' | '\r'))
}

fn is_trailer(line: &[char]) -> bool {
    let name = name_length(line);
    name > 0 && line[name..].starts_with(&[':', ' ']) && !is_breaking_change(line)
}

/// Whether it is a trailer, or something like it that has prose, such as `Closes #12` or
/// `BREAKING CHANGE: the format is another one`.
fn is_footer(line: &[char]) -> bool {
    let name = name_length(line);
    is_trailer(line)
        || is_breaking_change(line)
        || name > 0 && line[name..].starts_with(&[' ', '#'])
}

/// Whether a trailer is one such as `Reviewed-by: No One <no.one@example.com>`, which has no prose
/// wherever it is.
fn names_a_person(line: &[char]) -> bool {
    let name = &line[..name_length(line)];
    let last = line.iter().rev().find(|c| !c.is_whitespace());
    let has_address = line.contains(&'@') && last == Some(&'>');
    let ending = name.iter().rev().take(3).map(char::to_ascii_lowercase);
    has_address || ending.eq("yb-".chars())
}

fn is_breaking_change(line: &[char]) -> bool {
    let scanner = Scanner::new(line);
    scanner.is_at("BREAKING CHANGE") || scanner.is_at("BREAKING-CHANGE")
}

/// How many characters the name of a trailer has at the start of a line.
fn name_length(line: &[char]) -> usize {
    line.iter().take_while(|c| is_in_type(**c)).count()
}

/// How many characters are before the description, such as those of `feat(parser)!: `.
fn prefix(line: &[char]) -> usize {
    let mut scanner = Scanner::new(line);
    scanner.eat_while(char::is_whitespace);
    for word in ["fixup! ", "squash! ", "amend! "] {
        scanner.eat(word);
    }

    let without_type = scanner.at();
    let has_type = scanner.eat_while(is_in_type) > 0
        && (!scanner.eat("(")
            || scanner.eat_while(|c| !matches!(c, '(' | ')')) > 0 && scanner.eat(")"));
    scanner.eat("!");
    if !has_type || !scanner.eat(":") || scanner.is_at("//") {
        return without_type;
    }
    scanner.eat_while(|c| matches!(c, ' ' | '\t'));
    scanner.at()
}

fn is_in_type(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

#[cfg(test)]
mod tests {
    use super::text;

    fn lines(source: &str) -> Vec<String> {
        let source: Vec<char> = source.chars().collect();
        let ranges = text(&source).into_iter();
        ranges.map(|range| source[range].iter().collect()).collect()
    }

    #[test]
    fn leaves_out_the_type() {
        for prefix in [
            "",
            "fix: ",
            "fix:",
            "feat(a b/c)!: ",
            "fixup! ",
            "squash! fix: ",
            "x86_64-boot: ",
        ] {
            assert_eq!(
                lines(&format!("{prefix}add tests")),
                ["add tests"],
                "{prefix}"
            );
        }
        for subject in [
            "fix it: add",
            "fix (a): b",
            "fix(): a",
            "http://a.b is down",
            ": a",
        ] {
            assert_eq!(lines(subject), [subject]);
        }
    }

    #[test]
    fn leaves_out_comments_and_trailers() {
        assert_eq!(
            lines(
                "Add tests\n\nThey pass.\n# no\n #1 is fixed.\nBREAKING CHANGE: all of it\n\
                 Reviewed-by: No One\n  no\nCloses #1.\n"
            ),
            [
                "Add tests",
                "They pass.",
                " #1 is fixed.",
                "BREAKING CHANGE: all of it",
                "Closes #1."
            ]
        );
    }

    #[test]
    fn only_the_end_has_trailers() {
        let signed = "Signed-off-by: No One <no.one@example.com>";
        let prose = "Note: this is prose";
        for (body, wanted) in [
            (format!("{prose}\nmore"), vec![prose, "more"]),
            (
                format!("{prose}\n\nmore\n\nNote: no\n"),
                vec![prose, "more"],
            ),
            (
                format!("{prose}\n\nmore\n{signed}\nFixes: #1\n# b"),
                vec![prose, "more"],
            ),
            (format!("Fixes: #1\n goes on\n\n{signed}\n\n"), vec![]),
            (
                format!("{signed}\n[one: two]\n{signed}"),
                vec!["[one: two]"],
            ),
            (format!("{prose}\n\n    code"), vec![prose, "    code"]),
            ("Fixes: #1\nCloses #2\nLink: x".into(), vec!["Closes #2"]),
            (
                format!("Link: x\n\n---------\n\n{signed}"),
                vec!["---------"],
            ),
        ] {
            let wanted = [vec!["Add tests"], wanted].concat();
            assert_eq!(lines(&format!("Add tests\n\n{body}")), wanted, "{body}");
        }
    }

    #[test]
    fn ends_at_the_scissors() {
        assert_eq!(lines("# a\nb\n# ---- >8 ----\n+no"), ["b"]);
        assert_eq!(lines("#\n# 5 >8 x\nfix: b"), ["b"]);
    }
}
