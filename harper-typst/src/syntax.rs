//! Reads the [syntax of Typst](https://typst.app/docs/reference/syntax/), as far as it says which
//! parts of a document are prose.
//!
//! A document that is being written is often not valid. What does not fit is left out, and the text
//! around it is still read.

use std::ops::Range;

/// How deeply brackets, markup and expressions may be nested. What is deeper is left out.
pub const MAX_DEPTH: usize = 128;

/// A part of a document, with the characters it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub range: Range<usize>,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text,
    /// Whitespace with at most one line break.
    Space,
    /// A backslash that ends the line.
    LineBreak,
    /// Whitespace with several line breaks.
    ParagraphBreak,
    SingleQuote,
    DoubleQuote,
    Link,
    /// A string with its quotes.
    String,
    /// The name of a field.
    Field,
    /// A heading or an item of a bullet list, whose neighbors are paragraphs of their own.
    Block(Vec<Node>),
    /// Any other markup around text.
    Inline(Vec<Node>),
    /// Markup in square brackets.
    Content(Vec<Node>),
    /// Parts of code that can hold prose.
    Code(Vec<Node>),
    /// Something that is not prose, such as a number, a name or an equation.
    Opaque,
}

/// Read a document.
pub fn parse(source: &[char]) -> Vec<Node> {
    let mut parser = Parser {
        source,
        at: 0,
        depth: 0,
        next_text: 0..0,
    };
    if source.starts_with(&['#', '!']) {
        parser.skip_line();
    }
    parser.markup(&Markup {
        at_start: true,
        ..Markup::default()
    })
}

/// Where a line break ends an expression.
#[derive(Clone, Copy, PartialEq)]
enum Lines {
    /// Everywhere, in code that is part of a paragraph.
    End,
    /// In a block of code, except before `else` and `.`.
    EndStatement,
    /// Nowhere, in round brackets.
    Join,
}

/// Where a piece of markup ends.
#[derive(Clone, Copy, Default)]
struct Markup {
    /// Whether it starts a line, where a heading or a list item can be.
    at_start: bool,
    /// The character that ends it.
    closing: Option<char>,
    /// It ends with the line, or before a label.
    is_heading: bool,
    /// It ends with the line, or before a colon.
    is_term: bool,
    /// It ends before a paragraph break.
    is_in_paragraph: bool,
    /// It ends before a line that is not indented more than this.
    indent: Option<usize>,
}

/// An item in round brackets, which can be an array, a dictionary, arguments or parameters.
struct Item {
    range: Range<usize>,
    kind: ItemKind,
}

enum ItemKind {
    Value(Node),
    /// A name or a key, and its value.
    Named(Node, Option<Node>),
    /// Two dots, and what they spread.
    Spread(Option<Node>),
}

struct Parser<'a> {
    source: &'a [char],
    at: usize,
    depth: usize,
    /// Whitespace and comments that were looked at already, up to the text after them.
    next_text: Range<usize>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.char_at(self.at)
    }

    fn char_at(&self, at: usize) -> Option<char> {
        self.source.get(at).copied()
    }

    fn is_at(&self, at: usize, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.char_at(at + i) == Some(c))
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.is_at(self.at, text);
        if found {
            self.at += text.chars().count();
        }
        found
    }

    fn eat_while(&mut self, fits: impl Fn(char) -> bool) {
        while self.peek().is_some_and(&fits) {
            self.at += 1;
        }
    }

    fn node(&self, start: usize, kind: Kind) -> Node {
        Node {
            range: start..self.at,
            kind,
        }
    }

    fn opaque(&self, start: usize) -> Node {
        self.node(start, Kind::Opaque)
    }

    /// Read something that can hold itself.
    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth == MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let result = read(self);
        self.depth -= 1;
        result
    }

    // ------------------------------------------------------------------ what markup and code share

    fn skip_line(&mut self) {
        self.eat_while(|c| !is_newline(c));
    }

    /// Skip a comment, if there is one.
    fn skip_comment(&mut self) -> bool {
        if self.eat("//") {
            self.skip_line();
            return true;
        }
        if !self.eat("/*") {
            return false;
        }
        let mut depth = 1;
        while depth > 0 && self.at < self.source.len() {
            if self.eat("/*") {
                depth += 1;
            } else if self.eat("*/") {
                depth -= 1;
            } else {
                self.at += 1;
            }
        }
        true
    }

    /// Read text between backticks. One that does not end is nothing.
    fn raw(&mut self) -> Option<Node> {
        let start = self.at;
        self.eat_while(|c| c == '`');
        let ticks = self.at - start;
        if ticks == 2 {
            return Some(self.opaque(start));
        }

        let mut found = 0;
        while found < ticks {
            found = if self.peek()? == '`' { found + 1 } else { 0 };
            self.at += 1;
        }
        Some(self.opaque(start))
    }

    /// Read a label such as `<name>`.
    fn label(&mut self) -> Option<Node> {
        let start = self.at;
        self.at += 1;
        self.eat_while(is_in_label);
        self.eat(">").then(|| self.opaque(start))
    }

    /// Read an equation, whose content is not prose.
    fn equation(&mut self) -> Option<Node> {
        let start = self.at;
        self.at += 1;
        while let Some(c) = self.peek() {
            match c {
                '$' => {
                    self.at += 1;
                    return Some(self.opaque(start));
                }
                '\\' => self.at += 2,
                '"' => {
                    self.string();
                }
                '#' => {
                    self.embedded_code();
                }
                '/' if self.skip_comment() => {}
                _ => self.at += 1,
            }
        }
        self.at = self.source.len();
        Some(self.opaque(start))
    }

    // ------------------------------------------------------------------------------------- markup

    fn markup(&mut self, until: &Markup) -> Vec<Node> {
        let mut nodes = Vec::new();
        let mut at_start = until.at_start;
        // Square brackets in the text itself.
        let mut brackets = 0;
        // Whether there is a statement without a semicolon directly before, which ends with the
        // whitespace after it.
        let mut is_after_statement = false;
        // The place after the last part that is not whitespace or a comment.
        let mut end = self.at;

        while let Some(c) = self.peek() {
            if until.closing == Some(c) && !(c == ']' && brackets > 0) && !self.is_in_word(c) {
                break;
            }
            // Markup in a content block ends with it.
            if c == ']' && brackets == 0 && self.depth > 0 {
                break;
            }
            if until.is_term && c == ':' {
                break;
            }
            if until.is_heading && c == '<' && self.clone_at(self.at).label().is_some() {
                break;
            }

            let start = self.at;
            if is_markup_space(c) {
                let lines = self.whitespace();
                let is_end = lines > 0
                    && (until.is_heading
                        || until.is_term
                        || until.is_in_paragraph && lines > 1
                        || until
                            .indent
                            .is_some_and(|indent| self.next_column() <= indent));
                if is_end {
                    self.at = start;
                    break;
                }
                at_start |= lines > 0;
                if lines > 1 {
                    nodes.push(self.node(start, Kind::ParagraphBreak));
                } else if !is_after_statement {
                    nodes.push(self.node(start, Kind::Space));
                }
                is_after_statement = false;
                continue;
            }
            is_after_statement = false;
            if c == '/' && self.skip_comment() {
                continue;
            }

            if c == '[' {
                brackets += 1;
            } else if c == ']' && brackets == 0 {
                self.at += 1;
                continue;
            } else if c == ']' {
                brackets -= 1;
            }

            let node = self.nested(|parser| parser.markup_part(c, at_start, until));
            nodes.extend(node);
            // What cannot be read is left out.
            if self.at == start {
                self.at += 1;
            }
            end = self.at;
            at_start = false;
            is_after_statement =
                c == '#' && self.is_statement(start + 1) && self.source[self.at - 1] != ';';
        }

        // The whitespace and comments at the end belong to what comes after.
        if until.is_heading || until.is_term || until.indent.is_some() {
            self.at = end;
            while nodes.last().is_some_and(|node| node.range.start >= end) {
                nodes.pop();
            }
        }
        nodes
    }

    /// Skip whitespace, and count the lines that end in it.
    fn whitespace(&mut self) -> usize {
        let mut lines = 0;
        while let Some(c) = self.peek().filter(|c| is_markup_space(*c)) {
            self.at += if self.is_at(self.at, "\r\n") { 2 } else { 1 };
            lines += usize::from(is_newline(c));
        }
        lines
    }

    /// How far the current place is from the start of its line.
    fn column(&self) -> usize {
        self.source[..self.at]
            .iter()
            .rev()
            .take_while(|c| !is_newline(**c))
            .count()
    }

    /// How far the text after whitespace and comments is from the start of its line.
    fn next_column(&mut self) -> usize {
        if !self.next_text.contains(&self.at) {
            let mut parser = self.clone_at(self.at);
            while parser.whitespace() > 0 || parser.skip_comment() {}
            self.next_text = self.at..parser.at;
        }
        self.clone_at(self.next_text.end).column()
    }

    fn clone_at(&self, at: usize) -> Self {
        Self {
            source: self.source,
            at,
            depth: self.depth,
            next_text: 0..0,
        }
    }

    /// Whether the current character is an asterisk or underscore in the middle of a word.
    fn is_in_word(&self, c: char) -> bool {
        let is_in_word = |at: Option<usize>| {
            at.and_then(|at| self.char_at(at))
                .is_some_and(char::is_alphanumeric)
        };
        matches!(c, '*' | '_')
            && is_in_word(self.at.checked_sub(1))
            && is_in_word(Some(self.at + 1))
    }

    fn markup_part(&mut self, c: char, at_start: bool, until: &Markup) -> Option<Node> {
        let start = self.at;
        let next = self.char_at(start + 1);
        let next_is_space = next.is_none_or(is_markup_space);

        match c {
            '\\' => {
                self.at += 1;
                if next_is_space {
                    return Some(self.node(start, Kind::LineBreak));
                }
                if self.eat("u{") {
                    self.eat_while(|c| c.is_ascii_alphanumeric());
                    self.eat("}");
                } else {
                    self.at += 1;
                }
                Some(self.opaque(start))
            }
            '`' => self.raw(),
            '$' => self.equation(),
            '#' => self.embedded_code(),
            '<' if next.is_some_and(is_in_name) => self.label(),
            '@' if next.is_some_and(is_in_name) => {
                self.at += 1;
                self.eat_while(is_in_label);
                while matches!(self.source[self.at - 1], '.' | ':') {
                    self.at -= 1;
                }
                if self.peek() == Some('[') {
                    self.content();
                }
                Some(self.opaque(start))
            }
            '\'' | '"' => {
                self.at += 1;
                let kind = if c == '"' {
                    Kind::DoubleQuote
                } else {
                    Kind::SingleQuote
                };
                Some(self.node(start, kind))
            }
            '*' | '_' if !self.is_in_word(c) => {
                self.at += 1;
                let body = self.markup(&Markup {
                    closing: Some(c),
                    is_in_paragraph: true,
                    ..Markup::default()
                });
                if self.peek() == Some(c) {
                    self.at += 1;
                }
                Some(self.node(start, Kind::Inline(body)))
            }
            '~' => {
                self.at += 1;
                Some(self.opaque(start))
            }
            '.' if self.eat("...") => Some(self.opaque(start)),
            '-' if self.eat("---") || self.eat("--") || self.eat("-?") => Some(self.opaque(start)),
            '-' if next.is_some_and(char::is_numeric) => {
                self.at += 1;
                Some(self.opaque(start))
            }
            'h' if self.is_link(start) => {
                self.link();
                Some(self.node(start, Kind::Link))
            }
            '=' if at_start => {
                self.eat_while(|c| c == '=');
                if !self.peek().is_none_or(is_markup_space) {
                    return Some(self.text(start));
                }
                self.spaces();
                let body = self.markup(&Markup {
                    is_heading: true,
                    ..Markup::default()
                });
                Some(self.node(start, Kind::Block(body)))
            }
            '-' | '+' if at_start && next_is_space => {
                self.at += 1;
                let body = self.item_body(start, until);
                let is_bullet = c == '-';
                Some(self.node(
                    start,
                    if is_bullet {
                        Kind::Block(body)
                    } else {
                        Kind::Inline(body)
                    },
                ))
            }
            '/' if at_start && next_is_space => {
                self.at += 1;
                self.spaces();
                let mut body = self.markup(&Markup {
                    is_term: true,
                    ..Markup::default()
                });
                if self.eat(":") {
                    body.extend(self.item_body(start, until));
                }
                Some(self.node(start, Kind::Inline(body)))
            }
            '0'..='9' if at_start && self.is_number_marker() => {
                self.eat_while(|c| c.is_ascii_digit());
                self.at += 1;
                let body = self.item_body(start, until);
                Some(self.node(start, Kind::Inline(body)))
            }
            _ => Some(self.text(start)),
        }
    }

    /// Skip whitespace before text in the same line.
    fn spaces(&mut self) {
        let start = self.at;
        self.eat_while(|c| is_markup_space(c) && !is_newline(c));
        if self.peek().is_none_or(is_newline) {
            self.at = start;
        }
    }

    /// Whether there is a number of a list here, such as `12.`.
    fn is_number_marker(&self) -> bool {
        let mut parser = self.clone_at(self.at);
        parser.eat_while(|c| c.is_ascii_digit());
        parser.eat(".") && parser.peek().is_none_or(is_markup_space)
    }

    /// Read a list item after its marker, with the lines that are indented more than the marker.
    fn item_body(&mut self, marker: usize, until: &Markup) -> Vec<Node> {
        self.spaces();
        let indent = self.clone_at(marker).column();
        self.markup(&Markup {
            is_in_paragraph: until.is_in_paragraph,
            indent: Some(indent.max(until.indent.map_or(0, |outer| outer + 1))),
            at_start: true,
            ..Markup::default()
        })
    }

    /// Read text up to the next character that can mean something else.
    fn text(&mut self, start: usize) -> Node {
        // What the caller read, or the first character, is text in any case.
        self.at = self.at.max(start + 1);
        if matches!(self.source[start], '[' | ']' | ':') {
            return self.node(start, Kind::Text);
        }

        while let Some(c) = self.peek() {
            let next = self.char_at(self.at + 1);
            let is_text = match c {
                ' ' => next.is_some_and(char::is_alphanumeric),
                '/' => !matches!(next, Some('/' | '*')),
                '-' => !matches!(next, Some('-' | '?')),
                '.' => !self.is_at(self.at, "..."),
                'h' => !self.is_link(self.at),
                '@' => !next.is_some_and(is_in_name),
                '\\' | '[' | ']' | '~' | '\'' | '"' | '*' | '_' | ':' | '`' | '$' | '<' | '>'
                | '#' => false,
                c => !is_markup_space(c),
            };
            if !is_text {
                break;
            }
            self.at += 1;
        }
        self.node(start, Kind::Text)
    }

    fn is_link(&self, at: usize) -> bool {
        self.is_at(at, "http://") || self.is_at(at, "https://")
    }

    fn link(&mut self) {
        let start = self.at;
        let mut open = Vec::new();
        while let Some(c) = self.peek() {
            match c {
                '(' | '[' => open.push(c),
                ')' | ']' => {
                    let wanted = if c == ')' { '(' } else { '[' };
                    if open.pop() != Some(wanted) {
                        break;
                    }
                }
                c if c.is_ascii_alphanumeric() || "!#$%&*+,-./:;=?@_~'".contains(c) => {}
                _ => break,
            }
            self.at += 1;
        }
        while self.at > start && "!,.:;?'".contains(self.source[self.at - 1]) {
            self.at -= 1;
        }
    }

    /// Read markup in square brackets.
    fn content(&mut self) -> Option<Node> {
        self.nested(|parser| {
            let start = parser.at;
            parser.at += 1;
            let body = parser.markup(&Markup {
                at_start: true,
                closing: Some(']'),
                ..Markup::default()
            });
            parser.eat("]");
            Some(parser.node(start, Kind::Content(body)))
        })
    }

    // --------------------------------------------------------------------------------------- code

    /// Read the code after a `#` in markup.
    fn embedded_code(&mut self) -> Option<Node> {
        self.at += 1;
        let start = self.at;
        let is_statement =
            self.is_statement(start) || self.word_at(start).as_deref() == Some("return");
        let node = self.operand(Lines::End, true);

        if is_statement
            && let Some(at) = self.next(Lines::End)
            && self.char_at(at) == Some(';')
        {
            self.at = at;
        }
        if self.at > start {
            self.eat(";");
        } else if let Some(word) = self.word_at(start) {
            // A keyword that cannot be first.
            self.at += word.chars().count();
        } else if self.peek().is_some_and(|c| !c.is_whitespace() && c != ']') {
            self.at += 1;
        }
        node
    }

    /// Whether there is code that has no value here.
    fn is_statement(&self, at: usize) -> bool {
        matches!(
            self.word_at(at).as_deref(),
            Some("let" | "set" | "show" | "import" | "include")
        )
    }

    /// The place of the next part of an expression, unless the expression ends before it.
    fn next(&self, lines: Lines) -> Option<usize> {
        let mut parser = self.clone_at(self.at);
        let mut has_newline = false;
        while let Some(c) = parser.peek() {
            if c.is_whitespace() {
                has_newline |= is_newline(c);
                parser.at += 1;
            } else if !parser.skip_comment() {
                break;
            }
        }

        parser.peek()?;
        let goes_on = match lines {
            Lines::Join => true,
            Lines::End => !has_newline,
            Lines::EndStatement => {
                !has_newline
                    || parser.peek() == Some('.')
                    || parser.word_at(parser.at).as_deref() == Some("else")
            }
        };
        goes_on.then_some(parser.at)
    }

    /// Go to the next part of an expression if it is this one, and past it.
    fn eat_next(&mut self, lines: Lines, text: &str) -> bool {
        match self.next(lines) {
            Some(at) if self.is_at(at, text) => {
                self.at = at + text.chars().count();
                true
            }
            _ => false,
        }
    }

    fn eat_word(&mut self, lines: Lines, word: &str) -> bool {
        match self.next(lines) {
            Some(at) if self.word_at(at).as_deref() == Some(word) => {
                self.at = at + word.len();
                true
            }
            _ => false,
        }
    }

    /// The name or keyword at a place.
    fn word_at(&self, at: usize) -> Option<String> {
        self.char_at(at).filter(|c| starts_name(*c))?;
        Some(
            self.source[at..]
                .iter()
                .take_while(|c| is_in_name(**c))
                .collect(),
        )
    }

    /// Read an expression with all of its operators.
    fn expression(&mut self, lines: Lines) -> Option<Node> {
        let start = self.next(lines)?;
        self.at = start;
        let first = self.operand(lines, false)?;
        let mut operators = 0;

        while let Some(at) = self.next(lines) {
            let Some(length) = self.operator_at(at) else {
                break;
            };
            let is_assignment = self.is_at(at, "=") && length == 1;
            self.at = at + length;
            if is_assignment && operators == 0 && self.source[start] == '(' {
                // The names in the brackets get the parts of the value.
                let value = self.expression(lines);
                return Some(self.node(start, Kind::Code(value.into_iter().collect())));
            }
            operators += 1;
            if self.next(lines).is_none() || self.operand(lines, false).is_none() {
                break;
            }
        }

        Some(if operators == 0 {
            first
        } else {
            self.opaque(start)
        })
    }

    /// The length of the binary operator at a place.
    fn operator_at(&self, at: usize) -> Option<usize> {
        match self.word_at(at).as_deref() {
            Some("and") => return Some(3),
            Some("or" | "in") => return Some(2),
            Some("not") => {
                let parser = self.clone_at(at + 3);
                let next = parser.next(Lines::Join)?;
                return (self.word_at(next).as_deref() == Some("in")).then_some(next + 2 - at);
            }
            _ => {}
        }
        if self.is_at(at, "=>") {
            return None;
        }
        ["==", "!=", "<=", ">=", "+=", "-=", "*=", "/="]
            .iter()
            .find(|operator| self.is_at(at, operator))
            .map(|_| 2)
            .or_else(|| "+-*/<>=".contains(self.char_at(at)?).then_some(1))
    }

    /// Read a value with the calls and fields after it. In markup, those have to follow directly.
    fn operand(&mut self, lines: Lines, is_embedded: bool) -> Option<Node> {
        self.nested(|parser| {
            let start = parser
                .next(lines)
                .filter(|at| !is_embedded || *at == parser.at)?;
            parser.at = start;

            let is_unary = !is_embedded
                && (matches!(parser.peek(), Some('+' | '-'))
                    || parser.word_at(start).as_deref() == Some("not"));
            if is_unary {
                parser.at += if parser.is_at(start, "not") { 3 } else { 1 };
                parser.operand(lines, false)?;
                return Some(parser.opaque(start));
            }

            if let Some(word) = parser.word_at(start) {
                parser.at += word.chars().count();
                if let Some(statement) = parser.statement(&word, start, lines) {
                    return statement;
                }
                let name = parser.opaque(start);
                if parser.eat_next(lines, "=>") {
                    return Some(parser.closure(start, vec![name], lines));
                }
                return Some(parser.calls_and_fields(name, lines, is_embedded));
            }

            let value = match parser.peek()? {
                '(' => {
                    let (items, has_comma) = parser.items();
                    if parser.eat_next(lines, "=>") {
                        let parameters = items.into_iter().flat_map(Item::into_nodes).collect();
                        return Some(parser.closure(start, parameters, lines));
                    }
                    parser.brackets(start, items, has_comma)
                }
                '[' => parser.content()?,
                '{' => parser.code_block()?,
                '"' => parser.string()?,
                '$' => parser.equation()?,
                '`' => parser.raw()?,
                '<' => parser.label()?,
                '0'..='9' => parser.number()?,
                '.' if parser
                    .char_at(start + 1)
                    .is_some_and(|c| c.is_ascii_digit()) =>
                {
                    parser.number()?
                }
                _ => return None,
            };
            Some(parser.calls_and_fields(value, lines, is_embedded))
        })
    }

    /// The body of a function without a name, after its arrow.
    fn closure(&mut self, start: usize, mut nodes: Vec<Node>, lines: Lines) -> Node {
        nodes.extend(self.expression(lines));
        self.node(start, Kind::Code(nodes))
    }

    /// An array, a dictionary, or a value in brackets.
    fn brackets(&self, start: usize, items: Vec<Item>, has_comma: bool) -> Node {
        let is_dictionary = items
            .iter()
            .any(|item| matches!(item.kind, ItemKind::Named(..)));
        let is_value = items.len() == 1 && !has_comma;
        let nodes = items
            .into_iter()
            .filter(|item| is_dictionary || is_value || !matches!(item.kind, ItemKind::Spread(_)))
            .flat_map(Item::into_nodes)
            .collect();
        self.node(start, Kind::Code(nodes))
    }

    /// Read items in round brackets, and whether a comma is after the last one.
    fn items(&mut self) -> (Vec<Item>, bool) {
        self.at += 1;
        let mut items = Vec::new();
        let mut has_comma = false;

        while let Some(at) = self.next(Lines::Join) {
            self.at = at;
            match self.char_at(at) {
                Some(')') => {
                    self.at += 1;
                    break;
                }
                Some(']' | '}') => break,
                Some(',') => {
                    self.at += 1;
                    has_comma = true;
                    continue;
                }
                _ => {}
            }

            let kind = if self.eat("..") {
                let value = match self.next(Lines::Join) {
                    Some(at) if !matches!(self.char_at(at), Some(',' | ')')) => {
                        self.expression(Lines::Join)
                    }
                    _ => None,
                };
                Some(ItemKind::Spread(value))
            } else {
                self.expression(Lines::Join).map(|value| {
                    if self.eat_next(Lines::Join, ":") {
                        ItemKind::Named(value, self.expression(Lines::Join))
                    } else {
                        ItemKind::Value(value)
                    }
                })
            };
            match kind {
                Some(kind) => {
                    items.push(Item {
                        range: at..self.at,
                        kind,
                    });
                    has_comma = false;
                }
                // What does not fit is left out.
                None => self.at = self.at.max(at + 1),
            }
        }

        (items, has_comma)
    }

    fn calls_and_fields(&mut self, mut value: Node, lines: Lines, is_embedded: bool) -> Node {
        let start = value.range.start;
        loop {
            if matches!(self.peek(), Some('(' | '[')) {
                let callee = self.opaque(start);
                let arguments = self.arguments();
                if self.at == callee.range.end {
                    // They are nested too deeply.
                    return value;
                }
                let ignored = Ignored::by(&self.source[callee.range.clone()]);
                let (ignored, checked): (Vec<_>, Vec<_>) = arguments
                    .into_iter()
                    .partition(|argument| ignored.contains(argument, self.source));

                let mut nodes = vec![callee];
                nodes.extend(ignored.into_iter().map(|argument| Node {
                    range: argument.range,
                    kind: Kind::Opaque,
                }));
                nodes.extend(checked.into_iter().flat_map(Item::into_nodes));
                value = self.node(start, Kind::Code(nodes));
                continue;
            }

            let dot = if is_embedded {
                Some(self.at)
            } else {
                self.next(lines)
            };
            match dot {
                Some(dot)
                    if self.char_at(dot) == Some('.')
                        && self.char_at(dot + 1).is_some_and(starts_name) =>
                {
                    let field = dot + 1;
                    self.at = field;
                    self.eat_while(is_in_name);
                    let field = self.node(field, Kind::Field);
                    value = self.node(start, Kind::Code(vec![value, field]));
                }
                _ => return value,
            }
        }
    }

    /// Read the arguments of a call, in round brackets or as content after them.
    fn arguments(&mut self) -> Vec<Item> {
        let mut items = Vec::new();
        if self.peek() == Some('(') {
            items = self.items().0;
        }
        while self.peek() == Some('[')
            && let Some(content) = self.content()
        {
            items.push(Item {
                range: content.range.clone(),
                kind: ItemKind::Value(content),
            });
        }
        items
    }

    /// Read a string. One that does not end is nothing.
    fn string(&mut self) -> Option<Node> {
        let start = self.at;
        self.at += 1;
        loop {
            match self.peek() {
                Some('"') => {
                    self.at += 1;
                    return Some(self.node(start, Kind::String));
                }
                Some('\\') => self.at += 2,
                Some(_) => self.at += 1,
                None => {
                    self.at = self.source.len();
                    return None;
                }
            }
        }
    }

    /// Read a number, with its unit. One with another unit is nothing.
    fn number(&mut self) -> Option<Node> {
        let start = self.at;
        self.eat_while(|c| c.is_ascii_digit());
        if self.peek() == Some('.')
            && !self
                .char_at(self.at + 1)
                .is_some_and(|c| c == '.' || starts_name(c))
        {
            self.at += 1;
            self.eat_while(|c| c.is_ascii_digit());
        }
        if let Some('e' | 'E') = self.peek() {
            let sign = usize::from(matches!(self.char_at(self.at + 1), Some('+' | '-')));
            if self
                .char_at(self.at + 1 + sign)
                .is_some_and(|c| c.is_ascii_digit())
            {
                self.at += 1 + sign;
                self.eat_while(|c| c.is_ascii_digit());
            }
        }
        let digits = self.at;
        self.eat_while(|c| c.is_ascii_alphanumeric() || c == '%');

        let number: String = self.source[start..self.at].iter().collect();
        let is_valid = match number.get(..2) {
            Some(prefix @ ("0b" | "0o" | "0x")) => {
                let radix = match prefix {
                    "0b" => 2,
                    "0o" => 8,
                    _ => 16,
                };
                i64::from_str_radix(&number[2..], radix).is_ok()
            }
            _ => matches!(
                &number[digits - start..],
                "" | "pt" | "mm" | "cm" | "in" | "em" | "fr" | "deg" | "rad" | "%"
            ),
        };
        is_valid.then(|| self.opaque(start))
    }

    /// Read statements in curly brackets.
    fn code_block(&mut self) -> Option<Node> {
        self.nested(|parser| {
            let start = parser.at;
            parser.at += 1;
            let mut nodes = Vec::new();
            while let Some(at) = parser.next(Lines::Join) {
                parser.at = at;
                match parser.peek() {
                    Some('}') => {
                        parser.at += 1;
                        break;
                    }
                    Some(']' | ')') => break,
                    Some(';') => parser.at += 1,
                    _ => {
                        nodes.extend(parser.expression(Lines::EndStatement));
                        if parser.at == at {
                            parser.at += 1;
                        }
                    }
                }
            }
            Some(parser.node(start, Kind::Code(nodes)))
        })
    }

    /// Read what a keyword starts. Returns `None` for a word that is a name.
    fn statement(&mut self, word: &str, start: usize, lines: Lines) -> Option<Option<Node>> {
        let mut nodes = Vec::new();
        match word {
            "none" | "auto" | "true" | "false" | "break" | "continue" => {
                return Some(Some(self.opaque(start)));
            }
            "let" => {
                let place = self.next(lines);
                match place.and_then(|at| Some((at, self.word_at(at)?))) {
                    Some((at, name)) => {
                        self.at = at + name.chars().count();
                        nodes.push(self.opaque(at));
                        if self.peek() == Some('(') {
                            let (parameters, _) = self.items();
                            nodes.extend(parameters.into_iter().flat_map(Item::into_nodes));
                        }
                    }
                    None => nodes.extend(self.pattern(lines)),
                }
                if self.eat_next(lines, "=") {
                    nodes.extend(self.expression(lines));
                }
            }
            "set" => {
                let at = self.next(lines).filter(|at| self.word_at(*at).is_some());
                let Some(at) = at else {
                    return Some(None);
                };
                self.at = at;
                self.eat_while(is_in_name);
                nodes.push(self.opaque(at));
                while self.peek() == Some('.') && self.char_at(self.at + 1).is_some_and(starts_name)
                {
                    self.at += 1;
                    let field = self.at;
                    self.eat_while(is_in_name);
                    nodes.push(self.node(field, Kind::Field));
                }
                let arguments = match self.peek() {
                    Some('(' | '[') => self.arguments(),
                    _ => Vec::new(),
                };
                if self.eat_word(lines, "if") {
                    nodes.extend(self.expression(lines));
                }
                nodes.extend(arguments.into_iter().flat_map(Item::into_nodes));
            }
            "show" => {
                if !self.eat_next(lines, ":") {
                    nodes.extend(self.expression(lines));
                    if !self.eat_next(lines, ":") {
                        return Some(Some(self.node(start, Kind::Code(nodes))));
                    }
                }
                nodes.extend(self.expression(lines));
            }
            "context" => nodes.extend(self.expression(lines)),
            "if" => {
                nodes.extend(self.expression(lines));
                nodes.extend(self.block(lines));
                if self.eat_word(lines, "else") {
                    let is_chain = self
                        .next(lines)
                        .is_some_and(|at| self.word_at(at).as_deref() == Some("if"));
                    nodes.extend(if is_chain {
                        self.expression(lines)
                    } else {
                        self.block(lines)
                    });
                }
            }
            "while" => {
                nodes.extend(self.expression(lines));
                nodes.extend(self.block(lines));
            }
            "for" => {
                self.pattern(lines);
                if self.eat_word(lines, "in") {
                    nodes.extend(self.expression(lines));
                    nodes.extend(self.block(lines));
                }
            }
            "import" => {
                self.expression(lines);
                if self.eat_word(lines, "as")
                    && let Some(at) = self.next(lines)
                {
                    self.at = at;
                    self.eat_while(is_in_name);
                }
                if self.eat_next(lines, ":") {
                    self.imported(lines);
                }
                return Some(Some(self.opaque(start)));
            }
            "include" => {
                self.expression(lines);
                return Some(Some(self.opaque(start)));
            }
            "return" => {
                let ends = |c| matches!(c, None | Some(';' | '}' | ']' | ')' | ','));
                if self.next(lines).is_some_and(|at| !ends(self.char_at(at))) {
                    self.expression(lines);
                }
                return Some(Some(self.opaque(start)));
            }
            "else" | "in" | "as" | "and" | "or" => {
                self.at = start;
                return Some(None);
            }
            _ => return None,
        }
        Some(Some(self.node(start, Kind::Code(nodes))))
    }

    /// Read a block after a condition or a loop.
    fn block(&mut self, lines: Lines) -> Option<Node> {
        self.at = self
            .next(lines)
            .filter(|at| matches!(self.char_at(*at), Some('{' | '[')))?;
        if self.peek() == Some('{') {
            self.code_block()
        } else {
            self.content()
        }
    }

    /// Read what gets a value: a name, an underscore, or several of them in brackets.
    fn pattern(&mut self, lines: Lines) -> Option<Node> {
        let start = self.next(lines)?;
        if self.word_at(start).is_some() {
            self.at = start;
            self.eat_while(is_in_name);
            return Some(self.opaque(start));
        }
        if self.char_at(start) != Some('(') {
            return None;
        }
        self.at = start;
        let (items, _) = self.items();
        let nodes = items.into_iter().flat_map(|item| match item.kind {
            // The name of a part of a dictionary.
            ItemKind::Named(name, value) => {
                let name = Node {
                    kind: Kind::Field,
                    ..name
                };
                std::iter::once(name).chain(value).collect()
            }
            _ => item.into_nodes(),
        });
        let nodes = nodes.collect();
        Some(self.node(start, Kind::Code(nodes)))
    }

    /// Skip the names after an import.
    fn imported(&mut self, lines: Lines) {
        if self.eat_next(lines, "*") {
            return;
        }
        let (lines, is_in_brackets) = if self.eat_next(lines, "(") {
            (Lines::Join, true)
        } else {
            (lines, false)
        };
        while let Some(at) = self.next(lines) {
            match self.char_at(at) {
                Some(c) if starts_name(c) => {
                    self.at = at;
                    self.eat_while(|c| is_in_name(c) || c == '.');
                }
                Some(',') => self.at = at + 1,
                _ => break,
            }
        }
        if is_in_brackets {
            self.eat_next(lines, ")");
        }
    }
}

impl Item {
    fn into_nodes(self) -> Vec<Node> {
        match self.kind {
            ItemKind::Value(value) => vec![value],
            ItemKind::Named(name, value) => std::iter::once(name).chain(value).collect(),
            ItemKind::Spread(value) => value.into_iter().collect(),
        }
    }
}

/// The arguments of a well-known function that are no prose, such as the path of an image.
struct Ignored {
    values: bool,
    names: &'static [&'static str],
}

impl Ignored {
    fn by(callee: &[char]) -> Self {
        let callee: String = callee.iter().collect();
        let (values, names): (bool, &[&str]) = match callee.trim_start_matches("std.") {
            "rgb" | "color.rgb" | "plugin" | "image" | "regex" => (true, &[]),
            "bibliography" | "cite" => (true, &["style"]),
            "raw" => (false, &["syntaxes", "theme"]),
            name => (name.ends_with(".display"), &[]),
        };
        Self { values, names }
    }

    fn contains(&self, argument: &Item, source: &[char]) -> bool {
        match &argument.kind {
            ItemKind::Value(_) => self.values,
            ItemKind::Named(name, _) => {
                let name: String = source[name.range.clone()].iter().collect();
                self.names.contains(&name.as_str())
            }
            ItemKind::Spread(_) => false,
        }
    }
}

fn is_newline(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// Other kinds of spaces, such as the no-break space, are text in markup.
fn is_markup_space(c: char) -> bool {
    matches!(c, ' ' | '\t') || is_newline(c)
}

fn starts_name(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_in_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-')
}

fn is_in_label(c: char) -> bool {
    is_in_name(c) || matches!(c, '.' | ':')
}
