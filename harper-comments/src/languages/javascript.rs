//! Regular expressions, and the elements of JSX.

use std::ops::Range;

use super::literals::{doubled_sign, escaped};
use super::{Inside, Quote, Reader, is_in_name};

const TEMPLATE: Quote = escaped("`", "`").lines().code("${", '}');

/// The words with a value after them, so that a slash does not divide.
const BEFORE_VALUES: &[&str] = &[
    "await",
    "case",
    "default",
    "delete",
    "do",
    "else",
    "extends",
    "in",
    "instanceof",
    "new",
    "of",
    "return",
    "throw",
    "typeof",
    "void",
    "yield",
];

pub(super) fn javascript(reader: &mut Reader, c: char) -> bool {
    match c {
        '`' => reader.string(&TEMPLATE),
        '#' if reader.scanner.is_at_start() && reader.scanner.is_at("#!") => {
            reader.scanner.eat_line()
        }
        '/' if !reader.is_after_value => return regular_expression(reader),
        '(' | '[' | '{' => {
            let is_statement = c == '(' && is_head(reader) || c == '{' && is_block(reader);
            let inside = if is_statement {
                Inside::Statement
            } else {
                Inside::Value
            };
            reader.open.push((c, inside));
            return false;
        }
        '?' => return question_mark(reader),
        ':' => {
            let is_choice = matches!(reader.open.last(), Some(('?', _)));
            if is_choice {
                reader.open.pop();
            }
            reader.is_after_label = !is_choice && is_in_block(reader);
            return false;
        }
        // The mark of TypeScript for a value that is there, such as in `a! / 2`.
        '!' if reader.is_after_value
            && reader.scanner.peek_after(1) != Some('=')
            && !reader.scanner.previous().is_some_and(char::is_whitespace) =>
        {
            reader.scanner.skip(1);
        }
        _ if is_in_name(c) || c == '$' => {
            let (start, was_after_value) = (reader.scanner.at(), reader.is_after_value);
            if !reader.name(c) {
                return false;
            }
            // Many keywords can be names too, such as `of` where no value is before it.
            if !reader.is_after_value {
                let word = reader.scanner.since(start);
                reader.is_after_value =
                    !is_any(word, BEFORE_VALUES) || is_any(word, &["of"]) && !was_after_value;
            }
        }
        // The end of an HTML comment, which hides the rest of its line.
        '-' if reader.scanner.is_first_in_line() && reader.scanner.is_at("-->") => {
            let start = reader.scanner.at();
            reader.scanner.eat_line();
            reader.found.comments.push(reader.scanner.range(start));
        }
        _ => return doubled_sign(reader, c),
    }
    true
}

fn is_any(word: &[char], words: &[&str]) -> bool {
    words
        .iter()
        .any(|other| other.chars().eq(word.iter().copied()))
}

/// The place of the last word before another place, or of the last character that is in no word.
/// Whitespace and comments do not count.
fn last_token(reader: &Reader, mut end: usize) -> Range<usize> {
    let (source, comments) = (reader.scanner.source(), &reader.found.comments);
    let after_last = |end: usize, fits: fn(char) -> bool| {
        let last = source[..end].iter().rposition(|c| fits(*c));
        last.map_or(0, |i| i + 1)
    };
    loop {
        end = after_last(end, |c| !c.is_whitespace());
        let count = comments.partition_point(|comment| comment.start < end);
        match comments[..count].last() {
            Some(comment) if comment.end >= end => end = comment.start,
            _ => break,
        }
    }
    let start = after_last(end, |c| !is_in_name(c) && c != '$');
    start.min(end.saturating_sub(1))..end
}

/// Whether the round bracket at the cursor is one such as in `if (a) b`.
fn is_head(reader: &Reader) -> bool {
    let source = reader.scanner.source();
    let mut place = last_token(reader, reader.scanner.at());
    let mut words: &[&str] = &["if", "while", "for", "with"];
    if is_any(&source[place.clone()], &["await"]) {
        place = last_token(reader, place.start);
        words = &["for"];
    }
    is_any(&source[place.clone()], words) && !reader.is_member(place.start)
}

/// Whether the curly bracket at the cursor starts a block or a body, and not an object.
fn is_block(reader: &Reader) -> bool {
    match &reader.scanner.source()[last_token(reader, reader.scanner.at())] {
        // Such as in `f() {` and `class A {`.
        _ if reader.is_after_value => true,
        // A semicolon can also be in `for (a; b; c)`.
        ['{' | ';'] => is_in_block(reader),
        [':'] => reader.is_after_label,
        // The last one is the end of `=>`, or of a type.
        [] | ['}' | ')' | '>'] => true,
        word => is_any(word, &["else", "do", "void"]),
    }
}

/// Whether the cursor is between the statements of a block or of the file.
fn is_in_block(reader: &Reader) -> bool {
    match reader.open.last() {
        Some(last) => *last == ('{', Inside::Statement),
        None => reader.depth == 0,
    }
}

/// Read `??`, or remember the start of a choice such as `a ? b : c`.
fn question_mark(reader: &mut Reader) -> bool {
    let next = reader.scanner.peek_after(1);
    if next == Some('?') {
        reader.scanner.skip(2);
        reader.is_after_value = false;
        return true;
    }
    let is_choice = match next {
        Some('.') => reader
            .scanner
            .peek_after(2)
            .is_some_and(|c| c.is_ascii_digit()),
        // Something that can be missing, such as in `a?: b`.
        Some(':' | ',' | ';' | ')' | ']' | '=') => false,
        _ => true,
    };
    if is_choice {
        reader.open.push(('?', Inside::Value));
    }
    false
}

pub(super) fn with_jsx(reader: &mut Reader, c: char) -> bool {
    if c == '<' && !reader.is_after_value && element(reader) {
        reader.is_after_value = true;
        return true;
    }
    javascript(reader, c)
}

fn regular_expression(reader: &mut Reader) -> bool {
    if matches!(reader.scanner.peek_after(1), Some('/' | '*')) {
        return false;
    }
    let start = reader.scanner.at();
    if reader.is_unclosed("/", start) {
        return false;
    }
    reader.scanner.skip(1);
    // In square brackets, a slash is a character like others.
    let mut is_in_set = false;
    while let Some(c) = reader.scanner.peek().filter(|c| *c != '\n') {
        reader.scanner.skip(if c == '\\' { 2 } else { 1 });
        match c {
            '[' => is_in_set = true,
            ']' => is_in_set = false,
            '/' if !is_in_set => {
                reader.scanner.eat_while(char::is_alphanumeric);
                reader.is_after_value = true;
                return true;
            }
            _ => {}
        }
    }
    reader.set_unclosed("/");
    reader.scanner.go_to(start);
    false
}

/// Read an element with everything in it. The cursor does not move for a `<` with another meaning.
fn element(reader: &mut Reader) -> bool {
    let start = reader.scanner.at();
    if reader.not_elements.contains(&start) {
        return false;
    }
    let (comments, names) = (reader.found.comments.len(), reader.found.names.len());
    let is_element = tag_and_content(reader);
    if !is_element {
        reader.not_elements.insert(start);
        reader.found.comments.truncate(comments);
        reader.found.names.truncate(names);
        reader.scanner.go_to(start);
    }
    is_element
}

fn tag_and_content(reader: &mut Reader) -> bool {
    reader.scanner.skip(1);
    let Some(name) = tag_name(reader) else {
        return false;
    };

    loop {
        skip_spaces(reader);
        match reader.scanner.peek() {
            Some('/') if reader.scanner.eat("/>") => return true,
            Some('>') => break,
            Some('{') => braces(reader),
            Some(quote @ ('"' | '\'')) => {
                reader.scanner.skip(1);
                reader.scanner.eat_while(|c| c != quote);
                reader.scanner.skip(1);
            }
            Some('=') => reader.scanner.skip(1),
            Some('/') if reader.comment() => {}
            _ => match tag_name(reader) {
                // Type parameters, such as in `<T extends Node>(node: T) => {}`.
                Some(word) if !word.is_empty() && word != ['e', 'x', 't', 'e', 'n', 'd', 's'] => {}
                _ => return false,
            },
        }
    }
    reader.scanner.skip(1);
    if !closes_later(reader, &name) {
        return false;
    }

    while let Some(c) = reader.scanner.peek() {
        if reader.scanner.eat("</") {
            skip_spaces(reader);
            tag_name(reader);
            skip_spaces(reader);
            reader.scanner.eat(">");
            return true;
        }
        match c {
            '{' => braces(reader),
            '<' if reader.depth < super::MAX_DEPTH => {
                reader.depth += 1;
                if !element(reader) {
                    reader.scanner.skip(1);
                }
                reader.depth -= 1;
            }
            _ => reader.scanner.skip(1),
        }
    }
    true
}

/// Read the name of a tag or an attribute, which can be empty.
fn tag_name(reader: &mut Reader) -> Option<Vec<char>> {
    let start = reader.scanner.at();
    let is_name = |c| is_in_name(c) || matches!(c, '$' | '-');
    if reader.scanner.peek().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    loop {
        let part = reader.scanner.at();
        if reader.scanner.eat_while(is_name) > 0 {
            reader.found.names.push(reader.scanner.range(part));
        }
        if !matches!(reader.scanner.peek(), Some('.' | ':')) {
            break;
        }
        reader.scanner.skip(1);
    }
    Some(reader.scanner.since(start).to_vec())
}

fn skip_spaces(reader: &mut Reader) {
    reader.scanner.eat_while(char::is_whitespace);
}

/// Read the code in curly brackets.
fn braces(reader: &mut Reader) {
    reader.scanner.skip(1);
    if reader.depth < super::MAX_DEPTH {
        reader.depth += 1;
        reader.is_after_value = false;
        reader.code(Some('}'));
        reader.depth -= 1;
    }
}

/// Whether the end of an element with this name is further on.
fn closes_later(reader: &mut Reader, name: &[char]) -> bool {
    let scanner = &reader.scanner;
    let tags = reader.closing_tags.get_or_insert_with(|| {
        let mut tags: Vec<(Vec<char>, usize)> = Vec::new();
        let mut scanner = scanner.clone();
        scanner.go_to(0);
        while scanner.eat_past("</") {
            scanner.eat_while(char::is_whitespace);
            let start = scanner.at();
            scanner.eat_while(|c| is_in_name(c) || matches!(c, '$' | '-' | '.' | ':'));
            tags.push((scanner.since(start).to_vec(), start));
        }
        // Only the last one of each name is needed.
        tags.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        tags.dedup_by(|a, b| a.0 == b.0);
        tags
    });
    tags.binary_search_by(|(tag, _)| tag.as_slice().cmp(name))
        .is_ok_and(|i| tags[i].1 > scanner.at())
}
