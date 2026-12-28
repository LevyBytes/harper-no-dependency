//! Regular expressions, and the elements of JSX.

use super::literals::{doubled_sign, escaped};
use super::{Quote, Reader, is_in_name};

const TEMPLATE: Quote = escaped("`", "`").lines().code("${", '}');

pub(super) fn javascript(reader: &mut Reader, c: char) -> bool {
    match c {
        '`' => reader.string(&TEMPLATE),
        '#' if reader.scanner.is_at_start() && reader.scanner.is_at("#!") => {
            reader.scanner.eat_line()
        }
        // After a block, another statement starts.
        '/' if !reader.is_after_value || is_after_block(before(reader)) => {
            return regular_expression(reader);
        }
        '(' => {
            let is_head = is_after_head(before(reader));
            reader.heads.push(is_head);
            reader.is_after_value = false;
            reader.scanner.skip(1);
        }
        ')' => {
            reader.is_after_value = !reader.heads.pop().unwrap_or(false);
            reader.scanner.skip(1);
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

/// The code before the cursor.
fn before<'a>(reader: &Reader<'a>) -> &'a [char] {
    &reader.scanner.source()[..reader.scanner.at()]
}

/// Divide code into its last word, which is empty after anything else, and what is before it.
fn last_word(code: &[char]) -> (&[char], &[char]) {
    let end = code
        .iter()
        .rposition(|c| !c.is_whitespace())
        .map_or(0, |i| i + 1);
    let code = &code[..end];
    let start = code
        .iter()
        .rposition(|c| !is_in_name(*c) && *c != '$')
        .map_or(0, |i| i + 1);
    code.split_at(start)
}

fn is_after_block(code: &[char]) -> bool {
    let (code, word) = last_word(code);
    word.is_empty() && code.last() == Some(&'}')
}

/// Whether a bracket after this code is one such as in `if (a) b`, which has a statement after it.
fn is_after_head(code: &[char]) -> bool {
    let is_any = |word: &[char], words: &[&str]| {
        words
            .iter()
            .any(|other| other.chars().eq(word.iter().copied()))
    };
    let (mut code, mut word) = last_word(code);
    if is_any(word, &["await"]) {
        (code, word) = last_word(code);
        return is_any(word, &["for"]) && code.last() != Some(&'.');
    }
    is_any(word, &["if", "while", "for", "with"]) && code.last() != Some(&'.')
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
