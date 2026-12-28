use std::ops::Range;

use harper_scanner::Scanner;

/// Find the prose in an AsciiDoc document, line by line.
///
/// Comments are a part of it. Listings, macros and attribute lists are left out.
pub fn text(source: &[char]) -> Vec<Range<usize>> {
    let mut reader = Reader {
        scanner: Scanner::new(source),
        found: Vec::new(),
        block: Block::Prose,
    };
    while !reader.scanner.is_done() {
        reader.line();
    }
    reader.found
}

struct Reader<'a> {
    scanner: Scanner<'a>,
    found: Vec<Range<usize>>,
    block: Block,
}

/// What the lines belong to.
#[derive(Clone, PartialEq)]
enum Block {
    Prose,
    /// The lines up to this one are no prose.
    Verbatim(Vec<char>),
    /// The lines up to this one are a comment.
    Comment(Vec<char>),
    /// Cells up to this line.
    Table(Vec<char>),
}

impl Reader<'_> {
    fn line(&mut self) {
        let start = self.scanner.at();
        self.scanner.eat_line();
        let end = start + trimmed(self.scanner.since(start)).len();
        let line = &self.scanner.source()[start..end];
        self.scanner.skip(1);

        match &self.block {
            Block::Verbatim(last) | Block::Comment(last) | Block::Table(last) if *last == line => {
                self.block = Block::Prose;
            }
            Block::Verbatim(_) => {}
            Block::Comment(_) => self.add(start, end),
            Block::Table(_) => self.cells(start, end),
            Block::Prose => match block(line) {
                Some(block) => self.block = block,
                None => self.prose(start, end),
            },
        }
    }

    /// Add a text without the whitespace around it.
    fn add(&mut self, start: usize, end: usize) {
        let text = trimmed(&self.scanner.source()[start..end]);
        let spaces = text.iter().take_while(|c| c.is_whitespace()).count();
        if spaces < text.len() {
            self.found.push(start + spaces..start + text.len());
        }
    }

    /// Read a line of a table, such as `|one |two`.
    fn cells(&mut self, start: usize, end: usize) {
        let mut cell = start;
        for at in start..end {
            let source = self.scanner.source();
            if source[at] != '|' || at > start && source[at - 1] == '\\' {
                continue;
            }
            // The format of the next cell can be before the bar, such as in `2+^a|`.
            let format = source[cell..at]
                .iter()
                .rev()
                .take_while(|c| !c.is_whitespace())
                .count();
            let is_format = source[at - format..at]
                .iter()
                .all(|c| c.is_ascii_digit() || ".+*<>^adehlmsv".contains(*c));
            self.add(cell, if is_format { at - format } else { at });
            cell = at + 1;
        }
        self.add(cell, end);
    }

    /// Read a line outside of tables and listings.
    fn prose(&mut self, start: usize, end: usize) {
        let line = &self.scanner.source()[start..end];
        let mut scanner = Scanner::new(line);

        if scanner.eat("//") {
            return self.add(start + 2, end);
        }
        // An attribute such as `:name: value`.
        if scanner.eat(":")
            && scanner.eat_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '!')) > 0
            && scanner.eat(":")
        {
            return self.add(start + scanner.at(), end);
        }
        // The title of a block.
        if matches!(line, ['.', c, ..] if !c.is_whitespace() && *c != '.') {
            return self.add(start + 1, end);
        }
        if is_without_prose(line) {
            return;
        }

        let text = start + marker(line);
        // A term and its description.
        let line = &self.scanner.source()[text..end];
        let term = line.windows(2).position(|part| part == [':', ':']);
        match term.filter(|at| *at > 0 && line[at + 2..].first().is_none_or(|c| c.is_whitespace()))
        {
            Some(at) => {
                self.add(text, text + at);
                self.add(text + at + 2, end);
            }
            None => self.add(text, end),
        }
    }
}

fn trimmed(line: &[char]) -> &[char] {
    let spaces = line.iter().rev().take_while(|c| c.is_whitespace()).count();
    &line[..line.len() - spaces]
}

/// The block that a line starts.
fn block(line: &[char]) -> Option<Block> {
    let first = *line.first()?;
    if matches!(line, ['|' | '!' | ',' | ':', '=', '=', '=']) {
        return Some(Block::Table(line.to_vec()));
    }
    if line.starts_with(&['`', '`', '`']) {
        return Some(Block::Verbatim(vec!['`'; 3]));
    }
    if line.len() < 4 || line.iter().any(|c| *c != first) {
        return None;
    }
    match first {
        '-' | '.' | '+' => Some(Block::Verbatim(line.to_vec())),
        '/' => Some(Block::Comment(line.to_vec())),
        _ => None,
    }
}

/// Whether a line is a delimiter, a break, a list of attributes or a macro.
fn is_without_prose(line: &[char]) -> bool {
    let Some(first) = line.first() else {
        return true;
    };
    let is_delimiter = "=_*-+'<".contains(*first) && line.iter().all(|c| c == first);
    let is_attributes = *first == '[' && line.last() == Some(&']');

    // Such as `image::file.png[]`.
    let mut scanner = Scanner::new(line);
    let is_macro = scanner.eat_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) > 0
        && scanner.eat("::")
        && scanner.eat_while(|c| c != '[' && !c.is_whitespace()) < line.len()
        && scanner.peek() == Some('[')
        && line.last() == Some(&']');
    is_delimiter || is_attributes || is_macro
}

/// How many characters are before the text, such as those of `* [x] ` or `NOTE: `.
fn marker(line: &[char]) -> usize {
    let mut scanner = Scanner::new(line);
    for name in ["NOTE: ", "TIP: ", "IMPORTANT: ", "CAUTION: ", "WARNING: "] {
        if scanner.eat(name) {
            return scanner.at();
        }
    }

    scanner.eat_while(char::is_whitespace);
    let start = scanner.at();
    let first = scanner.peek().unwrap_or(' ');
    let found = match first {
        '=' | '*' | '-' | '.' => scanner.eat_while(|c| c == first) > 0,
        '0'..='9' => scanner.eat_while(|c| c.is_ascii_digit()) > 0 && scanner.eat("."),
        '<' => {
            scanner.skip(1);
            scanner.eat_while(|c| c.is_ascii_digit() || c == '.') > 0 && scanner.eat(">")
        }
        _ => false,
    };
    if !found || scanner.peek() != Some(' ') {
        return start;
    }
    for task in [" [ ] ", " [x] ", " [*] "] {
        if scanner.eat(task) {
            break;
        }
    }
    scanner.at()
}

#[cfg(test)]
mod tests {
    use super::text;

    fn parts(source: &str) -> Vec<String> {
        let source: Vec<char> = source.chars().collect();
        let ranges = text(&source).into_iter();
        ranges.map(|range| source[range].iter().collect()).collect()
    }

    #[test]
    fn leaves_out_markers() {
        assert_eq!(
            parts("= one\n\n== two\n. three\n** [x] four\n12. five\n<1> six\n- seven"),
            ["one", "two", "three", "four", "five", "six", "seven"]
        );
        assert_eq!(
            parts(".One\nNOTE: two\n:name: three\nfour:: five\n  six"),
            ["One", "two", "three", "four", "five", "six"]
        );
        assert_eq!(
            parts("*one* two\n-3 is\nstd::four"),
            ["*one* two", "-3 is", "std::four"]
        );
    }

    #[test]
    fn leaves_out_code() {
        assert_eq!(
            parts(
                "[source,rust]\n----\nno\n----\none\n....\nno\n----\n....\n====\ntwo\n====\n\
                 ```c\nno\n```\nimage::a.png[no]\nifdef::x[]\n'''\nthree\n"
            ),
            ["one", "two", "three"]
        );
    }

    #[test]
    fn reads_comments_and_tables() {
        assert_eq!(
            parts("// one\n////\ntwo\n\n----\n////\nthree"),
            ["one", "two", "----", "three"]
        );
        assert_eq!(
            parts("|===\n|one |two a \\| b\n2+^|three\na|four\n\nfive|\n|===\nsix"),
            ["one", "two a \\| b", "three", "four", "five", "six"]
        );
    }
}
