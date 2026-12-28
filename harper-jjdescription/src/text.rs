use std::ops::Range;

use harper_scanner::Scanner;

/// Find the lines of a description for Jujutsu that are not comments.
///
/// Those start with `JJ:`. After `JJ: ignore-rest`, there are only comments.
pub fn text(source: &[char]) -> Vec<Range<usize>> {
    let mut scanner = Scanner::new(source);
    let mut found = Vec::new();

    while !scanner.is_done() {
        let start = scanner.at();
        let is_comment = scanner.eat("JJ:");
        if is_comment && scanner.eat(" ignore-rest") {
            break;
        }
        scanner.eat_line();
        if !is_comment && scanner.at() > start {
            found.push(scanner.range(start));
        }
        scanner.skip(1);
    }

    found
}

#[cfg(test)]
mod tests {
    use super::text;

    #[test]
    fn leaves_out_comments() {
        let source: Vec<char> = "one\n\ntwo\nJJ: no\nJJ:no\n JJ: three\nJJ: ignore-rest\nno"
            .chars()
            .collect();
        let lines: Vec<String> = text(&source)
            .into_iter()
            .map(|range| source[range].iter().collect())
            .collect();
        assert_eq!(lines, ["one", "two", " JJ: three"]);
    }
}
