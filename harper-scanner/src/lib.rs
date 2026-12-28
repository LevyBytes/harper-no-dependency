//! A cursor over text, for reading the parts of a file format one after the other.

use std::ops::Range;

/// A place in a text.
#[derive(Clone, Debug)]
pub struct Scanner<'a> {
    source: &'a [char],
    /// The place after the byte order mark, if there is one.
    start: usize,
    at: usize,
}

impl<'a> Scanner<'a> {
    pub fn new(source: &'a [char]) -> Self {
        let start = usize::from(source.first() == Some(&'\u{feff}'));
        Self {
            source,
            start,
            at: start,
        }
    }

    pub fn source(&self) -> &'a [char] {
        self.source
    }

    /// Whether the cursor is at the start of the text.
    pub fn is_at_start(&self) -> bool {
        self.at <= self.start
    }

    /// How many characters are before the cursor.
    pub fn at(&self) -> usize {
        self.at
    }

    /// Move the cursor, at most to the end.
    pub fn go_to(&mut self, at: usize) {
        self.at = at.min(self.source.len());
    }

    /// Move the cursor by a number of characters, at most to the end.
    pub fn skip(&mut self, count: usize) {
        self.go_to(self.at + count);
    }

    pub fn is_done(&self) -> bool {
        self.at == self.source.len()
    }

    /// What is left of the text.
    pub fn rest(&self) -> &'a [char] {
        &self.source[self.at..]
    }

    /// The text from a place up to the cursor.
    pub fn since(&self, start: usize) -> &'a [char] {
        &self.source[start..self.at]
    }

    /// The place from a start up to the cursor.
    pub fn range(&self, start: usize) -> Range<usize> {
        start..self.at
    }

    /// The next character.
    pub fn peek(&self) -> Option<char> {
        self.peek_after(0)
    }

    /// The character after `count` others.
    pub fn peek_after(&self, count: usize) -> Option<char> {
        self.source.get(self.at + count).copied()
    }

    /// The character before the cursor.
    pub fn previous(&self) -> Option<char> {
        self.source[self.start.min(self.at)..self.at]
            .last()
            .copied()
    }

    /// Whether a text comes next.
    pub fn is_at(&self, text: &str) -> bool {
        starts_with(self.rest(), text)
    }

    /// Go past a text if it comes next.
    pub fn eat(&mut self, text: &str) -> bool {
        let found = self.is_at(text);
        if found {
            self.at += text.chars().count();
        }
        found
    }

    /// Go past all characters that fit, and count them.
    pub fn eat_while(&mut self, fits: impl Fn(char) -> bool) -> usize {
        let count = self
            .rest()
            .iter()
            .position(|c| !fits(*c))
            .unwrap_or(self.rest().len());
        self.at += count;
        count
    }

    /// Go past a text further on. Without one, go to the end and return `false`.
    pub fn eat_past(&mut self, text: &str) -> bool {
        while !self.is_done() {
            if self.eat(text) {
                return true;
            }
            self.at += 1;
        }
        false
    }

    /// Go to the end of the line, before the line break.
    pub fn eat_line(&mut self) {
        self.eat_while(|c| c != '\n');
    }

    /// Whether only spaces and tabs are before the cursor in its line.
    pub fn is_first_in_line(&self) -> bool {
        self.source[self.start.min(self.at)..self.at]
            .iter()
            .rev()
            .find(|c| !matches!(c, ' ' | '\t'))
            .is_none_or(|c| *c == '\n')
    }

    /// Whether the cursor is at the start of a line.
    pub fn is_at_line_start(&self) -> bool {
        self.previous().is_none_or(|c| c == '\n')
    }
}

fn starts_with(source: &[char], text: &str) -> bool {
    let mut source = source.iter();
    text.chars().all(|c| source.next() == Some(&c))
}

#[cfg(test)]
mod tests {
    use super::Scanner;

    #[test]
    fn reads_parts_one_after_the_other() {
        let source: Vec<char> = "name = 12\n  next".chars().collect();
        let mut scanner = Scanner::new(&source);
        assert!(scanner.is_at_line_start());
        assert_eq!(scanner.eat_while(char::is_alphabetic), 4);
        assert_eq!(scanner.range(0), 0..4);
        assert!(!scanner.eat("="));
        assert!(scanner.eat(" = "));
        assert_eq!(scanner.previous(), Some(' '));
        assert_eq!(scanner.peek_after(1), Some('2'));

        scanner.eat_line();
        assert_eq!(scanner.since(7), ['1', '2']);
        scanner.skip(3);
        assert!(scanner.is_first_in_line() && !scanner.is_at_line_start());
        assert!(scanner.eat_past("ex"));
        assert_eq!(scanner.rest(), ['t']);
        assert!(!scanner.eat_past("ex"));
        assert!(scanner.is_done());
        assert_eq!(scanner.peek(), None);
    }

    #[test]
    fn starts_after_a_byte_order_mark() {
        let source = ['\u{feff}', 'a'];
        let scanner = Scanner::new(&source);
        assert_eq!((scanner.at(), scanner.peek()), (1, Some('a')));
        assert!(scanner.is_at_start() && scanner.is_at_line_start() && scanner.is_first_in_line());
        assert_eq!(scanner.previous(), None);
    }

    #[test]
    fn stays_inside_the_text() {
        let mut scanner = Scanner::new(&['a']);
        scanner.skip(5);
        assert_eq!(scanner.at(), 1);
        assert!(!scanner.is_at("a"));
    }
}
