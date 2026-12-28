//! What is special in some languages: strings with a tag of their own, directives and the like.
//!
//! Each function gets the next character. It returns whether it has read something.

use super::{HereDocument, Inside, Quote, Reader, is_in_name};

/// A string in which a backslash takes the meaning from the next character.
pub(super) const fn escaped(open: &'static str, close: &'static str) -> Quote {
    Quote {
        escape: Some('\\'),
        ..raw(open, close)
    }
}

/// A string in which every character stands for itself.
pub(super) const fn raw(open: &'static str, close: &'static str) -> Quote {
    Quote {
        open,
        close,
        escape: None,
        is_doubled: false,
        has_lines: false,
        code: None,
    }
}

impl Quote {
    pub(super) const fn lines(self) -> Self {
        Self {
            has_lines: true,
            ..self
        }
    }

    pub(super) const fn doubled(self) -> Self {
        Self {
            is_doubled: true,
            ..self
        }
    }

    pub(super) const fn code(self, open: &'static str, close: char) -> Self {
        Self {
            code: Some((open, close)),
            ..self
        }
    }

    pub(super) const fn escape(self, escape: char) -> Self {
        Self {
            escape: Some(escape),
            ..self
        }
    }
}

const CHARACTER: Quote = escaped("'", "'");

pub(super) fn nothing(_: &mut Reader, _: char) -> bool {
    false
}

/// A character in quotes, or a single quote that has another meaning, such as in a lifetime.
fn character(reader: &mut Reader) -> bool {
    match (reader.scanner.peek_after(1), reader.scanner.peek_after(2)) {
        (Some('\\'), _) => reader.string(&CHARACTER),
        (Some(_), Some('\'')) => {
            reader.scanner.skip(3);
            reader.is_after_value = true;
        }
        _ => reader.scanner.skip(1),
    }
    true
}

/// Text between two marks that are longer if the text has shorter ones in it, such as
/// `r##"text"##`. The cursor has to be at the first of the `mark` characters.
fn marked(reader: &mut Reader, mark: char, open: char, close: char) -> bool {
    let start = reader.scanner.at();
    let marks = reader.scanner.eat_while(|c| c == mark);
    if reader.scanner.peek() != Some(open) {
        reader.scanner.go_to(start);
        return false;
    }
    reader.scanner.skip(1);
    let end: String = std::iter::once(close)
        .chain(std::iter::repeat_n(mark, marks))
        .collect();
    reader.scanner.eat_past(&end);
    reader.is_after_value = true;
    true
}

pub(super) fn c(reader: &mut Reader, c: char) -> bool {
    match c {
        '#' if reader.scanner.is_first_in_line() => directive(reader),
        '/' if reader.scanner.is_at("//") => {
            let start = reader.scanner.at();
            loop {
                reader.scanner.eat_line();
                // The comment goes on in the next line after a backslash.
                let line = reader.scanner.since(start);
                let line = line.strip_suffix(&['\r']).unwrap_or(line);
                if reader.scanner.is_done() || !line.ends_with(&['\\']) {
                    break;
                }
                reader.scanner.skip(1);
            }
            reader.found.comments.push(reader.scanner.range(start));
        }
        'L' | 'R' | 'U' | 'u' => {
            return ["R\"", "LR\"", "UR\"", "uR\"", "u8R\""]
                .into_iter()
                .any(|open| reader.scanner.eat(open))
                && raw_text(reader);
        }
        _ => return false,
    }
    true
}

/// The rest of a C++ string such as `R"tag(text)tag"`.
fn raw_text(reader: &mut Reader) -> bool {
    let start = reader.scanner.at();
    reader
        .scanner
        .eat_while(|c| !matches!(c, '(' | ')' | '\\' | '"') && !c.is_whitespace());
    let tag: String = reader.scanner.since(start).iter().collect();
    if reader.scanner.eat("(") {
        reader.scanner.eat_past(&format!("){tag}\""));
    }
    true
}

/// A line for the preprocessor.
fn directive(reader: &mut Reader) {
    reader.scanner.skip(1);
    reader.scanner.eat_while(|c| matches!(c, ' ' | '\t'));
    let start = reader.scanner.at();
    reader.scanner.eat_while(is_in_name);
    let name: String = reader.scanner.since(start).iter().collect();
    match name.as_str() {
        // Text without quotes.
        "error" | "warning" | "pragma" => {
            while !matches!(reader.scanner.peek(), None | Some('\n'))
                && !reader.scanner.is_at("//")
                && !reader.scanner.is_at("/*")
            {
                reader.scanner.skip(1);
            }
        }
        "region" | "endregion" => reader.scanner.eat_line(),
        "include" | "include_next" | "import" => {
            reader.scanner.eat_while(|c| matches!(c, ' ' | '\t'));
            if reader.scanner.peek() == Some('<') {
                reader.scanner.eat_while(|c| !matches!(c, '>' | '\n'));
            }
        }
        _ => {}
    }
}

pub(super) fn c_sharp(reader: &mut Reader, c: char) -> bool {
    match c {
        '#' if reader.scanner.is_first_in_line() => directive(reader),
        // Strings with three quotes or more, which can have fewer of them in the text.
        '"' if reader.scanner.is_at("\"\"\"") => {
            let quotes = reader.scanner.eat_while(|c| c == '"');
            while !reader.scanner.is_done() {
                reader.scanner.eat_while(|c| c != '"');
                if reader.scanner.eat_while(|c| c == '"') >= quotes {
                    break;
                }
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn rust(reader: &mut Reader, c: char) -> bool {
    let is_raw = c == 'r' || matches!(c, 'b' | 'c') && reader.scanner.peek_after(1) == Some('r');
    if c == '\'' {
        return character(reader);
    }
    if !is_raw {
        return false;
    }

    let start = reader.scanner.at();
    reader.scanner.skip(if c == 'r' { 1 } else { 2 });
    if marked(reader, '#', '"', '"') {
        return true;
    }
    // A name such as `r#type`.
    if c == 'r' && reader.scanner.eat("#") && reader.scanner.eat_while(is_in_name) > 0 {
        reader.found.names.push(reader.scanner.range(start));
        return true;
    }
    reader.scanner.go_to(start);
    false
}

pub(super) fn swift(reader: &mut Reader, c: char) -> bool {
    if c == '#' && !marked(reader, '#', '"', '"') {
        reader.scanner.eat_while(|c| c == '#');
    }
    c == '#'
}

pub(super) fn scala(reader: &mut Reader, c: char) -> bool {
    const TEXT: Quote = escaped("\"", "\"").code("${", '}');
    const LINES: Quote = raw("\"\"\"", "\"\"\"").lines().code("${", '}');
    match c {
        '\'' => return character(reader),
        // With a name before it, a string can have code in it.
        '"' if reader.scanner.previous().is_some_and(is_in_name) => {
            let is_long = reader.scanner.is_at("\"\"\"");
            reader.string(if is_long { &LINES } else { &TEXT });
        }
        _ => return false,
    }
    true
}

pub(super) fn groovy(reader: &mut Reader, c: char) -> bool {
    match c {
        '/' if !reader.is_after_value
            && !matches!(reader.scanner.peek_after(1), Some('/' | '*')) =>
        {
            reader.string(&escaped("/", "/").code("${", '}'));
        }
        '$' if !reader.is_after_value && reader.scanner.is_at("$/") => {
            reader.string(&raw("$/", "/$").escape('$').lines());
        }
        _ => return doubled_sign(reader, c),
    }
    true
}

/// Read `++` or `--` after a value, which is a value again.
pub(super) fn doubled_sign(reader: &mut Reader, c: char) -> bool {
    let is_sign = matches!(c, '+' | '-') && reader.is_after_value;
    let found = is_sign && reader.scanner.peek_after(1) == Some(c);
    if found {
        reader.scanner.skip(2);
    }
    found
}

pub(super) fn lua(reader: &mut Reader, c: char) -> bool {
    match c {
        '-' if reader.scanner.is_at("--[") => {
            let start = reader.scanner.at();
            reader.scanner.skip(3);
            if !marked_brackets(reader) {
                reader.scanner.eat_line();
            }
            reader.found.comments.push(reader.scanner.range(start));
            true
        }
        '[' => {
            reader.scanner.skip(1);
            marked_brackets(reader);
            true
        }
        _ => false,
    }
}

/// The rest of a text such as `[==[text]==]`, after its first bracket.
fn marked_brackets(reader: &mut Reader) -> bool {
    let start = reader.scanner.at();
    let marks = reader.scanner.eat_while(|c| c == '=');
    let found = reader.scanner.eat("[");
    if found {
        reader.scanner.eat_past(&format!("]{}]", "=".repeat(marks)));
    } else {
        reader.scanner.go_to(start);
    }
    found
}

pub(super) fn cmake(reader: &mut Reader, c: char) -> bool {
    match c {
        '#' => {
            let start = reader.scanner.at();
            reader.scanner.skip(1);
            if !(reader.scanner.eat("[") && marked_brackets(reader)) {
                reader.scanner.eat_line();
            }
            reader.found.comments.push(reader.scanner.range(start));
        }
        '[' => {
            reader.scanner.skip(1);
            marked_brackets(reader);
        }
        '\\' => reader.scanner.skip(2),
        // Only commands are names.
        _ if is_in_name(c) => {
            let start = reader.scanner.at();
            reader.scanner.eat_while(is_in_name);
            let range = reader.scanner.range(start);
            reader.scanner.eat_while(|c| matches!(c, ' ' | '\t'));
            if reader.scanner.peek() == Some('(') {
                reader.add_name(range);
            }
        }
        _ => return false,
    }
    true
}

/// Read the name of a class or a module, which is not in the names.
fn constant(reader: &mut Reader) {
    reader.scanner.eat_while(is_in_name);
    reader.is_after_value = true;
}

pub(super) fn zig(reader: &mut Reader, c: char) -> bool {
    let is_text = c == '\\' && reader.scanner.is_at("\\\\");
    if is_text {
        reader.scanner.eat_line();
    }
    is_text
}

pub(super) fn haskell(reader: &mut Reader, c: char) -> bool {
    let is_symbol = |c: char| c.is_ascii_punctuation() && !"_'\"()[]{},;`".contains(c);
    match c {
        '\'' => return character(reader),
        '#' if reader.scanner.is_at_line_start() => reader.scanner.eat_line(),
        '{' if reader.scanner.eat("{-#") => {
            reader.scanner.eat_past("#-}");
        }
        '[' => {
            // Text for another reader, such as `[sql|text|]`.
            let start = reader.scanner.at();
            reader.scanner.skip(1);
            reader.scanner.eat_while(|c| is_in_name(c) || c == '.');
            let is_text = reader.scanner.at() > start + 1 && reader.scanner.peek() == Some('|');
            reader.scanner.go_to(start);
            if is_text {
                reader.string(&raw("[", "|]").lines());
            } else {
                reader.scanner.skip(1);
            }
        }
        _ if is_symbol(c) => {
            let start = reader.scanner.at();
            reader.scanner.eat_while(is_symbol);
            let operator = reader.scanner.since(start);
            if operator.len() > 1 && operator.iter().all(|c| *c == '-') {
                reader.scanner.eat_line();
                reader.found.comments.push(reader.scanner.range(start));
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn nix(reader: &mut Reader, c: char) -> bool {
    if c != '\'' || !reader.scanner.eat("''") {
        return false;
    }
    while let Some(c) = reader.scanner.peek() {
        if reader.scanner.eat("''") {
            // Two quotes also take the meaning from what comes next.
            match reader.scanner.peek() {
                Some('\'' | '$') => reader.scanner.skip(1),
                Some('\\') => reader.scanner.skip(2),
                _ => break,
            }
        } else if c == '$' && reader.scanner.is_at("${") && reader.depth < super::MAX_DEPTH {
            reader.scanner.skip(2);
            reader.depth += 1;
            reader.code(Some('}'));
            reader.depth -= 1;
        } else {
            reader.scanner.skip(1);
        }
    }
    true
}

pub(super) fn hcl(reader: &mut Reader, c: char) -> bool {
    c == '<' && reader.scanner.is_at("<<") && here_document(reader, 2, "-", true)
}

pub(super) fn shell(reader: &mut Reader, c: char) -> bool {
    match c {
        '\\' => reader.scanner.skip(2),
        // Inside a word, a hash is a part of it.
        '#' => {
            let is_comment = reader
                .scanner
                .previous()
                .is_none_or(|c| c.is_whitespace() || ";&|(".contains(c));
            if is_comment {
                return false;
            }
            reader.scanner.skip(1);
        }
        '(' => {
            let is_arithmetic = match reader.scanner.previous() {
                Some('(') => true,
                Some('$') => false,
                _ => is_in_arithmetic(reader),
            };
            let inside = if is_arithmetic {
                Inside::Arithmetic
            } else {
                Inside::Value
            };
            reader.open.push((c, inside));
            return false;
        }
        '[' if reader
            .scanner
            .previous()
            .is_some_and(|c| is_in_name(c) || c == '$') =>
        {
            index(reader);
        }
        '<' if reader.scanner.eat("<<<") => {}
        '<' if reader.scanner.is_at("<<") && !is_in_arithmetic(reader) => {
            reader.scanner.skip(2);
            let is_indented = reader.scanner.eat("-");
            reader.scanner.eat_while(|c| matches!(c, ' ' | '\t'));
            if let Some(end) = shell_word(reader) {
                reader.here_documents.push_back(HereDocument {
                    end,
                    is_indented,
                    has_code_after: false,
                });
            }
        }
        _ => return false,
    }
    true
}

/// Read a word such as `EOF`, `"a b"` or `\EOF`, without its quotes and backslashes.
fn shell_word(reader: &mut Reader) -> Option<Vec<char>> {
    let mut word = None;
    while let Some(c) = reader.scanner.peek() {
        // A hash is a part of the word, but at its start, it starts a comment.
        if c.is_whitespace() || ";&|<>()".contains(c) || c == '#' && word.is_none() {
            break;
        }
        reader.scanner.skip(1);
        let start = reader.scanner.at();
        let word = word.get_or_insert_with(Vec::new);
        match c {
            '"' | '\'' => {
                reader
                    .scanner
                    .eat_while(|other| other != c && other != '\n');
                word.extend(reader.scanner.since(start));
                reader.scanner.eat(if c == '"' { "\"" } else { "'" });
            }
            '\\' if reader.scanner.peek().is_some_and(|c| !c.is_whitespace()) => {
                reader.scanner.skip(1);
                word.extend(reader.scanner.since(start));
            }
            _ => word.push(c),
        }
    }
    word
}

/// Whether the cursor is in arithmetic, such as in `$((1 << 2))`, so that `<<` moves bits.
fn is_in_arithmetic(reader: &Reader) -> bool {
    matches!(reader.open.last(), Some((_, Inside::Arithmetic)))
}

/// Read a place in an array, such as `[1 << 2]`. Where its end is not in this line, only go past the
/// start.
fn index(reader: &mut Reader) {
    let start = reader.scanner.at();
    reader.scanner.skip(1);
    if reader.is_unclosed("[", start) {
        return;
    }

    let comments = reader.found.comments.len();
    let mut depth = 1;
    while let Some(c) = reader.scanner.peek().filter(|c| *c != '\n') {
        if reader.any_string() {
            continue;
        }
        reader.scanner.skip(if c == '\\' { 2 } else { 1 });
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return;
        }
    }
    reader.set_unclosed("[");
    reader.found.comments.truncate(comments);
    reader.scanner.go_to(start + 1);
}

/// Read the start of a text that comes after this line, such as `<<-"END"`.
fn here_document(reader: &mut Reader, arrows: usize, marks: &str, is_indented: bool) -> bool {
    let start = reader.scanner.at();
    reader.scanner.skip(arrows);
    let is_marked = reader.scanner.eat_while(|c| marks.contains(c)) > 0;
    reader.scanner.eat_while(|c| matches!(c, ' ' | '\t'));

    let quote = reader.scanner.peek().filter(|c| matches!(c, '"' | '\''));
    reader.scanner.skip(usize::from(quote.is_some()));
    let word = reader.scanner.at();
    match quote {
        Some(quote) => reader.scanner.eat_while(|c| c != quote && c != '\n'),
        None if reader.scanner.peek().is_some_and(|c| !c.is_numeric()) => {
            reader.scanner.eat_while(|c| is_in_name(c) || c == '-')
        }
        None => 0,
    };
    let end = reader.scanner.since(word).to_vec();
    reader.scanner.skip(usize::from(quote.is_some()));

    if end.is_empty() {
        reader.scanner.go_to(start + arrows);
    } else {
        reader.here_documents.push_back(HereDocument {
            end,
            is_indented: is_indented || is_marked,
            has_code_after: arrows == 3,
        });
    }
    true
}

pub(super) fn power_shell(reader: &mut Reader, c: char) -> bool {
    match c {
        '`' => reader.scanner.skip(2),
        // Inside a word, a hash is a part of it.
        '#' if reader.scanner.previous().is_some_and(is_in_name) => reader.scanner.skip(1),
        // Only types are names.
        '[' => {
            reader.scanner.skip(1);
            loop {
                let start = reader.scanner.at();
                if reader.scanner.eat_while(is_in_name) == 0 {
                    break;
                }
                if !reader.scanner.source()[start].is_numeric() {
                    reader.found.names.push(reader.scanner.range(start));
                }
                if !reader.scanner.eat(".") {
                    break;
                }
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn php(reader: &mut Reader, c: char) -> bool {
    // Everything outside of the tags is another language.
    if reader.scanner.is_at_start() || reader.scanner.eat("?>") {
        return reader.scanner.eat_past("<?") || reader.scanner.at() > 0;
    }
    match c {
        '#' if reader.scanner.is_at("#[") => reader.scanner.skip(2),
        '#' | '/' if c == '#' || reader.scanner.is_at("//") => {
            let start = reader.scanner.at();
            while !matches!(reader.scanner.peek(), None | Some('\n')) && !reader.scanner.is_at("?>")
            {
                reader.scanner.skip(1);
            }
            reader.found.comments.push(reader.scanner.range(start));
        }
        '<' if reader.scanner.is_at("<<<") => return here_document(reader, 3, "", true),
        _ => return false,
    }
    true
}

pub(super) fn ruby(reader: &mut Reader, c: char) -> bool {
    let previous = reader.scanner.previous();
    let next = reader.scanner.peek_after(1);
    // An operator would have a space after it, or none before it.
    let can_be_text = !reader.is_after_value
        || previous.is_some_and(char::is_whitespace)
            && next.is_some_and(|c| !c.is_whitespace() && c != '=');

    match c {
        '=' if reader.scanner.is_at_line_start() && reader.scanner.is_at("=begin") => {
            let start = reader.scanner.at();
            reader.scanner.eat_past("\n=end");
            reader.found.comments.push(reader.scanner.range(start));
            reader.scanner.eat_line();
        }
        '_' if reader.scanner.is_at_line_start() && reader.scanner.is_at("__END__") => {
            reader.scanner.go_to(reader.scanner.source().len());
        }
        '/' if can_be_text => reader.string(&escaped("/", "/").lines().code("#{", '}')),
        '%' if can_be_text => {
            let kind = usize::from(next.is_some_and(|c| "qQwWiIrsx".contains(c)));
            return delimited(reader, 1 + kind);
        }
        // Characters such as `?#`, and global variables such as `$"`.
        '?' if !reader.is_after_value => reader.scanner.skip(2),
        '$' if next.is_some_and(|c| c.is_ascii_punctuation()) => reader.scanner.skip(2),
        // Symbols, and variables of objects, are no names.
        ':' | '@' if next.is_some_and(is_in_name) => {
            reader.scanner.skip(1);
            reader.scanner.eat_while(is_in_name);
            reader.is_after_value = true;
        }
        '<' if reader.scanner.is_at("<<") => {
            let is_text = match reader.scanner.peek_after(2) {
                Some('~' | '-') => reader
                    .scanner
                    .peek_after(3)
                    .is_some_and(|c| is_in_name(c) || matches!(c, '"' | '\'')),
                Some(c) => c.is_uppercase() && can_be_text,
                None => false,
            };
            if !is_text {
                return false;
            }
            return here_document(reader, 2, "~-", false);
        }
        _ if c.is_uppercase() => constant(reader),
        _ => return false,
    }
    true
}

pub(super) fn elixir(reader: &mut Reader, c: char) -> bool {
    match c {
        // Text such as `~r/text/`.
        '~' if reader
            .scanner
            .peek_after(1)
            .is_some_and(char::is_alphabetic) =>
        {
            let start = reader.scanner.at();
            reader.scanner.skip(1);
            let letters = reader.scanner.eat_while(char::is_alphanumeric);
            for quotes in ["\"\"\"", "'''"] {
                if reader.scanner.eat(quotes) {
                    reader.scanner.eat_past(quotes);
                    return true;
                }
            }
            reader.scanner.go_to(start);
            return delimited(reader, 1 + letters);
        }
        '?' if !reader.is_after_value => {
            let is_escaped = reader.scanner.peek_after(1) == Some('\\');
            reader.scanner.skip(if is_escaped { 3 } else { 2 });
        }
        ':' if reader.scanner.peek_after(1).is_some_and(is_in_name) => {
            reader.scanner.skip(1);
            reader.scanner.eat_while(is_in_name);
        }
        _ if c.is_uppercase() => constant(reader),
        _ => return false,
    }
    true
}

/// Read text between two characters of its own choice, after a tag with a number of characters.
fn delimited(reader: &mut Reader, tag: usize) -> bool {
    let Some(open) = reader.scanner.peek_after(tag) else {
        return false;
    };
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        '|' | '/' | '!' | '"' | '\'' => open,
        _ => return false,
    };

    reader.scanner.skip(tag + 1);
    let mut depth = 1;
    while let Some(c) = reader.scanner.peek() {
        reader.scanner.skip(if c == '\\' { 2 } else { 1 });
        if c == close {
            depth -= 1;
            if depth == 0 {
                break;
            }
        } else if c == open {
            depth += 1;
        }
    }
    reader.is_after_value = true;
    true
}

pub(super) fn r(reader: &mut Reader, c: char) -> bool {
    let is_raw = matches!(c, 'r' | 'R') && matches!(reader.scanner.peek_after(1), Some('"' | '\''));
    if !is_raw {
        return false;
    }

    // Text such as `r"--(text)--"`.
    let start = reader.scanner.at();
    let quote = reader.scanner.peek_after(1).unwrap_or('"');
    reader.scanner.skip(2);
    let dashes = "-".repeat(reader.scanner.eat_while(|c| c == '-'));
    let close = match reader.scanner.peek() {
        Some('(') => ')',
        Some('[') => ']',
        Some('{') => '}',
        _ => {
            reader.scanner.go_to(start + 1);
            return true;
        }
    };
    reader.scanner.eat_past(&format!("{close}{dashes}{quote}"));
    reader.is_after_value = true;
    true
}

pub(super) fn clojure(reader: &mut Reader, c: char) -> bool {
    let is_character = c == '\\';
    if is_character {
        reader.scanner.skip(2);
    }
    is_character
}
