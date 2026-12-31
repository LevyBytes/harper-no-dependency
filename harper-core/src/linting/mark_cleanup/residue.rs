use crate::linting::{Lint, LintKind, Linter, Suggestion};
use crate::{Document, Span};

/// Text that only a chatbot writes. Each is left over from its interface.
const LITERALS: &[&str] = &[
    "attributableIndex",
    "grok_render_citation_card_json",
    "ppl-ai-file-upload",
    ":::writing",
    "[cite_start]",
    "[start_span]",
    "[end_span]",
];

/// Parameters that a chatbot adds to the links it gives.
const LINK_PARAMETERS: &[&str] = &["utm_source=chatgpt.com", "utm_source=openai"];

fn starts_with(source: &[char], at: usize, text: &str) -> Option<usize> {
    let end = at + text.chars().count();
    (source.get(at..end)?.iter().copied().eq(text.chars())).then_some(end)
}

/// The end of a run of digits that starts at `at`, if there is at least one.
fn digits(source: &[char], at: usize) -> Option<usize> {
    let count = source
        .get(at..)?
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    (count > 0).then_some(at + count)
}

/// Whether the character can be part of a name, as in `my_name`.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The start and the end of the leftover at `at`, and whether it can go without loss. The start
/// is `at`, or the mark before it where a parameter of a link goes together with its mark.
fn residue(source: &[char], at: usize, address: Address) -> Option<(usize, usize, bool)> {
    let before = at.checked_sub(1).map(|i| source[i]);

    for literal in LITERALS {
        if let Some(end) = starts_with(source, at, literal) {
            // A name inside a longer name, as in "mygrok_render_citation_card_json", is another name.
            let joined_before =
                literal.starts_with(is_name_char) && before.is_some_and(is_name_char);
            let joined_after = literal.ends_with(is_name_char)
                && source.get(end).copied().is_some_and(is_name_char);
            if !joined_before && !joined_after {
                return Some((at, end, literal.starts_with('[')));
            }
        }
    }

    // "contentReference[oaicite:0]{index=0}", with or without the colons before it. A run of
    // colons is counted from its first one only.
    if before != Some(':') {
        let colons = source[at..].iter().take_while(|c| **c == ':').count();
        if let Some(end) = starts_with(source, at + colons, "contentReference[oaicite:")
            && let Some(end) = digits(source, end)
            && let Some(end) = starts_with(source, end, "]")
        {
            let index = starts_with(source, end, "{index=")
                .and_then(|end| digits(source, end))
                .and_then(|end| starts_with(source, end, "}"));
            return Some((at, index.unwrap_or(end), true));
        }
    }
    if let Some(end) = starts_with(source, at, "oaicite")
        && !before.is_some_and(|c| c.is_alphanumeric() || c == '[')
    {
        return Some((at, end, false));
    }

    // "turn0search0"
    if !before.is_some_and(char::is_alphanumeric)
        && let Some(end) = starts_with(source, at, "turn")
        && let Some(end) = digits(source, end)
        && let Some(end) = ["search", "view", "news", "image", "file"]
            .iter()
            .find_map(|kind| starts_with(source, end, kind))
        && let Some(end) = digits(source, end)
    {
        return Some((at, end, false));
    }

    // "[cite: 1, 2]" and "[span_1]"
    if let Some(end) = starts_with(source, at, "[cite:") {
        let list = source[end..]
            .iter()
            .take_while(|c| c.is_ascii_digit() || **c == ',' || **c == ' ')
            .count();
        if let Some(end) = starts_with(source, end + list, "]") {
            return Some((at, end, list > 0));
        }
    }
    if let Some(end) = starts_with(source, at, "[span_")
        && let Some(end) = digits(source, end)
        && let Some(end) = starts_with(source, end, "]")
    {
        return Some((at, end, true));
    }

    link_parameter(source, at, false, address)
}

/// What came before a place in the address of a link, as far as it decides what a parameter is.
#[derive(Clone, Copy, Default)]
struct Address {
    /// Where the "?" is that starts the query.
    query: Option<usize>,
    /// A "#" came before, so the rest is the fragment.
    fragment: bool,
}

impl Address {
    /// Takes in the character at `at`. An address has no spaces, so one starts a new address.
    fn see(&mut self, c: char, at: usize) {
        match c {
            '?' if self.query.is_none() => self.query = Some(at),
            '#' => self.fragment = true,
            c if c.is_whitespace() => *self = Self::default(),
            _ => {}
        }
    }
}

/// The parameter of a link at `at`, as `residue` gives it. A parameter goes with one mark next to
/// it, so that the link stays well formed: "?utm_source=chatgpt.com" at the end of a link,
/// "utm_source=chatgpt.com&" inside one, and "?utm_source=chatgpt.com&" where nothing follows
/// the "&".
///
/// `encoded` says that the text is the address of a Markdown link, where the "&" between two
/// parameters can be written "&amp;". In other text, "amp;" is part of a name. `address` is what
/// came before `at` in the address: a parameter is removed only in its query, not after "#" and
/// not in the value of another parameter, as in "?next=?utm_source=openai".
fn link_parameter(
    source: &[char],
    at: usize,
    encoded: bool,
    address: Address,
) -> Option<(usize, usize, bool)> {
    const ENCODED: &str = "&amp;";
    let encoded_before = encoded
        && at >= ENCODED.len()
        && starts_with(source, at - ENCODED.len(), ENCODED).is_some();
    let before = if encoded_before {
        Some('&')
    } else {
        at.checked_sub(1).map(|i| source[i])
    };
    let before_length = if encoded_before { ENCODED.len() } else { 1 };
    // What can follow a link in a sentence or in markup.
    let closes = |c: char| c.is_whitespace() || ")]}>\"'<".contains(c);
    let ends_link = |at: usize| match source.get(at).copied() {
        None => true,
        Some(c) if closes(c) || c == '#' => true,
        // The punctuation of the sentence, as in "the page?utm_source=chatgpt.com."
        Some('.' | ',' | ';' | ':' | '!' | '?') => source.get(at + 1).copied().is_none_or(closes),
        Some(_) => false,
    };

    // In "my_utm_source=openai", the parameter has another name.
    if !encoded_before && before.is_some_and(is_name_char) {
        return None;
    }

    for parameter in LINK_PARAMETERS {
        let Some(end) = starts_with(source, at, parameter) else {
            continue;
        };
        let after = source.get(end).copied();
        // A longer value, as in "utm_source=openai+newsletter", is another parameter.
        if after != Some('&') && !ends_link(end) {
            continue;
        }
        let after_end = encoded
            .then(|| starts_with(source, end, ENCODED))
            .flatten()
            .unwrap_or(end + 1);
        let in_query = !address.fragment
            && match before {
                Some('?') => address.query == Some(at - 1),
                _ => address.query.is_some(),
            };
        if !in_query {
            return Some((at, end, false));
        }
        return Some(match (before, after) {
            (Some('?'), Some('&')) if ends_link(after_end) => (at - 1, after_end, true),
            (Some('?' | '&'), Some('&')) => (at, after_end, true),
            (Some('?' | '&'), _) => (at - before_length, end, true),
            _ => (at, end, false),
        });
    }

    None
}

/// The addresses of Markdown links in a stretch of text that no token holds, each as where it
/// starts and ends: "[text](address", "![text](address" and "[name]: address" on a line of its
/// own.
///
/// In a file of code, such text is the code around the comments, which is not Markdown. So a
/// stretch is read only as far as it holds nothing but links and the marks of Markdown: the
/// first other character, such as a letter of code or the quotation mark of a string, ends the
/// reading. The stretch is read once, however many parameters its addresses have.
fn markdown_addresses(source: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut addresses = Vec::new();
    // An address has no spaces, a quotation mark starts its title, and the bracket that closes
    // the link is not part of it.
    let address_end = |start: usize| {
        let mut open = 0usize;
        for (i, c) in source[start..to].iter().enumerate() {
            match c {
                '(' => open += 1,
                ')' if open == 0 => return start + i,
                ')' => open -= 1,
                '"' | '\'' => return start + i,
                c if c.is_whitespace() => return start + i,
                _ => {}
            }
        }
        to
    };
    // Where reading goes on after an address: after its title, if it has one, and the bracket
    // that closes the link. `None` if something else follows the address.
    let after_link = |end: usize| {
        let blanks = |at: usize| {
            at + source[at..to]
                .iter()
                .take_while(|c| matches!(c, ' ' | '\t'))
                .count()
        };
        let mut at = blanks(end);
        if let Some(quote) = source[at..to].first().filter(|c| matches!(c, '"' | '\'')) {
            let length = source[at + 1..to]
                .iter()
                .position(|c| c == quote || *c == '\n')
                .filter(|i| source[at + 1 + i] == *quote);
            match length {
                Some(length) => at = blanks(at + length + 2),
                // The rest of the title is in tokens.
                None => return Some(to),
            }
        }
        match source[at..to].first() {
            None => Some(to),
            Some(')') => Some(at + 1),
            Some(_) => None,
        }
    };

    let mut starts_line = true;
    let mut at = from;

    while at < to {
        let c = source[at];

        if starts_line && let Some(start) = reference_address(source, at, to) {
            addresses.push((start, address_end(start)));
            // The rest of the line is the title.
            at = source[start..to]
                .iter()
                .position(|c| *c == '\n')
                .map_or(to, |i| start + i);
            continue;
        }
        starts_line = c == '\n' || (starts_line && matches!(c, ' ' | '\t'));

        let next = (at + 1 < to).then(|| source[at + 1]);
        let address = match (c, next) {
            (']', Some('(')) => Some(at + 2),
            ('!', Some('[')) => image_address(source, at, to),
            _ => None,
        };
        if let Some(start) = address {
            let end = address_end(start);
            let Some(after) = after_link(end) else {
                break;
            };
            addresses.push((start, end));
            at = after;
            continue;
        }

        if !(c.is_whitespace() || MARKDOWN_MARKS.contains(c)) {
            break;
        }
        at += 1;
    }

    addresses
}

/// Read href values from one complete opening HTML anchor tag.
fn html_href_addresses_in_tag(source: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut addresses = Vec::new();
    let mut at = from;
    while at < to {
        while at < to && source[at].is_whitespace() {
            at += 1;
        }
        if source.get(at) != Some(&'<') {
            break;
        }
        if source.get(at..at + 4) == Some(&['<', '!', '-', '-']) {
            at += 4;
            while at + 2 < to && source[at..at + 3] != ['-', '-', '>'] {
                at += 1;
            }
            if at + 2 >= to {
                break;
            }
            at += 3;
            continue;
        }
        at += 1;
        let anchor = source.get(at).is_some_and(|c| c.eq_ignore_ascii_case(&'a'))
            && source
                .get(at + 1)
                .is_some_and(|c| c.is_whitespace() || matches!(c, '>' | '/'));
        if anchor {
            at += 1;
        }
        while at < to {
            if source[at] == '>' {
                at += 1;
                break;
            }
            if source[at].is_whitespace() || source[at] == '/' {
                at += 1;
                continue;
            }
            let name_start = at;
            // HTML attribute names may contain dots and non-ASCII letters. Consume the
            // entire name so a suffix of `data.href` cannot be mistaken for `href`.
            while at < to
                && !source[at].is_whitespace()
                && !matches!(source[at], '=' | '>' | '/' | '\'' | '"' | '<')
            {
                at += 1;
            }
            if at == name_start {
                at += 1;
                continue;
            }
            let is_href = anchor
                && source[name_start..at]
                    .iter()
                    .copied()
                    .map(|c| c.to_ascii_lowercase())
                    .eq("href".chars());
            while at < to && source[at].is_whitespace() {
                at += 1;
            }
            if source.get(at) != Some(&'=') {
                continue;
            }
            at += 1;
            while at < to && source[at].is_whitespace() {
                at += 1;
            }
            let quote = source.get(at).copied().filter(|c| matches!(c, '\'' | '"'));
            if quote.is_some() {
                at += 1;
            }
            let start = at;
            while at < to
                && match quote {
                    Some(quote) => source[at] != quote,
                    None => !source[at].is_whitespace() && source[at] != '>',
                }
            {
                at += 1;
            }
            if is_href && at > start {
                addresses.push((start, at));
            }
            if quote.is_some() && at < to {
                at += 1;
            }
        }
    }
    addresses
}

/// Find the end of a tag without treating `>` inside an attribute quote as its end.
fn html_tag_end(source: &[char], from: usize, to: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, c) in source[from..to].iter().copied().enumerate() {
        match (quote, c) {
            (Some(open), close) if open == close => quote = None,
            (None, '\'' | '"') => quote = Some(c),
            (None, '>') => return Some(from + offset + 1),
            _ => {}
        }
    }
    None
}

#[derive(Clone, Copy)]
struct HtmlAddress {
    start: usize,
    end: usize,
    content_start: usize,
    content_end: Option<usize>,
}

#[derive(Default)]
struct HtmlScanState {
    raw_element: Option<String>,
    containers: Vec<String>,
    in_comment: bool,
    in_cdata: bool,
    open_anchor: Vec<usize>,
    addresses: Vec<HtmlAddress>,
}

impl HtmlScanState {
    fn reset(&mut self) {
        self.raw_element = None;
        self.containers.clear();
        self.in_comment = false;
        self.in_cdata = false;
        self.open_anchor.clear();
    }

    fn close_anchor(&mut self, at: usize) {
        for index in self.open_anchor.drain(..) {
            self.addresses[index].content_end = Some(at);
        }
    }

    /// Scan only markup that the document parser identified as live HTML.
    /// Protection and open anchors survive intervening text and comment prefixes.
    fn scan(&mut self, source: &[char], from: usize, to: usize) {
        let mut at = from;
        while at < to {
            if self.in_comment {
                if at + 3 <= to && source[at..at + 3] == ['-', '-', '>'] {
                    self.in_comment = false;
                    at += 3;
                } else {
                    at += 1;
                }
                continue;
            }
            if self.in_cdata {
                if at + 3 <= to && source[at..at + 3] == [']', ']', '>'] {
                    self.in_cdata = false;
                    at += 3;
                } else {
                    at += 1;
                }
                continue;
            }
            if source[at] != '<' {
                at += 1;
                continue;
            }
            if let Some(name) = self.raw_element.as_deref() {
                let start = at + 2;
                let end = start + name.len();
                if source.get(at + 1) == Some(&'/')
                    && end < to
                    && source[start..end]
                        .iter()
                        .copied()
                        .map(|c| c.to_ascii_lowercase())
                        .eq(name.chars())
                    && (source[end].is_whitespace() || source[end] == '>')
                    && let Some(after) = html_tag_end(source, end, to)
                {
                    self.raw_element = None;
                    at = after;
                } else {
                    at += 1;
                }
                continue;
            }
            if at + 4 <= to && source[at..at + 4] == ['<', '!', '-', '-'] {
                self.in_comment = true;
                at += 4;
                continue;
            }
            if at + 9 <= to && source[at..at + 9] == ['<', '!', '[', 'C', 'D', 'A', 'T', 'A', '['] {
                self.in_cdata = true;
                at += 9;
                continue;
            }
            let mut name_start = at + 1;
            let closing = source.get(name_start) == Some(&'/');
            if closing {
                name_start += 1;
            }
            let mut name_end = name_start;
            while name_end < to
                && !source[name_end].is_whitespace()
                && !matches!(source[name_end], '/' | '>' | '<')
            {
                name_end += 1;
            }
            if name_end == name_start {
                at += 1;
                continue;
            }
            let name: String = source[name_start..name_end]
                .iter()
                .map(|c| c.to_ascii_lowercase())
                .collect();
            let Some(after) = html_tag_end(source, name_end, to) else {
                break;
            };
            let code_container = matches!(name.as_str(), "pre" | "code" | "kbd" | "samp");
            let raw_text = matches!(
                name.as_str(),
                "script"
                    | "style"
                    | "textarea"
                    | "title"
                    | "xmp"
                    | "iframe"
                    | "noembed"
                    | "noframes"
            );
            if closing {
                if let Some(index) = self.containers.iter().rposition(|open| open == &name) {
                    self.containers.truncate(index);
                } else if self.containers.is_empty() && name == "a" {
                    self.close_anchor(at);
                }
            } else if raw_text {
                self.raw_element = Some(name);
            } else if code_container {
                self.containers.push(name);
            } else if self.containers.is_empty() && name == "a" {
                self.close_anchor(at);
                for (start, end) in html_href_addresses_in_tag(source, at, after) {
                    self.open_anchor.push(self.addresses.len());
                    self.addresses.push(HtmlAddress {
                        start,
                        end,
                        content_start: after,
                        content_end: None,
                    });
                }
            }
            at = after;
        }
    }
}

#[cfg(test)]
fn html_href_addresses(source: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut scanner = HtmlScanState::default();
    scanner.scan(source, from, to);
    scanner
        .addresses
        .into_iter()
        .map(|address| (address.start, address.end))
        .collect()
}

/// Use the parser that made the document to identify HTML regions. Markdown
/// HTML events on adjacent lines belong to one construct when only whitespace
/// separates them. Code events and other formats have no live HTML regions.
fn html_markup_ranges(document: &Document) -> Vec<(usize, usize)> {
    use crate::parsers::MarkupFormat;

    let source = document.get_source();
    if !source.contains(&'<') {
        return Vec::new();
    }
    if matches!(
        document.markup_format(),
        MarkupFormat::Html | MarkupFormat::IsolatedHtml
    ) {
        return vec![(0, source.len())];
    }
    let mut ranges: Vec<(usize, usize)> = document
        .html_ranges()
        .iter()
        .map(|span| (span.start, span.end))
        .collect();
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut()
            && (start <= last.1 || source[last.1..start].iter().all(|c| c.is_whitespace()))
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    merged
}

/// What Markdown puts around its links where no token holds it: emphasis, brackets, and the
/// marks of quotations, lists, headings and tables.
const MARKDOWN_MARKS: &str = "*_~[]()>#-+|.0123456789";

/// Where the address of "![text](address" starts, if that form starts at `at`.
fn image_address(source: &[char], at: usize, to: usize) -> Option<usize> {
    let text_end = source[at + 2..to]
        .iter()
        .position(|c| matches!(c, ']' | '\n'))
        .map(|i| at + 2 + i)?;

    (source[text_end] == ']' && text_end + 1 < to && source[text_end + 1] == '(')
        .then_some(text_end + 2)
}

/// Where the address of "[name]: address" starts, if that form starts at `at`, which starts a
/// line.
fn reference_address(source: &[char], at: usize, to: usize) -> Option<usize> {
    if source[at] != '[' {
        return None;
    }
    let line_end = source[at..to]
        .iter()
        .position(|c| *c == '\n')
        .map_or(to, |i| at + i);
    let name_end = source[at..line_end]
        .windows(2)
        .position(|pair| pair == [']', ':'])?;
    let after_name = at + name_end + 2;
    let blanks = source[after_name..line_end]
        .iter()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .count();

    (after_name + blanks < line_end).then_some(after_name + blanks)
}

/// Flags text that a chatbot leaves behind when its answer is copied: citation markers, placeholder
/// tokens and the tracking parameter of its links.
pub(super) struct MarkChatbotResidue;

impl Linter for MarkChatbotResidue {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let source = document.get_source();
        let html_ranges = html_markup_ranges(document);
        let tokens = document.get_tokens();
        let mut lints = Vec::new();
        let mut covered_until = 0;
        let mut address = Address::default();

        let mut read_until = 0;
        let mut found = |(start, end, removable): (usize, usize, bool)| {
            lints.push(Lint {
                span: Span::new(start, end),
                lint_kind: LintKind::Formatting,
                suggestions: if removable {
                    vec![Suggestion::Remove]
                } else {
                    vec![]
                },
                message: "This is left over from a chatbot and is not part of the text.".to_owned(),
                priority: 63,
            });
        };

        // After the last token comes the text that follows it.
        let ends = [Span::empty(source.len())];
        for span in tokens
            .iter()
            .filter(|token| !token.span.is_empty())
            .map(|token| (token.span, token.kind.is_unlintable()))
            .chain(ends.map(|span| (span, false)))
        {
            let (span, is_unlintable) = span;

            // No token holds the address of a Markdown link, which is where its parameters are.
            if read_until < span.start {
                for (start, end) in markdown_addresses(source, read_until, span.start) {
                    let mut address = Address::default();
                    for at in start..end {
                        if at >= covered_until
                            && let Some(leftover) = link_parameter(source, at, true, address)
                        {
                            covered_until = leftover.1;
                            found(leftover);
                        }
                        address.see(source[at], at);
                    }
                }
                // An address does not go on after text that no token holds.
                address = Address::default();
            }
            read_until = read_until.max(span.end);

            // Code is one token that no rule reads.
            if is_unlintable && span.len() > 1 {
                address = Address::default();
                continue;
            }

            for at in span.start..span.end {
                if at >= covered_until
                    && let Some(leftover) = residue(source, at, address)
                {
                    covered_until = leftover.1;
                    found(leftover);
                }
                address.see(source[at], at);
            }
        }

        // HTML constructs cross parser events and comment prefixes, but a mask's
        // next allowed chunk starts an unrelated HTML region.
        let parser_breaks = document.html_reset_positions();
        let mut html_scanner = HtmlScanState::default();
        let mut last_end = 0;
        for (from, to) in html_ranges {
            if last_end > 0 {
                let next_break = parser_breaks.partition_point(|at| *at < last_end);
                if parser_breaks.get(next_break).is_some_and(|at| *at <= from) {
                    html_scanner.reset();
                }
            }
            html_scanner.scan(source, from, to);
            last_end = to;
        }

        let mut html_covered_until = 0;
        for link in html_scanner.addresses {
            if let Some(editable) = document.html_edit_ranges()
                && !editable
                    .iter()
                    .any(|range| range.start <= link.start && link.end <= range.end)
            {
                continue;
            }
            if document.markup_format() == crate::parsers::MarkupFormat::IsolatedHtml {
                let Some(content_end) = link.content_end else {
                    continue;
                };
                let first = tokens.partition_point(|token| token.span.end <= link.content_start);
                if !tokens[first..]
                    .iter()
                    .take_while(|token| token.span.start < content_end)
                    .any(|token| token.kind.is_word() && token.span.end <= content_end)
                {
                    continue;
                }
            }
            let mut address = Address::default();
            for at in link.start..link.end {
                if at >= html_covered_until
                    && let Some(leftover) = link_parameter(source, at, true, address)
                {
                    html_covered_until = leftover.1;
                    found(leftover);
                }
                address.see(source[at], at);
            }
        }
        drop(found);
        lints.sort_by_key(|lint| lint.span.start);
        lints
    }

    fn description(&self) -> &str {
        "Flags leftovers of a chatbot, such as citation markers and the tracking parameter of its links."
    }
}

#[cfg(test)]
mod tests {
    use super::{MarkChatbotResidue, html_href_addresses};
    use crate::Document;
    use crate::linting::Linter;
    use crate::linting::tests::{assert_lint_count, assert_no_lints, assert_suggestion_result};

    #[test]
    fn removes_citation_markers() {
        for (text, clean) in [
            (
                "The cache is fast :contentReference[oaicite:0]{index=0}.",
                "The cache is fast .",
            ),
            ("The cache is fast [cite: 1, 2].", "The cache is fast ."),
            ("[cite_start]The cache is fast.", "The cache is fast."),
            ("The cache [span_12]is fast.", "The cache is fast."),
        ] {
            assert_suggestion_result(text, MarkChatbotResidue, clean);
        }
    }

    #[test]
    fn removes_link_parameters() {
        for (text, clean) in [
            (
                "See https://example.com/page?utm_source=chatgpt.com for more.",
                "See https://example.com/page for more.",
            ),
            (
                "See https://example.com/page?id=4&utm_source=chatgpt.com for more.",
                "See https://example.com/page?id=4 for more.",
            ),
            (
                "See https://example.com/page?utm_source=chatgpt.com&id=4 for more.",
                "See https://example.com/page?id=4 for more.",
            ),
            (
                "See https://example.com/page?utm_source=chatgpt.com& for more.",
                "See https://example.com/page for more.",
            ),
            (
                "See https://example.com/page?id=4&utm_source=chatgpt.com&x=1 for more.",
                "See https://example.com/page?id=4&x=1 for more.",
            ),
            (
                "See https://example.com/page?utm_source=chatgpt.com#top for more.",
                "See https://example.com/page#top for more.",
            ),
            (
                "It is on https://example.com/page?utm_source=chatgpt.com.",
                "It is on https://example.com/page.",
            ),
            (
                "It is there (https://example.com/page?utm_source=openai).",
                "It is there (https://example.com/page).",
            ),
        ] {
            assert_suggestion_result(text, MarkChatbotResidue, clean);
        }
    }

    #[test]
    fn removes_the_parameter_of_a_markdown_link() {
        for (text, clean) in [
            (
                "See [the docs](https://example.com/?utm_source=chatgpt.com).",
                "See [the docs](https://example.com/).",
            ),
            (
                "See [the docs](https://example.com/page?id=4&utm_source=chatgpt.com \"Docs\") and go.",
                "See [the docs](https://example.com/page?id=4 \"Docs\") and go.",
            ),
            (
                "See [the docs][1].\n\n[1]: https://example.com/page?utm_source=chatgpt.com&id=4\n",
                "See [the docs][1].\n\n[1]: https://example.com/page?id=4\n",
            ),
            (
                "![A chart](https://example.com/chart.png?utm_source=openai)",
                "![A chart](https://example.com/chart.png)",
            ),
        ] {
            assert_suggestion_result(text, MarkChatbotResidue, clean);
        }
    }

    /// The text read as Markdown, with every lint removed.
    fn cleaned_markdown(text: &str) -> String {
        let document = Document::new_markdown_default_curated(text);
        let mut cleaned: Vec<char> = text.chars().collect();
        let mut lints = MarkChatbotResidue.lint(&document);
        lints.sort_by_key(|lint| std::cmp::Reverse(lint.span.start));
        for lint in lints {
            lint.suggestions[0].apply(lint.span, &mut cleaned);
        }
        cleaned.into_iter().collect()
    }

    #[test]
    fn html_comments_and_code_examples_keep_their_links() {
        for text in [
            "<!-- > <a href=\"https://example.com/?utm_source=openai\"> -->",
            "```html\n<a href=\"https://example.com/?utm_source=openai\">\n```",
            "`<a href=\"https://example.com/?utm_source=openai\">`",
        ] {
            assert_eq!(cleaned_markdown(text), text);
        }
        let link = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
        assert_eq!(
            cleaned_markdown(link),
            "<a href=\"https://example.com/\">Docs</a>"
        );
    }

    #[test]
    fn html_scanner_respects_attribute_names_raw_text_and_cdata() {
        let tracking = "https://example.com/?utm_source=openai";
        for text in [
            format!("<a data.href=\"{tracking}\">Example</a>"),
            format!("<script/><a href=\"{tracking}\">Example</a></script>"),
            format!("<svg><![CDATA[<a href=\"{tracking}\">]]></svg>"),
        ] {
            assert_eq!(cleaned_markdown(&text), text, "{text}");
        }
        let non_ascii_name = format!("<a caféhref=\"{tracking}\">Example</a>");
        let source: Vec<char> = non_ascii_name.chars().collect();
        assert!(html_href_addresses(&source, 0, source.len()).is_empty());
        assert_eq!(
            cleaned_markdown(&format!(
                "<a data.href=\"{tracking}\" href=\"{tracking}\">Docs</a>"
            )),
            format!("<a data.href=\"{tracking}\" href=\"https://example.com/\">Docs</a>")
        );
    }

    #[test]
    fn html_code_containers_ignore_comments_and_nested_closing_tags() {
        for text in [
            "<pre><!-- </pre> --><a href=\"https://example.com/?utm_source=openai\">Docs</a></pre>",
            "<code><code>inner</code><a href=\"https://example.com/?utm_source=openai\">Docs</a></code>",
        ] {
            let source: Vec<char> = text.chars().collect();
            assert!(
                html_href_addresses(&source, 0, source.len()).is_empty(),
                "{text}"
            );
        }
    }

    #[test]
    fn inline_html_code_protection_survives_intervening_markdown_text() {
        let text =
            "<code>example <a href=\"https://example.com/?utm_source=openai\">Docs</a></code>";
        assert_eq!(cleaned_markdown(text), text);
    }

    #[test]
    fn removes_the_parameter_of_an_image_with_spaces() {
        for (text, clean) in [
            (
                "![A chart](https://example.com/chart.png?utm_source=openai)",
                "![A chart](https://example.com/chart.png)",
            ),
            (
                "See ![a big chart](https://example.com/c.png?utm_source=openai \"Chart\") here.",
                "See ![a big chart](https://example.com/c.png \"Chart\") here.",
            ),
            (
                "See [the **docs**](https://example.com/?id=4&utm_source=chatgpt.com) now.",
                "See [the **docs**](https://example.com/?id=4) now.",
            ),
            (
                "See [the docs][1].\n\n[1]: https://example.com/page?utm_source=chatgpt.com&id=4\n",
                "See [the docs][1].\n\n[1]: https://example.com/page?id=4\n",
            ),
        ] {
            assert_eq!(cleaned_markdown(text), clean);
        }
    }

    #[test]
    fn leaves_an_encoded_separator_in_plain_text() {
        // Outside the address of a Markdown link, "amp;utm_source" is the name of a parameter.
        let text = "See https://example.com/?id=4&amp;utm_source=openai for more.";
        let document = Document::new_plain_english_curated(text);
        let lints = MarkChatbotResidue.lint(&document);
        assert!(
            lints.iter().all(|lint| lint.suggestions.is_empty()),
            "{lints:?}"
        );
    }

    #[test]
    fn removes_only_in_the_query() {
        for text in [
            "See https://example.com/#section?utm_source=openai&id=4 for more.",
            "See https://example.com/?next=?utm_source=openai for more.",
            "See https://example.com/#top&utm_source=openai for more.",
            "See [it](https://example.com/#section?utm_source=openai&id=4) now.",
        ] {
            for document in [
                Document::new_plain_english_curated(text),
                Document::new_markdown_default_curated(text),
            ] {
                let lints = MarkChatbotResidue.lint(&document);
                assert_eq!(lints.len(), 1, "{text}");
                assert!(lints[0].suggestions.is_empty(), "{text}");
            }
        }
        assert_suggestion_result(
            "Is it there? See https://example.com/?id=4&utm_source=openai#top for more.",
            MarkChatbotResidue,
            "Is it there? See https://example.com/?id=4#top for more.",
        );
    }

    #[test]
    fn removes_an_encoded_separator() {
        for (text, clean) in [
            (
                "[docs](https://example.com/?utm_source=openai&amp;id=4)",
                "[docs](https://example.com/?id=4)",
            ),
            (
                "[docs](https://example.com/?id=4&amp;utm_source=openai)",
                "[docs](https://example.com/?id=4)",
            ),
            (
                "[docs](https://example.com/?id=4&amp;utm_source=openai&amp;x=1)",
                "[docs](https://example.com/?id=4&amp;x=1)",
            ),
            (
                "[docs](https://example.com/a_(b)?utm_source=openai) and more.",
                "[docs](https://example.com/a_(b)) and more.",
            ),
        ] {
            assert_eq!(cleaned_markdown(text), clean);
        }
    }

    /// Reads no text, as the parser of a file of code does where the file has no comments.
    struct NoText;

    impl crate::parsers::Parser for NoText {
        fn parse(&self, _source: &[char]) -> Vec<crate::Token> {
            Vec::new()
        }
    }

    #[test]
    fn leaves_code_without_tokens_alone() {
        for text in [
            "const IMAGE: &str = \"![A chart](https://example.com/chart.png?utm_source=openai)\";",
            "let link = \"[docs](https://example.com/?utm_source=openai)\";",
            "const NOTES: &str = r#\"\n![A chart](https://example.com/c.png?utm_source=openai)\n\n[1]: https://example.com/?utm_source=openai\n\"#;",
            "x = a[i](b?utm_source=openai)",
        ] {
            let document = Document::new(text, &NoText, &crate::spell::FstDictionary::curated());
            assert!(MarkChatbotResidue.lint(&document).is_empty(), "{text}");
        }

        // A Markdown file can hold nothing but an image or the address of a link.
        for text in [
            "![A chart](https://example.com/chart.png?utm_source=openai)",
            "- ![A chart](https://example.com/chart.png?utm_source=openai \"Chart\")\n",
            "[1]: https://example.com/?utm_source=openai\n",
        ] {
            let document = Document::new(text, &NoText, &crate::spell::FstDictionary::curated());
            assert_eq!(MarkChatbotResidue.lint(&document).len(), 1, "{text}");
        }
    }

    #[test]
    fn reads_many_parameters_of_one_address_once() {
        let text = format!(
            "See [x](https://example.com/?{}end=1) now.",
            "a=0&utm_source=openai&".repeat(4_000)
        );
        let clean = format!(
            "See [x](https://example.com/?{}end=1) now.",
            "a=0&".repeat(4_000)
        );
        assert_eq!(cleaned_markdown(&text), clean);
    }

    #[test]
    fn allows_a_longer_value_of_a_parameter() {
        for text in [
            "See https://example.com/?utm_source=openai+newsletter for more.",
            "See https://example.com/?utm_source=openai-newsletter&id=4 for more.",
            "See https://example.com/?utm_source=chatgpt.community for more.",
            "See [the docs](https://example.com/?utm_source=openai+newsletter).",
        ] {
            assert_no_lints(text, MarkChatbotResidue);
        }
    }

    #[test]
    fn allows_literals_inside_longer_names() {
        for text in [
            "The mygrok_render_citation_card_json function is ours.",
            "The grok_render_citation_card_json2 function is ours.",
        ] {
            assert_no_lints(text, MarkChatbotResidue);
        }
        assert_lint_count(
            "The grok_render_citation_card_json function was left here.",
            MarkChatbotResidue,
            1,
        );
    }

    #[test]
    fn reads_a_long_run_of_colons_once() {
        let colons = ":".repeat(200_000);
        assert_no_lints(&format!("{colons} The cache is fast."), MarkChatbotResidue);
        assert_lint_count(
            &format!("{colons}contentReference[oaicite:0]{{index=0}} was left here."),
            MarkChatbotResidue,
            1,
        );
    }

    #[test]
    fn flags_placeholder_tokens() {
        for text in [
            "The cache is fast. turn0search0",
            "The cache is fast (oaicite:3).",
            "grok_render_citation_card_json was left here.",
            ":::writing",
        ] {
            assert_lint_count(text, MarkChatbotResidue, 1);
        }
    }

    #[test]
    fn allows_plain_text() {
        for text in [
            "Cite: 1 source was used [1].",
            "We turn 0 searches into results.",
            "The return5search2 function is ours.",
            "See https://example.com/page?utm_source=newsletter for more.",
        ] {
            assert_no_lints(text, MarkChatbotResidue);
        }
    }

    #[test]
    fn leaves_markdown_code_alone() {
        for text in [
            "The marker `[cite: 1]` and the token `turn0search0` are leftovers.",
            "The link `https://example.com/?utm_source=chatgpt.com` is an example.",
            "An example:\n\n```\ncurl https://example.com/?utm_source=chatgpt.com\n```\n",
            "An example:\n\n    curl https://example.com/?utm_source=chatgpt.com\n",
        ] {
            let document = Document::new_markdown_default_curated(text);
            assert!(MarkChatbotResidue.lint(&document).is_empty(), "{text}");
        }
    }
}
