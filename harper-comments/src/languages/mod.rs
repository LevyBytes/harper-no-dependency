//! Finds the comments and the names in the source code of programming languages.
//!
//! Only what can hide or start a comment is read: strings, regular expressions and the like. Code
//! that is not valid, or is being written, is read the same way.

mod javascript;
mod literals;
mod tables;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;

use harper_scanner::Scanner;
pub use tables::language;

/// How deeply strings with code in them may be nested. What is deeper is text.
const MAX_DEPTH: usize = 64;

/// The places of comments and names, in the order of the source code.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub comments: Vec<Range<usize>>,
    pub names: Vec<Range<usize>>,
}

/// What comments, strings and names look like in a programming language.
pub struct Language {
    /// What starts a comment that goes up to the end of the line.
    line_comments: &'static [&'static str],
    /// What is around other comments, and whether they can be in each other.
    block_comments: &'static [(&'static str, &'static str, bool)],
    /// The longer ones have to come first.
    strings: &'static [Quote],
    /// The characters that can be in a name besides letters, digits and underscores.
    name_marks: &'static str,
    /// The words that are no names, in alphabetical order. Without them, names are not looked for.
    keywords: Option<&'static [&'static str]>,
    /// Reads what is special in the language, if it comes next.
    special: fn(&mut Reader, char) -> bool,
}

/// Something in quotes.
#[derive(Clone, Copy)]
struct Quote {
    open: &'static str,
    close: &'static str,
    /// The character that takes the meaning from the next one.
    escape: Option<char>,
    /// Whether the closing quote is written twice to have it in the text.
    is_doubled: bool,
    /// Whether line breaks can be in it.
    has_lines: bool,
    /// What is around code in the text.
    code: Option<(&'static str, char)>,
}

/// A text that starts in the next line, and ends with a line that has only this word.
struct HereDocument {
    end: Vec<char>,
    /// Whether whitespace can be before the word at the end.
    is_indented: bool,
    /// Whether code can come after the word at the end.
    has_code_after: bool,
}

/// What is in a pair of brackets, where that matters for the text in it or after it.
#[derive(Clone, Copy, PartialEq)]
enum Inside {
    Value,
    /// A block, or something such as `(a)` in `if (a) b`: a statement can come after it.
    Statement,
    /// Numbers, such as in `$((1 << 2))`.
    Arithmetic,
}

struct Reader<'a> {
    scanner: Scanner<'a>,
    language: &'static Language,
    found: Found,
    depth: usize,
    /// Whether a value is before the cursor, so that a slash is a division.
    is_after_value: bool,
    /// The brackets that are open, in the languages that need them. The question mark of `a ? b : c`
    /// is one until its colon.
    open: Vec<(char, Inside)>,
    /// Whether the last colon was after a label such as `case a:`.
    is_after_label: bool,
    here_documents: VecDeque<HereDocument>,
    /// Quotes that do not end, and the place up to which that is known.
    unclosed: Vec<(&'static str, usize)>,
    /// Places that look like an element of JSX, but are none.
    not_elements: BTreeSet<usize>,
    /// The last places where the elements of JSX end.
    closing_tags: Option<Vec<(Vec<char>, usize)>>,
}

impl Language {
    pub fn read(&'static self, source: &[char]) -> Found {
        let mut reader = Reader {
            scanner: Scanner::new(source),
            language: self,
            found: Found::default(),
            depth: 0,
            is_after_value: false,
            open: Vec::new(),
            is_after_label: false,
            here_documents: VecDeque::new(),
            unclosed: Vec::new(),
            not_elements: BTreeSet::new(),
            closing_tags: None,
        };
        reader.code(None);
        reader.found
    }
}

impl Reader<'_> {
    /// Read code up to a closing bracket, and past it.
    fn code(&mut self, closing: Option<char>) {
        let opening = match closing {
            Some('}') => '{',
            _ => '(',
        };
        let mut brackets = 0;
        let outer = std::mem::take(&mut self.open);

        while let Some(c) = self.scanner.peek() {
            if (self.language.special)(self, c)
                || self.comment()
                || self.any_string()
                || self.name(c)
                || self.number(c)
            {
                continue;
            }
            if c == '\n' && !self.here_documents.is_empty() {
                self.read_here_documents();
                continue;
            }

            self.scanner.skip(1);
            if closing == Some(c) {
                if brackets == 0 {
                    break;
                }
                brackets -= 1;
            } else if closing.is_some() && c == opening {
                brackets += 1;
            }
            if !c.is_whitespace() {
                self.is_after_value = matches!(c, ')' | ']' | '}') && self.close(c);
            }
        }
        self.open = outer;
    }

    /// Leave the brackets that this one closes. Returns whether a value ends here.
    fn close(&mut self, bracket: char) -> bool {
        let opening = match bracket {
            ')' => '(',
            ']' => '[',
            _ => '{',
        };
        while let Some((open, inside)) = self.open.pop() {
            if open == opening {
                return inside != Inside::Statement;
            }
            // Only a curly bracket closes a block in which others were forgotten.
            if open == '{' {
                self.open.push((open, inside));
                break;
            }
        }
        true
    }

    fn comment(&mut self) -> bool {
        let start = self.scanner.at();
        for (open, close, is_nested) in self.language.block_comments {
            if self.scanner.eat(open) {
                self.block_comment(open, close, *is_nested);
                self.found.comments.push(self.scanner.range(start));
                return true;
            }
        }
        for open in self.language.line_comments {
            if self.scanner.eat(open) {
                self.scanner.eat_line();
                self.found.comments.push(self.scanner.range(start));
                return true;
            }
        }
        false
    }

    /// Go past the end of a comment, after its start.
    fn block_comment(&mut self, open: &str, close: &str, is_nested: bool) {
        let mut depth = 1;
        while depth > 0 && !self.scanner.is_done() {
            if self.scanner.eat(close) {
                depth -= 1;
            } else if is_nested && self.scanner.eat(open) {
                depth += 1;
            } else {
                self.scanner.skip(1);
            }
        }
    }

    fn any_string(&mut self) -> bool {
        let quote = self
            .language
            .strings
            .iter()
            .find(|quote| self.scanner.is_at(quote.open));
        if let Some(quote) = quote {
            self.string(quote);
        }
        quote.is_some()
    }

    /// Read a string with its quotes. Where the end is missing, only go past the start.
    fn string(&mut self, quote: &Quote) {
        self.is_after_value = true;
        let start = self.scanner.at();
        self.scanner.eat(quote.open);
        let text = self.scanner.at();
        if self.is_unclosed(quote.open, start) {
            return;
        }

        let (comments, names) = (self.found.comments.len(), self.found.names.len());
        while let Some(c) = self.scanner.peek() {
            if self.scanner.eat(quote.close) {
                if quote.is_doubled && self.scanner.eat(quote.close) {
                    continue;
                }
                self.is_after_value = true;
                return;
            }
            match quote.code {
                // Two brackets are one in the text.
                Some(("{", _)) if self.scanner.eat("{{") => {}
                Some((open, close)) if self.depth < MAX_DEPTH && self.scanner.eat(open) => {
                    self.depth += 1;
                    self.is_after_value = false;
                    self.code(Some(close));
                    self.depth -= 1;
                }
                _ if quote.escape == Some(c) => self.scanner.skip(2),
                _ if c == '\n' && !quote.has_lines => break,
                _ => self.scanner.skip(1),
            }
        }

        self.set_unclosed(quote.open);
        self.found.comments.truncate(comments);
        self.found.names.truncate(names);
        self.scanner.go_to(text);
    }

    /// Whether a quote at a place is known to have no end.
    fn is_unclosed(&self, open: &str, at: usize) -> bool {
        self.unclosed
            .iter()
            .any(|(quote, end)| *quote == open && at < *end)
    }

    /// Remember that a quote has no end before the cursor.
    fn set_unclosed(&mut self, open: &'static str) {
        self.unclosed.retain(|(quote, _)| *quote != open);
        self.unclosed.push((open, self.scanner.at()));
    }

    fn name(&mut self, first: char) -> bool {
        if !is_in_name(first) || first.is_ascii_digit() {
            // A name can start with some of the marks, such as `$`.
            let is_start =
                matches!(first, '$' | '@' | '.') && self.language.name_marks.contains(first);
            if !is_start {
                return false;
            }
        }

        let start = self.scanner.at();
        let marks = self.language.name_marks;
        self.scanner
            .eat_while(|c| is_in_name(c) || marks.contains(c));
        let name = self.scanner.since(start);
        self.is_after_value = self.add_name(self.scanner.range(start))
            || *name == ['t', 'h', 'i', 's']
            || self.is_member(start);
        true
    }

    /// Whether the word at a place is the name of a member, such as in `a.b`, and not in `...b`.
    fn is_member(&self, start: usize) -> bool {
        let before = &self.scanner.source()[..self.end_of_code(start)];
        before.ends_with(&['.']) && !before.ends_with(&['.', '.'])
    }

    /// The end of the code before a place. Whitespace and comments do not count.
    fn end_of_code(&self, mut end: usize) -> usize {
        let (source, comments) = (self.scanner.source(), &self.found.comments);
        loop {
            let last = source[..end].iter().rposition(|c| !c.is_whitespace());
            end = last.map_or(0, |i| i + 1);
            let count = comments.partition_point(|comment| comment.start < end);
            match comments[..count].last() {
                Some(comment) if comment.end >= end => end = comment.start,
                _ => return end,
            }
        }
    }

    /// Add a name, unless it is a keyword.
    fn add_name(&mut self, range: Range<usize>) -> bool {
        let Some(keywords) = self.language.keywords else {
            return true;
        };
        let name = &self.scanner.source()[range.clone()];
        let is_name = keywords
            .binary_search_by(|word| word.chars().cmp(name.iter().copied()))
            .is_err();
        if is_name {
            self.found.names.push(range);
        }
        is_name
    }

    fn number(&mut self, first: char) -> bool {
        if !first.is_ascii_digit() {
            return false;
        }
        loop {
            self.scanner.eat_while(is_in_name);
            // A decimal point, or an apostrophe between the digits.
            let goes_on = matches!(self.scanner.peek(), Some('.' | '\''))
                && self
                    .scanner
                    .peek_after(1)
                    .is_some_and(|c| c.is_ascii_digit());
            if !goes_on {
                break;
            }
            self.scanner.skip(1);
        }
        self.is_after_value = true;
        true
    }

    /// Go past the texts that start after this line break.
    fn read_here_documents(&mut self) {
        while let Some(document) = self.here_documents.pop_front() {
            while !self.scanner.is_done() {
                self.scanner.skip(1);
                let start = self.scanner.at();
                self.scanner.eat_line();
                let line = self.scanner.since(start);
                let line = line.strip_suffix(&['\r']).unwrap_or(line);
                let indent = line.iter().take_while(|c| c.is_whitespace()).count();
                let line = if document.is_indented {
                    &line[indent..]
                } else {
                    line
                };
                if *line == document.end {
                    break;
                }
                if document.has_code_after
                    && let Some(code) = line.strip_prefix(document.end.as_slice())
                    && !code.first().is_some_and(|c| is_in_name(*c))
                {
                    self.scanner.go_to(start + indent + document.end.len());
                    break;
                }
            }
        }
    }
}

fn is_in_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
