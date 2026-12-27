//! Renders Markdown as HTML that is safe to show: every piece of text is escaped, raw HTML is
//! shown as text instead of being passed through, and links and images keep only addresses
//! with a known safe scheme or no scheme at all.

use std::ops::Range;

use crate::chars::is_punctuation;
use crate::{CodeBlockKind, Event, Tag, parse};

/// URL schemes a rendered link or image may use; addresses without a scheme are relative and
/// always allowed.
const SAFE_SCHEMES: &[&str] = &[
    "bitcoin",
    "ftp",
    "ftps",
    "geo",
    "http",
    "https",
    "im",
    "irc",
    "ircs",
    "magnet",
    "mailto",
    "mms",
    "mx",
    "news",
    "nntp",
    "openpgp4fpr",
    "sip",
    "sms",
    "smsto",
    "ssh",
    "tel",
    "url",
    "webcal",
    "wtai",
    "xmpp",
];

/// Escapes text content: `&`, `<`, `>` and no-break spaces.
fn escape_into(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

/// Escapes an attribute value: `&`, `"`, `<`, `>` and no-break spaces.
fn escape_attr(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '"' => out.push_str("&quot;"),
            c => escape_into(out, c.encode_utf8(&mut [0; 4])),
        }
    }
}

/// Whether an address may be used: relative, or with a safe scheme.
fn safe_url(url: &str) -> bool {
    let Some(colon) = url.find(':') else {
        return true;
    };
    let before = &url[..colon];
    // A colon after a path, query or fragment character does not start a scheme.
    if before.contains(['/', '?', '#']) {
        return true;
    }
    SAFE_SCHEMES
        .iter()
        .any(|scheme| before.eq_ignore_ascii_case(scheme))
}

/// Typographic punctuation for the text of one block: curly quotes paired as they open and
/// close, dashes and ellipses.
#[derive(Default)]
struct Smart {
    /// The character before the next text, if any in this block.
    prev: Option<char>,
    /// Where an unpaired opening single quote was written, as `’` until something closes it.
    single_open: Option<usize>,
    double_open: bool,
}

impl Smart {
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// Writes a text whose first `literal` characters keep their form, with the character that comes
    /// after it, if any.
    fn text(&mut self, text: &str, literal: usize, after: Option<char>, out: &mut String) {
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let prev = if i == 0 {
                self.prev
            } else {
                Some(chars[i - 1])
            };
            let next = chars.get(i + 1).copied();
            match c {
                _ if i < literal => escape_into(out, c.encode_utf8(&mut [0; 4])),
                '"' | '\'' => {
                    let next = next.or(after);
                    let can_open = next.is_some_and(|n| !n.is_whitespace())
                        && prev.is_none_or(|p| {
                            p.is_whitespace()
                                || is_punctuation(p) && (c != '\'' || !matches!(p, ']' | ')'))
                        });
                    let can_close = prev.is_some_and(|p| !p.is_whitespace())
                        && next.is_none_or(|n| n.is_whitespace() || is_punctuation(n));
                    if c == '\'' {
                        if let (Some(at), true) = (self.single_open, can_close) {
                            out.replace_range(at..at + '’'.len_utf8(), "‘");
                            self.single_open = None;
                        } else if can_open {
                            self.single_open = Some(out.len());
                        }
                        out.push('’');
                    } else if can_close && self.double_open {
                        self.double_open = false;
                        out.push('”');
                    } else {
                        if can_open {
                            self.double_open = true;
                        }
                        out.push('“');
                    }
                }
                '.' if chars.get(i + 1) == Some(&'.') && chars.get(i + 2) == Some(&'.') => {
                    out.push('\u{2026}');
                    i += 2;
                }
                '-' if next == Some('-') => {
                    let run = chars[i..].iter().take_while(|&&d| d == '-').count();
                    match run {
                        2 => out.push('\u{2013}'),
                        3 => out.push('\u{2014}'),
                        _ => {
                            let (ems, ens) = match run % 6 {
                                0 | 3 => (run / 3, 0),
                                2 | 4 => (0, run / 2),
                                1 => (run / 3 - 1, 2),
                                _ => (run / 3, 1),
                            };
                            out.extend(std::iter::repeat_n('\u{2014}', ems));
                            out.extend(std::iter::repeat_n('\u{2013}', ens));
                        }
                    }
                    i += run - 1;
                }
                c => escape_into(out, c.encode_utf8(&mut [0; 4])),
            }
            i += 1;
        }
        if let Some(&last) = chars.last() {
            self.prev = Some(last);
        }
    }
}

/// The character that an event starts with, for the punctuation of the text before it. All markup
/// starts with punctuation.
fn first_char(event: &Event) -> Option<char> {
    match event {
        Event::Text(text) => text.chars().next(),
        Event::SoftBreak | Event::HardBreak => Some('\n'),
        _ => Some('*'),
    }
}

/// How many of the first characters of a text keep their form: the one after a backslash, and all of
/// a character reference.
fn literal_chars(source: &str, range: &Range<usize>, text: &str) -> usize {
    if source[range.start..].starts_with('&') && !text.starts_with('&') {
        usize::MAX
    } else {
        usize::from(source[..range.start].ends_with('\\'))
    }
}

/// Renders Markdown as safe HTML, with typographic punctuation in text.
pub fn push_html(out: &mut String, source: &str) {
    // Image alt text is written as plain text inside the attribute.
    let mut image_depth = 0usize;
    let mut table_head = false;
    let mut cell_index = 0usize;
    let mut aligns: Vec<crate::Alignment> = Vec::new();
    let mut smart = Smart::default();
    // Metadata is not shown, and code keeps its punctuation as written.
    let mut in_metadata = false;
    let mut in_code_block = false;

    let mut events = parse(source).into_iter().peekable();
    while let Some((event, range)) = events.next() {
        // Quote pairing stays within one block; inline markup reads as punctuation before
        // the text after it.
        match &event {
            Event::Start(tag) | Event::End(tag) if is_block(tag) => smart.reset(),
            // Finished markup reads as a closing bracket, after which a single quote is an apostrophe:
            // the `Vec`'s length.
            Event::End(_)
            | Event::Code(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::FootnoteReference(_) => smart.prev = Some(')'),
            Event::SoftBreak | Event::HardBreak => smart.prev = Some('\n'),
            Event::Text(_) => {}
            _ => smart.prev = Some('*'),
        }
        if image_depth > 0 {
            match &event {
                Event::Start(Tag::Image { .. }) => image_depth += 1,
                Event::End(Tag::Image { .. }) => {
                    image_depth -= 1;
                    if image_depth == 0 {
                        out.push_str("\" />");
                    }
                }
                Event::Text(t) | Event::Code(t) | Event::InlineMath(t) | Event::DisplayMath(t) => {
                    escape_attr(out, t);
                }
                Event::SoftBreak | Event::HardBreak => out.push(' '),
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => out.push_str("<p>"),
                Tag::Heading(level) => out.push_str(&format!("<h{level}>")),
                Tag::BlockQuote => out.push_str("<blockquote>\n"),
                Tag::CodeBlock(kind) => {
                    in_code_block = true;
                    match kind {
                        CodeBlockKind::Fenced(info) if !info.is_empty() => {
                            let lang = info.split_whitespace().next().unwrap_or("");
                            out.push_str("<pre><code class=\"language-");
                            escape_attr(out, lang);
                            out.push_str("\">");
                        }
                        _ => out.push_str("<pre><code>"),
                    }
                }
                Tag::HtmlBlock => out.push_str("<p>"),
                Tag::List(Some(1)) => out.push_str("<ol>\n"),
                Tag::List(Some(start)) => out.push_str(&format!("<ol start=\"{start}\">\n")),
                Tag::List(None) => out.push_str("<ul>\n"),
                Tag::Item => out.push_str("<li>"),
                Tag::FootnoteDefinition(label) => {
                    out.push_str("<div class=\"footnote-definition\"><sup class=\"footnote-definition-label\">");
                    escape_into(out, &label);
                    out.push_str("</sup>");
                }
                Tag::Table(a) => {
                    aligns = a;
                    out.push_str("<table>");
                }
                Tag::TableHead => {
                    table_head = true;
                    cell_index = 0;
                    out.push_str("<thead><tr>");
                }
                Tag::TableRow => {
                    cell_index = 0;
                    out.push_str("<tr>");
                }
                Tag::TableCell => {
                    let name = if table_head { "th" } else { "td" };
                    let align = match aligns.get(cell_index) {
                        Some(crate::Alignment::Left) => " style=\"text-align: left\"",
                        Some(crate::Alignment::Center) => " style=\"text-align: center\"",
                        Some(crate::Alignment::Right) => " style=\"text-align: right\"",
                        _ => "",
                    };
                    out.push_str(&format!("<{name}{align}>"));
                }
                Tag::Emphasis => out.push_str("<em>"),
                Tag::Strong => out.push_str("<strong>"),
                Tag::Strikethrough => out.push_str("<del>"),
                Tag::Superscript => out.push_str("<sup>"),
                Tag::Subscript => out.push_str("<sub>"),
                Tag::Link { dest, title, .. } => {
                    out.push_str("<a");
                    if safe_url(&dest) {
                        out.push_str(" href=\"");
                        escape_attr(out, &dest);
                        out.push('"');
                    }
                    if !title.is_empty() {
                        out.push_str(" title=\"");
                        escape_attr(out, &title);
                        out.push('"');
                    }
                    out.push_str(" rel=\"noopener noreferrer\">");
                }
                Tag::Image { dest, title, .. } => {
                    out.push_str("<img");
                    if safe_url(&dest) {
                        out.push_str(" src=\"");
                        escape_attr(out, &dest);
                        out.push('"');
                    }
                    if !title.is_empty() {
                        out.push_str(" title=\"");
                        escape_attr(out, &title);
                        out.push('"');
                    }
                    out.push_str(" alt=\"");
                    image_depth = 1;
                }
                Tag::MetadataBlock => in_metadata = true,
                Tag::DefinitionList => out.push_str("<dl>\n"),
                Tag::DefinitionListTitle => out.push_str("<dt>"),
                Tag::DefinitionListDefinition => out.push_str("<dd>"),
            },
            Event::End(tag) => match tag {
                Tag::Paragraph | Tag::HtmlBlock => out.push_str("</p>\n"),
                Tag::Heading(level) => out.push_str(&format!("</h{level}>\n")),
                Tag::BlockQuote => out.push_str("</blockquote>\n"),
                Tag::CodeBlock(_) => {
                    in_code_block = false;
                    out.push_str("</code></pre>\n");
                }
                Tag::List(Some(_)) => out.push_str("</ol>\n"),
                Tag::List(None) => out.push_str("</ul>\n"),
                Tag::Item => out.push_str("</li>\n"),
                Tag::FootnoteDefinition(_) => out.push_str("</div>\n"),
                Tag::Table(_) => out.push_str("</tbody></table>\n"),
                Tag::TableHead => {
                    table_head = false;
                    out.push_str("</tr></thead><tbody>\n");
                }
                Tag::TableRow => out.push_str("</tr>\n"),
                Tag::TableCell => {
                    out.push_str(if table_head { "</th>" } else { "</td>" });
                    cell_index += 1;
                }
                Tag::Emphasis => out.push_str("</em>"),
                Tag::Strong => out.push_str("</strong>"),
                Tag::Strikethrough => out.push_str("</del>"),
                Tag::Superscript => out.push_str("</sup>"),
                Tag::Subscript => out.push_str("</sub>"),
                Tag::Link { .. } => out.push_str("</a>"),
                Tag::Image { .. } => {}
                Tag::MetadataBlock => in_metadata = false,
                Tag::DefinitionList => out.push_str("</dl>\n"),
                Tag::DefinitionListTitle => out.push_str("</dt>\n"),
                Tag::DefinitionListDefinition => out.push_str("</dd>\n"),
            },
            Event::Text(_) if in_metadata => {}
            Event::Text(text) if in_code_block => escape_into(out, &text),
            Event::Text(text) => {
                let literal = literal_chars(source, &range, &text);
                let after = events.peek().and_then(|(event, _)| first_char(event));
                smart.text(&text, literal, after, out);
            }
            Event::Code(code) => {
                out.push_str("<code>");
                escape_into(out, &code);
                out.push_str("</code>");
            }
            Event::InlineMath(math) => {
                out.push_str("<span class=\"math math-inline\">");
                escape_into(out, &math);
                out.push_str("</span>");
            }
            Event::DisplayMath(math) => {
                out.push_str("<span class=\"math math-display\">");
                escape_into(out, &math);
                out.push_str("</span>");
            }
            // Raw HTML is shown as text, never passed through.
            Event::Html(html) | Event::InlineHtml(html) => escape_into(out, &html),
            Event::SoftBreak => out.push('\n'),
            Event::HardBreak => out.push_str("<br />\n"),
            Event::Rule => out.push_str("<hr />\n"),
            Event::TaskListMarker(checked) => {
                out.push_str("<input disabled=\"\" type=\"checkbox\"");
                if checked {
                    out.push_str(" checked=\"\"");
                }
                out.push_str(" />\n");
            }
            Event::FootnoteReference(label) => {
                out.push_str("<sup class=\"footnote-reference\">");
                escape_into(out, &label);
                out.push_str("</sup>");
            }
        }
    }
}

/// Tags whose content is a block of its own for quote pairing.
fn is_block(tag: &Tag) -> bool {
    !matches!(
        tag,
        Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}
