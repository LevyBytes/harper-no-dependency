//! Scanners for block starts and inline constructs. Each takes bytes that start where the
//! construct would start and reports how much it covers.

use crate::chars::{is_ascii_punctuation, is_ascii_whitespace, is_space_or_tab};

/// The column alignment of a table column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    None,
    Left,
    Center,
    Right,
}

/// The end of the line: the index of the first `\r` or `\n`, or the length.
pub fn line_end(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .unwrap_or(bytes.len())
}

pub fn is_blank(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| is_space_or_tab(b))
}

fn trim_end_ws(bytes: &[u8]) -> usize {
    bytes.len()
        - bytes
            .iter()
            .rev()
            .take_while(|&&b| is_space_or_tab(b))
            .count()
}

/// An ATX heading: level, and the content's start and end within `line`.
pub fn atx_heading(line: &[u8]) -> Option<(u8, usize, usize)> {
    let level = line.iter().take_while(|&&b| b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    if line.get(level).is_some_and(|&b| !is_space_or_tab(b)) {
        return None;
    }
    let mut start = level;
    while line.get(start).is_some_and(|&b| is_space_or_tab(b)) {
        start += 1;
    }
    let mut end = trim_end_ws(line).max(start);
    // An optional closing sequence of `#`, preceded by a space or tab, or making up the content.
    let hashes = line[start..end]
        .iter()
        .rev()
        .take_while(|&&b| b == b'#')
        .count();
    if hashes > 0 {
        let before = end - hashes;
        if before == start {
            end = start;
        } else if is_space_or_tab(line[before - 1]) {
            end = trim_end_ws(&line[..before]).max(start);
        }
    }
    Some((level as u8, start, end))
}

/// A code fence: its character, its length and where the info string starts.
pub fn code_fence(line: &[u8]) -> Option<(u8, usize)> {
    let c = *line.first()?;
    if c != b'`' && c != b'~' {
        return None;
    }
    let len = line.iter().take_while(|&&b| b == c).count();
    if len < 3 {
        return None;
    }
    if c == b'`' && line[len..].contains(&b'`') {
        return None;
    }
    Some((c, len))
}

/// Whether `line` (after up to three spaces) closes a fence of `c` at least `len` long.
pub fn closing_fence(line: &[u8], c: u8, len: usize) -> bool {
    let run = line.iter().take_while(|&&b| b == c).count();
    run >= len && is_blank(&line[run..])
}

/// A thematic break: three or more of the same marker alone on a line. When there is none, the
/// error is the first place after the start of the line where one could still start.
pub fn thematic_break(line: &[u8]) -> Result<(), usize> {
    let c = match line.first() {
        Some(&c @ (b'*' | b'-' | b'_')) => c,
        _ => return Err(1),
    };
    let mut count = 0;
    for (i, &b) in line.iter().enumerate() {
        if b == c {
            count += 1;
        } else if !is_space_or_tab(b) {
            return Err(i);
        }
    }
    if count >= 3 { Ok(()) } else { Err(line.len()) }
}

/// A setext heading underline, giving the level.
pub fn setext_underline(line: &[u8]) -> Option<u8> {
    let c = *line.first()?;
    let level = match c {
        b'=' => 1,
        b'-' => 2,
        _ => return None,
    };
    let run = line.iter().take_while(|&&b| b == c).count();
    is_blank(&line[run..]).then_some(level)
}

/// A list marker: its ordered start number, its delimiter or bullet character, and its width.
pub fn list_marker(line: &[u8]) -> Option<(Option<u64>, u8, usize)> {
    let c = *line.first()?;
    let (start, delim, width) = if matches!(c, b'-' | b'+' | b'*') {
        (None, c, 1)
    } else {
        let digits = line.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 || digits > 9 {
            return None;
        }
        let delim = *line.get(digits)?;
        if delim != b'.' && delim != b')' {
            return None;
        }
        let number = std::str::from_utf8(&line[..digits]).ok()?.parse().ok()?;
        (Some(number), delim, digits + 1)
    };
    match line.get(width) {
        None => Some((start, delim, width)),
        Some(&b) if is_space_or_tab(b) || b == b'\n' || b == b'\r' => Some((start, delim, width)),
        _ => None,
    }
}

const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

const RAW_TAGS: &[&str] = &["pre", "script", "style", "textarea"];

fn starts_with_ignore_case(bytes: &[u8], prefix: &str) -> bool {
    bytes.len() >= prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

fn tag_name_len(bytes: &[u8]) -> usize {
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) {
        return 0;
    }
    bytes
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric() || **b == b'-')
        .count()
}

/// The kind (1 to 7) of an HTML block that starts this line, if any.
pub fn html_block_start(line: &[u8], can_interrupt_paragraph: bool) -> Option<u8> {
    if line.first() != Some(&b'<') {
        return None;
    }
    let rest = &line[1..];
    if starts_with_ignore_case(rest, "!--") {
        return Some(2);
    }
    if rest.first() == Some(&b'?') {
        return Some(3);
    }
    if starts_with_ignore_case(rest, "![CDATA[") {
        return Some(5);
    }
    if rest.first() == Some(&b'!') && rest.get(1).is_some_and(u8::is_ascii_alphabetic) {
        return Some(4);
    }

    let closing = rest.first() == Some(&b'/');
    let name_start = usize::from(closing);
    let name_len = tag_name_len(&rest[name_start..]);
    let name = &rest[name_start..name_start + name_len];
    let after = rest.get(name_start + name_len).copied();

    if !closing
        && RAW_TAGS
            .iter()
            .any(|tag| name.eq_ignore_ascii_case(tag.as_bytes()))
        && after.is_none_or(|b| is_ascii_whitespace(b) || b == b'>')
    {
        return Some(1);
    }
    if name_len > 0
        && BLOCK_TAGS
            .iter()
            .any(|tag| name.eq_ignore_ascii_case(tag.as_bytes()))
        && (after.is_none_or(|b| is_ascii_whitespace(b) || b == b'>')
            || rest[name_start + name_len..].starts_with(b"/>"))
    {
        return Some(6);
    }
    if !can_interrupt_paragraph
        && !RAW_TAGS
            .iter()
            .any(|tag| name.eq_ignore_ascii_case(tag.as_bytes()))
    {
        let end = line_end(line);
        let tag = if closing {
            closing_tag(&line[..end], 0)
        } else {
            open_tag(&line[..end], 0)
        };
        if let Some(tag_end) = tag
            && is_blank(&line[tag_end..end])
        {
            return Some(7);
        }
    }
    None
}

/// Whether this line ends an HTML block of the given kind.
pub fn html_block_end(kind: u8, line: &[u8]) -> bool {
    let contains = |needle: &[u8]| line.windows(needle.len()).any(|w| w == needle);
    let contains_ignore_case = |needle: &str| {
        line.windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
    };
    match kind {
        1 => RAW_TAGS
            .iter()
            .any(|tag| contains_ignore_case(&format!("</{tag}>"))),
        2 => contains(b"-->"),
        3 => contains(b"?>"),
        4 => contains(b">"),
        5 => contains(b"]]>"),
        _ => false,
    }
}

/// A table delimiter row, giving the alignment of each column.
pub fn table_delimiter_row(line: &[u8]) -> Option<Vec<Alignment>> {
    let end = trim_end_ws(&line[..line_end(line)]);
    let line = &line[..end];
    let mut i = 0;
    let mut found_pipe = false;
    if line.first() == Some(&b'|') {
        i = 1;
        found_pipe = true;
    }
    let mut columns = Vec::new();
    let mut column_start = true;
    let mut alignment = Alignment::None;
    let mut hyphen_in_column = false;
    // A cell is an optional colon, hyphens, then an optional colon that closes it.
    let mut closed = false;
    let mut any_hyphen = false;
    while i < line.len() {
        match line[i] {
            b' ' | b'\t' => {}
            b':' if closed => return None,
            b':' if hyphen_in_column => {
                alignment = match alignment {
                    Alignment::Left => Alignment::Center,
                    _ => Alignment::Right,
                };
                closed = true;
                column_start = false;
            }
            b':' => {
                if alignment != Alignment::None {
                    return None;
                }
                alignment = Alignment::Left;
                column_start = false;
            }
            b'-' if closed => return None,
            b'-' => {
                column_start = false;
                hyphen_in_column = true;
                any_hyphen = true;
            }
            b'|' => {
                if !hyphen_in_column {
                    return None;
                }
                columns.push(alignment);
                found_pipe = true;
                column_start = true;
                alignment = Alignment::None;
                hyphen_in_column = false;
                closed = false;
            }
            _ => return None,
        }
        i += 1;
    }
    if !column_start {
        if !hyphen_in_column {
            return None;
        }
        columns.push(alignment);
    }
    (found_pipe && any_hyphen && !columns.is_empty()).then_some(columns)
}

/// A footnote definition start `[^label]:`, giving the label and the bytes covered.
pub fn footnote_definition(line: &[u8]) -> Option<(String, usize)> {
    if !line.starts_with(b"[^") {
        return None;
    }
    let label_len = line[2..]
        .iter()
        .take_while(|&&b| b != b']' && !is_ascii_whitespace(b))
        .count();
    if label_len == 0
        || line.get(2 + label_len) != Some(&b']')
        || line.get(3 + label_len) != Some(&b':')
    {
        return None;
    }
    let label = String::from_utf8_lossy(&line[2..2 + label_len]).into_owned();
    Some((label, 4 + label_len))
}

/// Skips spaces, tabs and at most one line ending. Returns the new index, or `None` if a
/// second line ending was met.
fn skip_space_one_newline(bytes: &[u8], mut i: usize) -> usize {
    while bytes.get(i).is_some_and(|&b| is_space_or_tab(b)) {
        i += 1;
    }
    if bytes.get(i) == Some(&b'\n') {
        i += 1;
        while bytes.get(i).is_some_and(|&b| is_space_or_tab(b)) {
            i += 1;
        }
    }
    i
}

fn attribute(bytes: &[u8], mut i: usize) -> Option<usize> {
    let name_ok = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b':';
    if !bytes.get(i).is_some_and(|&b| name_ok(b)) {
        return None;
    }
    i += 1;
    while bytes
        .get(i)
        .is_some_and(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
    {
        i += 1;
    }
    // Optional value.
    let mut j = i;
    while bytes.get(j).is_some_and(|&b| is_ascii_whitespace(b)) {
        j += 1;
    }
    if bytes.get(j) != Some(&b'=') {
        return Some(i);
    }
    j += 1;
    while bytes.get(j).is_some_and(|&b| is_ascii_whitespace(b)) {
        j += 1;
    }
    match bytes.get(j)? {
        &q @ (b'"' | b'\'') => {
            let close = bytes[j + 1..].iter().position(|&b| b == q)?;
            Some(j + 1 + close + 1)
        }
        _ => {
            let len = bytes[j..]
                .iter()
                .take_while(|&&b| !is_ascii_whitespace(b) && !b"\"'=<>`".contains(&b))
                .count();
            (len > 0).then_some(j + len)
        }
    }
}

/// An open tag starting at `i` (at `<`), returning the index after it.
pub fn open_tag(bytes: &[u8], i: usize) -> Option<usize> {
    let name = tag_name_len(&bytes[i + 1..]);
    if name == 0 {
        return None;
    }
    let mut j = i + 1 + name;
    loop {
        let ws_start = j;
        while bytes.get(j).is_some_and(|&b| is_ascii_whitespace(b)) {
            j += 1;
        }
        match bytes.get(j) {
            Some(b'>') => return Some(j + 1),
            Some(b'/') => return (bytes.get(j + 1) == Some(&b'>')).then_some(j + 2),
            Some(_) if j > ws_start => j = attribute(bytes, j)?,
            _ => return None,
        }
    }
}

/// A closing tag starting at `i` (at `<`), returning the index after it.
pub fn closing_tag(bytes: &[u8], i: usize) -> Option<usize> {
    if bytes.get(i + 1) != Some(&b'/') {
        return None;
    }
    let name = tag_name_len(&bytes[i + 2..]);
    if name == 0 {
        return None;
    }
    let mut j = i + 2 + name;
    while bytes.get(j).is_some_and(|&b| is_ascii_whitespace(b)) {
        j += 1;
    }
    (bytes.get(j) == Some(&b'>')).then_some(j + 1)
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    bytes
        .get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| from + p)
}

/// Where the search for each HTML terminator (`-->`, `?>`, `]]>` and `>` after a
/// declaration) has already failed in a text. A terminator missing from a position on is
/// missing from every later position, so a later opener of the same kind needs no search.
pub struct HtmlMisses([usize; 4]);

impl Default for HtmlMisses {
    fn default() -> Self {
        Self([usize::MAX; 4])
    }
}

impl HtmlMisses {
    fn find(&mut self, kind: usize, bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
        if from >= self.0[kind] {
            return None;
        }
        let found = find(bytes, from, needle);
        if found.is_none() {
            self.0[kind] = from;
        }
        found
    }
}

/// Raw inline HTML starting at `i` (at `<`), returning the index after it.
pub fn inline_html(bytes: &[u8], i: usize, misses: &mut HtmlMisses) -> Option<usize> {
    let rest = &bytes[i..];
    if rest.starts_with(b"<!--") {
        if rest.starts_with(b"<!-->") {
            return Some(i + 5);
        }
        if rest.starts_with(b"<!--->") {
            return Some(i + 6);
        }
        return misses.find(0, bytes, i + 4, b"-->").map(|p| p + 3);
    }
    if rest.starts_with(b"<?") {
        return misses.find(1, bytes, i + 2, b"?>").map(|p| p + 2);
    }
    if rest.starts_with(b"<![CDATA[") {
        return misses.find(2, bytes, i + 9, b"]]>").map(|p| p + 3);
    }
    if rest.starts_with(b"<!") && rest.get(2).is_some_and(u8::is_ascii_alphabetic) {
        return misses.find(3, bytes, i + 2, b">").map(|p| p + 1);
    }
    open_tag(bytes, i).or_else(|| closing_tag(bytes, i))
}

/// An autolink starting at `i` (at `<`), returning the index after it.
pub fn autolink(bytes: &[u8], i: usize) -> Option<usize> {
    let rest = &bytes[i + 1..];
    // URI autolink: a scheme of 2 to 32 characters, a colon, then no spaces, `<` or `>`.
    let scheme = if rest.first().is_some_and(u8::is_ascii_alphabetic) {
        rest.iter()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
            .count()
    } else {
        0
    };
    if (2..=32).contains(&scheme) && rest.get(scheme) == Some(&b':') {
        let body = rest[scheme + 1..]
            .iter()
            .take_while(|&&b| b > b' ' && b != b'<' && b != b'>' && b != 0x7f)
            .count();
        if rest.get(scheme + 1 + body) == Some(&b'>') {
            return Some(i + 1 + scheme + 1 + body + 1);
        }
    }
    // Email autolink.
    let local = rest
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(b))
        .count();
    if local == 0 || rest.get(local) != Some(&b'@') {
        return None;
    }
    let mut j = local + 1;
    loop {
        let label = rest[j..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'-')
            .count();
        if label == 0 || label > 63 || rest[j] == b'-' || rest[j + label - 1] == b'-' {
            return None;
        }
        j += label;
        match rest.get(j) {
            Some(b'.') => j += 1,
            Some(b'>') => return Some(i + 1 + j + 1),
            _ => return None,
        }
    }
}

/// A link destination starting at `i`, returning the index after it.
pub fn link_destination(bytes: &[u8], i: usize) -> Option<usize> {
    if bytes.get(i) == Some(&b'<') {
        let mut j = i + 1;
        loop {
            match *bytes.get(j)? {
                b'>' => return Some(j + 1),
                b'<' | b'\n' | b'\r' => return None,
                b'\\' if bytes.get(j + 1).is_some_and(|&b| is_ascii_punctuation(b)) => j += 2,
                _ => j += 1,
            }
        }
    }
    let mut j = i;
    let mut depth = 0usize;
    while let Some(&b) = bytes.get(j) {
        match b {
            b'\\' if bytes.get(j + 1).is_some_and(|&n| is_ascii_punctuation(n)) => {
                j += 2;
                continue;
            }
            b'(' => {
                depth += 1;
                if depth > 32 {
                    return None;
                }
            }
            b')' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            _ if b <= b' ' || b == 0x7f => break,
            _ => {}
        }
        j += 1;
    }
    (j > i && depth == 0).then_some(j)
}

/// A link title starting at `i`, returning the index after it.
pub fn link_title(bytes: &[u8], i: usize) -> Option<usize> {
    let close = match *bytes.get(i)? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let mut j = i + 1;
    let mut line_start = false;
    while let Some(&b) = bytes.get(j) {
        if b == close {
            return Some(j + 1);
        }
        match b {
            b'\\' if bytes.get(j + 1).is_some_and(|&n| is_ascii_punctuation(n)) => {
                j += 2;
                line_start = false;
                continue;
            }
            b'(' if close == b')' => return None,
            b'\n' => {
                // A blank line ends the title.
                if line_start {
                    return None;
                }
                line_start = true;
            }
            b' ' | b'\t' => {}
            _ => line_start = false,
        }
        j += 1;
    }
    None
}

/// A link label `[...]` starting at `i`, returning the index after it and the label's text.
pub fn link_label(bytes: &[u8], i: usize) -> Option<(usize, &[u8])> {
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    let mut j = i + 1;
    let mut non_blank = false;
    // The limit is 999 characters; counting as it goes stops an overlong label early.
    let mut chars = 0usize;
    while let Some(&b) = bytes.get(j) {
        match b {
            b']' => {
                let inner = &bytes[i + 1..j];
                return non_blank.then_some((j + 1, inner));
            }
            b'[' => return None,
            b'\\' if bytes.get(j + 1).is_some_and(|&n| is_ascii_punctuation(n)) => {
                non_blank = true;
                j += 2;
                chars += 2;
                if chars > 999 {
                    return None;
                }
                continue;
            }
            _ if !is_ascii_whitespace(b) => non_blank = true,
            _ => {}
        }
        // UTF-8 continuation bytes do not start a character.
        if b & 0xc0 != 0x80 {
            chars += 1;
            if chars > 999 {
                return None;
            }
        }
        j += 1;
    }
    None
}

/// Normalizes a link label for matching: case folded, with whitespace runs collapsed.
pub fn normalize_label(label: &[u8]) -> String {
    let text = String::from_utf8_lossy(label);
    let mut out = String::with_capacity(text.len());
    for word in text
        .split(|c: char| c.is_ascii_whitespace())
        .filter(|w| !w.is_empty())
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out.to_uppercase().to_lowercase()
}

/// A byte range, start and end.
pub type Span = (usize, usize);

/// An inline link's `(destination "title")` starting at `i` (at `(`), returning the index
/// after the closing parenthesis and the destination and title ranges.
pub fn inline_link_tail(bytes: &[u8], i: usize) -> Option<(usize, Span, Option<Span>)> {
    if bytes.get(i) != Some(&b'(') {
        return None;
    }
    let mut j = skip_space_one_newline(bytes, i + 1);
    if bytes.get(j) == Some(&b')') {
        return Some((j + 1, (j, j), None));
    }
    let dest_start = j;
    j = link_destination(bytes, j)?;
    let dest = (dest_start, j);
    let after_dest = j;
    j = skip_space_one_newline(bytes, j);
    let mut title = None;
    if j > after_dest
        && let Some(end) = link_title(bytes, j)
    {
        title = Some((j, end));
        j = skip_space_one_newline(bytes, end);
    }
    (bytes.get(j) == Some(&b')')).then_some((j + 1, dest, title))
}

/// A link reference definition at the start of `bytes`: the index after it, the label, and
/// the destination and title ranges.
pub fn reference_definition(bytes: &[u8]) -> Option<(usize, Vec<u8>, Span, Option<Span>)> {
    let (label_end, label) = link_label(bytes, 0)?;
    // `[^]` has no footnote label, so it is an ordinary link label.
    if label.len() > 1 && label.first() == Some(&b'^') {
        return None;
    }
    if bytes.get(label_end) != Some(&b':') {
        return None;
    }
    let mut j = skip_space_one_newline(bytes, label_end + 1);
    let dest_start = j;
    j = link_destination(bytes, j)?;
    let dest = (dest_start, j);
    let dest_end = j;

    // The definition may end after the destination, if the rest of that line is blank.
    let line_rest_blank = |from: usize| {
        let end = from + line_end(&bytes[from..]);
        is_blank(&bytes[from..end]).then_some(end)
    };

    let title_start = skip_space_one_newline(bytes, dest_end);
    if title_start > dest_end
        && let Some(title_end) = link_title(bytes, title_start)
        && let Some(end) = line_rest_blank(title_end)
    {
        return Some((end, label.to_vec(), dest, Some((title_start, title_end))));
    }
    let end = line_rest_blank(dest_end)?;
    Some((end, label.to_vec(), dest, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atx() {
        assert_eq!(atx_heading(b"# Head #"), Some((1, 2, 6)));
        assert_eq!(atx_heading(b"## x ##  "), Some((2, 3, 4)));
        assert_eq!(atx_heading(b"#5 bolt"), None);
        assert_eq!(atx_heading(b"### b#"), Some((3, 4, 6)));
        assert_eq!(atx_heading(b"#"), Some((1, 1, 1)));
        assert_eq!(atx_heading(b"####### x"), None);
    }

    #[test]
    fn markers() {
        assert_eq!(list_marker(b"- x"), Some((None, b'-', 1)));
        assert_eq!(list_marker(b"12) x"), Some((Some(12), b')', 3)));
        assert_eq!(list_marker(b"-x"), None);
        assert_eq!(list_marker(b"1234567890. x"), None);
    }

    #[test]
    fn delimiter_rows() {
        assert_eq!(
            table_delimiter_row(b"|---|:-:|"),
            Some(vec![Alignment::None, Alignment::Center])
        );
        assert_eq!(
            table_delimiter_row(b"--- | ---:"),
            Some(vec![Alignment::None, Alignment::Right])
        );
        assert_eq!(table_delimiter_row(b"---"), None);
        assert_eq!(table_delimiter_row(b"|-||"), None);
    }

    #[test]
    fn inline() {
        assert_eq!(autolink(b"<http://x.y>", 0), Some(12));
        assert_eq!(autolink(b"<a@b.c>", 0), Some(7));
        assert_eq!(autolink(b"<http://x y>", 0), None);
        let html = |b: &[u8]| inline_html(b, 0, &mut HtmlMisses::default());
        assert_eq!(html(b"<b class=\"x\">"), Some(13));
        assert_eq!(html(b"</b >"), Some(5));
        assert_eq!(html(b"<!-- c -->"), Some(10));
        assert_eq!(html(b"<ctrl-g>"), Some(8));
        assert_eq!(html(b"< b>"), None);
        // A failed search is recorded and not repeated; other kinds still match.
        let text = b"<!-- <!-- <? ?> <!x>";
        let mut misses = HtmlMisses::default();
        assert_eq!(inline_html(text, 0, &mut misses), None);
        assert_eq!(misses.0[0], 4);
        assert_eq!(inline_html(text, 5, &mut misses), None);
        assert_eq!(misses.0[0], 4);
        assert_eq!(inline_html(text, 10, &mut misses), Some(15));
        assert_eq!(inline_html(text, 16, &mut misses), Some(20));
        assert_eq!(
            inline_link_tail(b"(http://x \"t\")", 0),
            Some((14, (1, 9), Some((10, 13))))
        );
        assert_eq!(inline_link_tail(b"()", 0), Some((2, (1, 1), None)));
    }

    #[test]
    fn reference_definitions() {
        let (end, label, _, title) = reference_definition(b"[Foo]: /url \"t\"\nrest").unwrap();
        assert_eq!(
            (end, label.as_slice(), title.is_some()),
            (15, b"Foo".as_slice(), true)
        );
        assert!(reference_definition(b"[foo]: /url \"t\" junk").is_none());
        assert_eq!(normalize_label(b"  Foo\n BAR "), "foo bar");
    }
}
