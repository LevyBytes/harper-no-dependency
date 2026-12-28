use std::ops::Range;

use harper_scanner::Scanner;

/// Find the prose in a Git commit message.
///
/// The type of a [conventional commit](https://www.conventionalcommits.org), trailers such as
/// `Fixes: #12`, comments, and everything after the scissors are left out.
pub fn text(source: &[char]) -> Vec<Range<usize>> {
    let mut scanner = Scanner::new(source);
    let mut found = Vec::new();
    let mut is_subject = true;
    let mut is_in_trailer = false;

    while !scanner.is_done() {
        let start = scanner.at();
        scanner.eat_line();
        let line = scanner.since(start);
        let end = scanner.at();
        scanner.skip(1);

        if line.first() == Some(&'#') {
            if is_scissors(line) {
                break;
            }
            continue;
        }
        // A trailer goes on in the next line if that one is indented.
        is_in_trailer = is_in_trailer && line.first().is_some_and(|c| matches!(c, ' ' | '\t'))
            || !is_subject && is_trailer(line);
        if !is_in_trailer && start < end {
            let prefix = if is_subject { prefix(line) } else { 0 };
            found.push(start + prefix..end);
        }
        is_subject = false;
    }

    found
}

/// Whether it is the line that Git writes before the changes, such as `# ---- >8 ----`.
fn is_scissors(line: &[char]) -> bool {
    line.windows(4).any(|part| part == [' ', '>', '8', ' '])
        && line[1..]
            .iter()
            .all(|c| matches!(c, ' ' | '-' | '>' | '8' | '\r'))
}

fn is_trailer(line: &[char]) -> bool {
    let name = line.iter().take_while(|c| is_in_type(**c)).count();
    name > 0
        && line[name..].starts_with(&[':', ' '])
        && !line.starts_with(&"BREAKING-CHANGE".chars().collect::<Vec<_>>())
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
    fn ends_at_the_scissors() {
        assert_eq!(lines("# a\nb\n# ---- >8 ----\n+no"), ["b"]);
        assert_eq!(lines("#\n# 5 >8 x\nfix: b"), ["b"]);
    }
}
