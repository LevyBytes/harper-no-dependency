use std::ops::Range;

use harper_scanner::Scanner;

/// How deeply curly brackets may be nested. What is deeper is left out.
const MAX_DEPTH: usize = 64;

/// Find the comments, and the text that is shown to the player, in a story written in
/// [Ink](https://github.com/inkle/ink/blob/master/Documentation/WritingWithInk.md).
pub fn text(source: &[char]) -> Vec<Range<usize>> {
    let mut reader = Reader {
        scanner: Scanner::new(source),
        found: Vec::new(),
        depth: 0,
    };
    while !reader.scanner.is_done() {
        reader.line(false);
        reader.scanner.skip(1);
    }
    reader.found
}

struct Reader<'a> {
    scanner: Scanner<'a>,
    found: Vec<Range<usize>>,
    depth: usize,
}

/// What is in curly brackets.
#[derive(Clone, Copy, PartialEq)]
enum Braces {
    /// A value, such as in `{health}`.
    Value,
    /// Texts with bars between them, such as in `{one|two}`.
    Alternatives,
    /// A text after a condition, such as in `{health > 3: one|two}`.
    Condition,
    /// Lines of their own, with a condition or a number of texts.
    Lines { has_texts: bool },
}

impl Reader<'_> {
    fn spaces(&mut self) {
        self.scanner.eat_while(|c| c.is_whitespace() && c != '\n');
    }

    /// Read a line, up to its line break. In curly brackets, it also ends with them.
    fn line(&mut self, is_in_braces: bool) {
        self.spaces();
        while self.comment() {
            self.spaces();
        }

        let is_statement = [
            "VAR ",
            "CONST ",
            "LIST ",
            "EXTERNAL ",
            "INCLUDE ",
            "TODO:",
            "~",
            "=",
        ]
        .iter()
        .any(|word| self.scanner.is_at(word));
        if is_statement {
            return self.code();
        }

        // The marks of choices and gathers.
        let start = self.scanner.at();
        while matches!(self.scanner.peek(), Some('*' | '+' | '-')) && !self.scanner.is_at("->") {
            self.scanner.skip(1);
            self.spaces();
        }
        if self.scanner.at() > start && self.scanner.peek() == Some('(') {
            self.scanner.eat_while(|c| !matches!(c, ')' | '\n'));
            self.scanner.eat(")");
        }
        self.content(is_in_braces);
    }

    fn comment(&mut self) -> bool {
        let start = self.scanner.at();
        if self.scanner.eat("//") {
            self.scanner.eat_line();
        } else if self.scanner.eat("/*") {
            self.scanner.eat_past("*/");
        } else {
            return false;
        }
        self.found.push(self.scanner.range(start));
        true
    }

    /// Read a string in code. It can be shown to the player later.
    fn string(&mut self) {
        self.scanner.skip(1);
        let start = self.scanner.at();
        skip_string(&mut self.scanner);
        if self.scanner.at() > start {
            self.found.push(self.scanner.range(start));
        }
        self.scanner.eat("\"");
    }

    /// Go to the end of a line of code.
    fn code(&mut self) {
        while let Some(c) = self.scanner.peek().filter(|c| *c != '\n') {
            if c == '"' {
                self.string();
            } else if !self.comment() {
                self.scanner.skip(1);
            }
        }
    }

    /// Read text up to the end of the line. In curly brackets, it also ends with them, or before
    /// a bar.
    fn content(&mut self, is_in_braces: bool) {
        while let Some(c) = self.scanner.peek() {
            match c {
                '\n' => return,
                '|' | '}' if is_in_braces => return,
                '{' => self.braces(),
                '/' if self.comment() => {}
                '-' if self.scanner.eat("->") => self.target(),
                '<' if self.scanner.eat("<-") => self.target(),
                '<' if self.scanner.eat("<>") => {}
                '[' | ']' | '#' | '|' | '}' => self.scanner.skip(1),
                _ => self.words(),
            }
        }
    }

    /// Read text without anything special in it.
    fn words(&mut self) {
        let start = self.scanner.at();
        while let Some(c) = self.scanner.peek() {
            let is_special = "\n{}[]|#".contains(c)
                || ["//", "/*", "->", "<-", "<>"]
                    .iter()
                    .any(|mark| self.scanner.is_at(mark));
            if is_special && self.scanner.at() > start {
                break;
            }
            self.scanner.skip(if c == '\\' { 2 } else { 1 });
        }
        if self.scanner.since(start).iter().any(|c| !c.is_whitespace()) {
            self.found.push(self.scanner.range(start));
        }
    }

    /// Go past the name of the place where the story goes on.
    fn target(&mut self) {
        self.spaces();
        self.scanner
            .eat_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.'));
        if self.scanner.peek() == Some('(') {
            self.scanner.eat_while(|c| !matches!(c, ')' | '\n'));
            self.scanner.eat(")");
        }
    }

    fn braces(&mut self) {
        let kind = self.kind_of_braces();
        self.scanner.skip(1);
        if kind == Braces::Value || self.depth == MAX_DEPTH {
            self.value();
            self.scanner.eat("}");
            return;
        }

        self.depth += 1;
        match kind {
            Braces::Value => {}
            Braces::Alternatives => {
                self.scanner
                    .eat_while(|c| matches!(c, '&' | '!' | '~' | '$'));
                self.alternatives();
            }
            Braces::Condition => {
                self.value();
                self.scanner.eat(":");
                self.alternatives();
            }
            Braces::Lines { has_texts } => self.lines(has_texts),
        }
        self.scanner.eat("}");
        self.depth -= 1;
    }

    /// Read texts with bars between them.
    fn alternatives(&mut self) {
        loop {
            self.content(true);
            match self.scanner.peek() {
                Some('|' | '\n') => self.scanner.skip(1),
                _ => return,
            }
        }
    }

    /// Read lines such as `- health > 3: text`.
    fn lines(&mut self, has_texts: bool) {
        // The condition or the kind of the block.
        self.spaces();
        if self.scanner.peek() != Some('\n') {
            self.value();
            self.scanner.eat(":");
        }
        while !matches!(self.scanner.peek(), None | Some('}')) {
            if self.scanner.peek() == Some('\n') {
                self.scanner.skip(1);
            }
            self.spaces();
            let has_condition =
                !has_texts && self.scanner.peek() == Some('-') && !self.scanner.is_at("->");
            if has_condition {
                self.scanner.skip(1);
                self.value();
                self.scanner.eat(":");
            }
            self.line(true);
            if self.scanner.peek() == Some('|') {
                self.scanner.skip(1);
            }
        }
    }

    /// Go past a value or a condition, up to a colon, a line break or the end of the brackets.
    fn value(&mut self) {
        let mut brackets = 0;
        while let Some(c) = self.scanner.peek() {
            match c {
                '"' => {
                    self.string();
                    continue;
                }
                '{' => brackets += 1,
                '}' if brackets > 0 => brackets -= 1,
                '}' | ':' | '\n' if brackets == 0 => return,
                '\n' => return,
                _ => {}
            }
            self.scanner.skip(1);
        }
    }

    /// Look at what is in the curly brackets here.
    fn kind_of_braces(&self) -> Braces {
        let mut scanner = self.scanner.clone();
        scanner.skip(1);
        if matches!(scanner.peek(), Some('&' | '!' | '~' | '$'))
            && scanner.peek_after(1) != Some('=')
        {
            // `!` can also be the start of a value.
            let has_bar = scanner
                .rest()
                .iter()
                .take_while(|c| !"}\n".contains(**c))
                .any(|c| *c == '|');
            if has_bar {
                return Braces::Alternatives;
            }
        }

        let start = scanner.at();
        let mut brackets = 0;
        let mut colon = None;
        while let Some(c) = scanner.peek() {
            match c {
                '"' if colon.is_none() => {
                    scanner.skip(1);
                    skip_string(&mut scanner);
                }
                '\n' if brackets == 0 => {
                    let kind: String = scanner.since(start).iter().collect();
                    let has_texts = ["stopping", "cycle", "shuffle", "once"]
                        .iter()
                        .any(|word| kind.trim_start().starts_with(word));
                    return Braces::Lines { has_texts };
                }
                '\n' => break,
                '{' => brackets += 1,
                '}' if brackets == 0 => break,
                '}' => brackets -= 1,
                ':' if brackets == 0 && colon.is_none() => colon = Some(scanner.at()),
                // `||` means "or" in a condition.
                '|' if brackets == 0 && colon.is_none() => {
                    if scanner.peek_after(1) != Some('|') {
                        return Braces::Alternatives;
                    }
                    scanner.skip(1);
                }
                _ => {}
            }
            scanner.skip(1);
        }
        if colon.is_some() {
            Braces::Condition
        } else {
            Braces::Value
        }
    }
}

/// Go to the quote that ends a string. One with a backslash before it is a part of the text.
fn skip_string(scanner: &mut Scanner) {
    while let Some(c) = scanner.peek().filter(|c| !matches!(c, '"' | '\n')) {
        scanner.skip(1);
        if c == '\\' && scanner.peek() != Some('\n') {
            scanner.skip(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::text;

    fn parts(source: &str) -> Vec<String> {
        let source: Vec<char> = source.chars().collect();
        let ranges = text(&source).into_iter();
        ranges
            .map(|range| {
                let part: String = source[range].iter().collect();
                part.trim().to_owned()
            })
            .collect()
    }

    #[test]
    fn finds_the_text_of_the_story() {
        assert_eq!(
            parts("=== knot(x) ===\nOne <> two -> knot.stitch\n= stitch\n<- thread\n-> END"),
            ["One", "two"]
        );
        assert_eq!(
            parts(
                "* one [two] three -> knot\n + + (label) {x} four\n- - five # six\n~ x = \"seven\""
            ),
            ["one", "two", "three", "four", "five", "six", "seven"]
        );
        assert_eq!(
            parts("VAR x = 5 // one\nTODO: no\nINCLUDE no.ink"),
            ["// one"]
        );
    }

    #[test]
    fn a_backslash_takes_the_meaning_from_a_quote() {
        assert_eq!(
            parts("~ x = \"say \\\"one\\\"\" + y\ntwo \\\"three"),
            ["say \\\"one\\\"", "two \\\"three"]
        );
        assert_eq!(parts("{x == \"\\\"|\": one}"), ["\\\"|", "one"]);
        assert_eq!(parts("~ x = \"one\\\ntwo"), ["one\\", "two"]);
    }

    #[test]
    fn finds_the_text_in_curly_brackets() {
        assert_eq!(
            parts("One {x > 2} two {x || y: three|four {z}five} {&six|seven||eight} {!x}"),
            [
                "One", "two", "three", "four", "five", "six", "seven", "eight"
            ]
        );
        assert_eq!(
            parts(
                "{ x > 2:\n  one -> no\n- else:\n  two\n}\n{\n- x == 1: three\n  four\n- y:\n}\n\
                 { shuffle:\n - five: six\n - {no: seven|eight}\n}\nnine"
            ),
            [
                "one",
                "two",
                "three",
                "four",
                "five: six",
                "seven",
                "eight",
                "nine"
            ]
        );
    }

    #[test]
    fn reads_what_is_not_valid() {
        assert_eq!(parts("one {two\n} three"), ["one", "three"]);
        assert_eq!(parts("one } two | three ]"), ["one", "two", "three"]);
        for part in [
            "{", "{a:", "{a|", "{\n", "{\n-", "*", "/*", "{\"", "\\", "->",
        ] {
            let source: Vec<char> = part.chars().cycle().take(20_000).collect();
            text(&source);
        }
    }
}
