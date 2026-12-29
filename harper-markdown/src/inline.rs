//! Inline content: code spans, math, raw HTML, links, emphasis and the rest, read from the
//! lines of one leaf block.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::block::{LinkDef, Seg};
use crate::chars::{is_ascii_punctuation, is_punctuation, scan_entity};
use crate::scan;
use crate::{Event, LinkKind, Tag};

/// The text of a leaf block's lines joined by line feeds, mapped back to the source.
pub struct Lines<'a> {
    source: &'a str,
    pub text: Vec<u8>,
    /// Where each line starts in `text`, and its piece of the source.
    lines: Vec<(usize, Seg)>,
}

impl<'a> Lines<'a> {
    pub fn new(source: &'a str, segs: &[Seg]) -> Self {
        let mut text = Vec::new();
        let mut lines = Vec::with_capacity(segs.len());
        for (i, seg) in segs.iter().enumerate() {
            if i > 0 {
                text.push(b'\n');
            }
            lines.push((text.len(), *seg));
            text.extend_from_slice(&source.as_bytes()[seg.start..seg.end]);
        }
        Self {
            source,
            text,
            lines,
        }
    }

    fn line_of(&self, at: usize) -> usize {
        self.lines.partition_point(|&(start, _)| start <= at).max(1) - 1
    }

    /// The source position of a position in the joined text.
    pub fn source_pos(&self, at: usize) -> usize {
        let (start, seg) = self.lines[self.line_of(at)];
        seg.start + (at - start)
    }

    /// The source range of a line ending at `at` in the joined text.
    fn line_ending(&self, at: usize) -> (usize, usize) {
        let (_, seg) = self.lines[self.line_of(at)];
        (seg.end, seg.eol_end)
    }

    fn str(&self, start: usize, end: usize) -> &str {
        std::str::from_utf8(&self.text[start..end]).unwrap_or("")
    }

    fn source_str(&self, start: usize, end: usize) -> &'a str {
        &self.source[start..end]
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Text,
    /// A character reference, with the text it stands for.
    Entity(String),
    MaybeEmphasis {
        count: usize,
        can_open: bool,
        can_close: bool,
    },
    MaybeCode {
        count: usize,
        backslash: bool,
    },
    MaybeMath {
        can_open: bool,
        can_close: bool,
        brace: u8,
    },
    MaybeHtml,
    LinkOpen,
    ImageOpen,
    LinkClose {
        could_be_ref: bool,
    },
    SoftBreak,
    HardBreak {
        backslash: bool,
    },
    Code,
    Math {
        display: bool,
    },
    InlineHtml,
    Link(LinkKind, String, String),
    Image(LinkKind, String, String),
    Emphasis,
    Strong,
    Strikethrough,
    Superscript,
    Subscript,
    FootnoteReference(String),
}

#[derive(Debug, Clone)]
struct Node {
    kind: Kind,
    start: usize,
    end: usize,
    next: Option<usize>,
    child: Option<usize>,
}

struct Inline<'a, 'b> {
    lines: &'b Lines<'a>,
    nodes: Vec<Node>,
    refs: &'b HashMap<String, LinkDef>,
    /// An ATX heading's last node reaches the end of its content, trailing tabs included.
    keep_end: bool,
}

/// Which kind of bracket opened a possible link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opener {
    Link,
    Image,
    Disabled,
}

/// The opening brackets that a closing one can still match, the innermost last.
#[derive(Default)]
struct Openers {
    stack: Vec<(usize, Opener)>,
    /// How many of the outermost ones hold no link opener that is still enabled.
    settled: usize,
}

impl Openers {
    fn push(&mut self, node: usize, opener: Opener) {
        self.stack.push((node, opener));
    }

    fn pop(&mut self) -> Option<(usize, Opener)> {
        let innermost = self.stack.pop();
        self.settled = self.settled.min(self.stack.len());
        innermost
    }

    fn clear(&mut self) {
        self.stack.clear();
        self.settled = 0;
    }

    /// Takes out `node` and the openers after it.
    fn pop_from(&mut self, node: usize) {
        while self.stack.last().is_some_and(|(n, _)| *n >= node) {
            self.pop();
        }
    }

    /// Disables the link openers, because a link may not contain another link, autolinks
    /// included. This visits each opener once, however often it is called.
    fn disable_links(&mut self) {
        for (_, opener) in &mut self.stack[self.settled..] {
            if *opener == Opener::Link {
                *opener = Opener::Disabled;
            }
        }
        self.settled = self.stack.len();
    }
}

/// The character ending just before `at`.
fn char_before(text: &[u8], at: usize) -> Option<char> {
    if at == 0 {
        return None;
    }
    let mut start = at - 1;
    while start > 0 && at - start < 4 && (text[start] & 0xc0) == 0x80 {
        start -= 1;
    }
    std::str::from_utf8(&text[start..at])
        .ok()?
        .chars()
        .next_back()
}

/// The character starting at `at`.
fn char_at(text: &[u8], at: usize) -> Option<char> {
    let first = *text.get(at)?;
    let end = (at + utf8_len(first)).min(text.len());
    std::str::from_utf8(&text[at..end]).ok()?.chars().next()
}

fn can_open(text: &[u8], at: usize, run: usize) -> bool {
    let Some(next) = char_at(text, at + run) else {
        return false;
    };
    if next.is_whitespace() {
        return false;
    }
    let Some(prev) = char_before(text, at) else {
        return true;
    };
    let delim = text[at];
    // `*` and `~~` may open inside a word; `_`, `^` and a single `~` may not, as in
    // pulldown-cmark, so `x^2^` is text.
    if delim == b'*' && !is_punctuation(next) {
        return true;
    }
    if delim == b'~' && run > 1 {
        return true;
    }
    if delim == b'~' && prev == '~' && !is_punctuation(next) {
        return true;
    }
    prev.is_whitespace() || is_punctuation(prev)
}

fn can_close(text: &[u8], at: usize, run: usize) -> bool {
    let Some(prev) = char_before(text, at) else {
        return false;
    };
    if prev.is_whitespace() {
        return false;
    }
    let Some(next) = char_at(text, at + run) else {
        return true;
    };
    let delim = text[at];
    if (delim == b'*' || (delim == b'~' && run > 1)) && !is_punctuation(prev) {
        return true;
    }
    if delim == b'~' && prev == '~' {
        return true;
    }
    next.is_whitespace() || is_punctuation(next)
}

impl<'a, 'b> Inline<'a, 'b> {
    fn push(&mut self, kind: Kind, start: usize, end: usize) {
        let index = self.nodes.len();
        if index > 0 {
            self.nodes[index - 1].next = Some(index);
        }
        self.nodes.push(Node {
            kind,
            start,
            end,
            next: None,
            child: None,
        });
    }

    /// Adds text, joining it to the text before when the two touch.
    fn push_text(&mut self, start: usize, end: usize) {
        if end <= start {
            return;
        }
        if let Some(last) = self.nodes.last_mut()
            && last.kind == Kind::Text
            && last.end == start
        {
            last.end = end;
            return;
        }
        self.push(Kind::Text, start, end);
    }

    /// Splits the text into text and the nodes that might become something else.
    fn scan(&mut self) {
        let text = &self.lines.text;
        let len = text.len();
        let mut text_start = 0;
        let mut i = 0;
        let mut brace_stack: Vec<u8> = Vec::new();
        let mut brace_next: u8 = 0;

        while i < len {
            match text[i] {
                b'\n' => {
                    let backslashes = text[..i].iter().rev().take_while(|&&b| b == b'\\').count();
                    if backslashes % 2 == 1 {
                        self.push_text(text_start, i - 1);
                        self.push(Kind::HardBreak { backslash: true }, i - 1, i + 1);
                    } else {
                        // Trailing spaces and tabs are trimmed, but only spaces right before
                        // the line ending make a hard break.
                        let blank = text[..i]
                            .iter()
                            .rev()
                            .take_while(|&&b| b == b' ' || b == b'\t')
                            .count();
                        let spaces = text[..i].iter().rev().take_while(|&&b| b == b' ').count();
                        self.push_text(text_start, i - blank);
                        if spaces >= 2 {
                            self.push(Kind::HardBreak { backslash: false }, i - blank, i + 1);
                        } else {
                            self.push(Kind::SoftBreak, i, i + 1);
                        }
                    }
                    i += 1;
                    text_start = i;
                }
                b'\\' => {
                    if i + 1 < len && is_ascii_punctuation(text[i + 1]) {
                        self.push_text(text_start, i);
                        if text[i + 1] == b'`' {
                            let count =
                                1 + text[i + 2..].iter().take_while(|&&b| b == b'`').count();
                            self.push(
                                Kind::MaybeCode {
                                    count,
                                    backslash: true,
                                },
                                i + 1,
                                i + 1 + count,
                            );
                            i += 1 + count;
                            text_start = i;
                        } else {
                            text_start = i + 1;
                            i += 2;
                        }
                    } else {
                        i += 1;
                    }
                }
                c @ (b'*' | b'_' | b'~' | b'^') => {
                    let run = text[i..].iter().take_while(|&&b| b == c).count();
                    let open = can_open(text, i, run);
                    let close = can_close(text, i, run);
                    let valid = c != b'~' || run <= 2;
                    if (open || close) && valid {
                        self.push_text(text_start, i);
                        for k in 0..run {
                            self.push(
                                Kind::MaybeEmphasis {
                                    count: run - k,
                                    can_open: open,
                                    can_close: close,
                                },
                                i + k,
                                i + k + 1,
                            );
                        }
                        text_start = i + run;
                    }
                    i += run;
                }
                b'$' => {
                    let open = char_at(text, i + 1).is_some_and(|c| !c.is_ascii_whitespace());
                    let close = i > 0 && !text[i - 1].is_ascii_whitespace();
                    if brace_stack.is_empty() {
                        brace_stack.push(!0);
                    }
                    let brace = *brace_stack.last().expect("a brace context");
                    self.push_text(text_start, i);
                    self.push(
                        Kind::MaybeMath {
                            can_open: open,
                            can_close: close,
                            brace,
                        },
                        i,
                        i + 1,
                    );
                    i += 1;
                    text_start = i;
                }
                b'{' => {
                    if !brace_stack.is_empty() {
                        brace_stack.push(brace_next);
                        brace_next = brace_next.wrapping_add(1);
                    }
                    i += 1;
                }
                b'}' => {
                    if brace_stack.len() == 1 {
                        brace_stack[0] = brace_stack[0].wrapping_sub(1);
                    } else {
                        brace_stack.pop();
                    }
                    i += 1;
                }
                b'`' => {
                    self.push_text(text_start, i);
                    let count = text[i..].iter().take_while(|&&b| b == b'`').count();
                    self.push(
                        Kind::MaybeCode {
                            count,
                            backslash: false,
                        },
                        i,
                        i + count,
                    );
                    i += count;
                    text_start = i;
                }
                b'<' if text.get(i + 1) != Some(&b'\\') => {
                    self.push_text(text_start, i);
                    self.push(Kind::MaybeHtml, i, i + 1);
                    i += 1;
                    text_start = i;
                }
                b'!' if text.get(i + 1) == Some(&b'[') => {
                    self.push_text(text_start, i);
                    self.push(Kind::ImageOpen, i, i + 2);
                    i += 2;
                    text_start = i;
                }
                b'[' => {
                    self.push_text(text_start, i);
                    self.push(Kind::LinkOpen, i, i + 1);
                    i += 1;
                    text_start = i;
                }
                b']' => {
                    self.push_text(text_start, i);
                    self.push(Kind::LinkClose { could_be_ref: true }, i, i + 1);
                    i += 1;
                    text_start = i;
                }
                b'&' => match scan_entity(&text[i..]) {
                    Some((n, value)) => {
                        self.push_text(text_start, i);
                        self.push(Kind::Entity(value), i, i + n);
                        i += n;
                        text_start = i;
                    }
                    None => i += 1,
                },
                _ => i += 1,
            }
        }
        // The last line's trailing spaces are dropped.
        let end = len
            - text[text_start.min(len)..]
                .iter()
                .rev()
                .take_while(|&&b| b == b' ' || b == b'\t')
                .count();
        self.push_text(text_start, end);
        if self.keep_end
            && let Some(last) = self.nodes.last_mut()
        {
            last.end = len;
        }
    }

    /// The first node from `node` on that reaches past `at`, with its start moved up to `at`.
    fn skip_to(&mut self, mut node: Option<usize>, at: usize) -> Option<usize> {
        while let Some(n) = node {
            if self.nodes[n].end <= at {
                node = self.nodes[n].next;
            } else {
                self.nodes[n].start = self.nodes[n].start.max(at);
                return Some(n);
            }
        }
        None
    }

    fn make_text(&mut self, node: usize) {
        self.nodes[node].kind = Kind::Text;
    }

    /// Resolves raw HTML, autolinks, math, code spans and links, left to right.
    fn first_pass(&mut self) {
        let mut links = Openers::default();
        let mut wikilinks = Openers::default();
        let mut html_misses = scan::HtmlMisses::default();
        // The last run of backticks of each length, so that no search for one starts after it.
        let mut last_runs: HashMap<usize, usize> = HashMap::new();
        for (n, node) in self.nodes.iter().enumerate() {
            if let Kind::MaybeCode { count, .. } = node.kind {
                last_runs.insert(count, n);
            }
        }

        let mut prev: Option<usize> = None;
        let mut cur = (!self.nodes.is_empty()).then_some(0);
        while let Some(mut n) = cur {
            match self.nodes[n].kind.clone() {
                Kind::MaybeHtml => {
                    let start = self.nodes[n].start;
                    let next = self.nodes[n].next;
                    if next.is_some() {
                        if let Some(end) = scan::autolink(&self.lines.text, start) {
                            let inner = self.lines.str(start + 1, end - 1).to_owned();
                            let email = !inner.contains(':');
                            let dest = if email {
                                format!("mailto:{inner}")
                            } else {
                                inner
                            };
                            let after = self.skip_to(next, end);
                            let child = self.nodes.len();
                            self.nodes.push(Node {
                                kind: Kind::Text,
                                start: start + 1,
                                end: end - 1,
                                next: None,
                                child: None,
                            });
                            let kind = if email {
                                LinkKind::Email
                            } else {
                                LinkKind::Autolink
                            };
                            self.nodes[n].kind = Kind::Link(kind, dest, String::new());
                            self.nodes[n].end = end;
                            self.nodes[n].next = after;
                            self.nodes[n].child = Some(child);
                            links.disable_links();
                            wikilinks.disable_links();
                            prev = Some(n);
                            cur = after;
                            continue;
                        }
                        if let Some(end) =
                            scan::inline_html(&self.lines.text, start, &mut html_misses)
                        {
                            let after = self.skip_to(next, end);
                            self.nodes[n].kind = Kind::InlineHtml;
                            self.nodes[n].end = end;
                            self.nodes[n].next = after;
                            prev = Some(n);
                            cur = after;
                            continue;
                        }
                    }
                    self.make_text(n);
                }
                Kind::MaybeMath {
                    can_open, brace, ..
                } => {
                    if !can_open {
                        self.make_text(n);
                    } else {
                        let next_is_math = |s: &Self, m: usize| {
                            s.nodes[m]
                                .next
                                .is_some_and(|x| matches!(s.nodes[x].kind, Kind::MaybeMath { .. }))
                        };
                        let display = next_is_math(self, n);
                        let mut scan = self.nodes[n].next;
                        if display {
                            scan = scan.and_then(|x| self.nodes[x].next);
                        }
                        let mut found = None;
                        while let Some(s) = scan {
                            if let Kind::MaybeMath {
                                can_close,
                                brace: other,
                                ..
                            } = self.nodes[s].kind
                                && other == brace
                            {
                                let closer_display = next_is_math(self, s);
                                if (!display && can_close) || (display && closer_display) {
                                    found = Some(s);
                                }
                                break;
                            }
                            scan = self.nodes[s].next;
                        }
                        match found {
                            Some(close) => self.math_span(n, close),
                            None => self.make_text(n),
                        }
                    }
                }
                Kind::MaybeCode { count, backslash } => {
                    let wanted = if backslash { count - 1 } else { count };
                    if last_runs.get(&wanted).is_none_or(|&last| last <= n) {
                        self.make_text(n);
                    } else {
                        let mut scan = self.nodes[n].next;
                        let mut found = None;
                        while let Some(s) = scan {
                            if let Kind::MaybeCode { count: c, .. } = self.nodes[s].kind
                                && c == wanted
                            {
                                found = Some(s);
                                break;
                            }
                            scan = self.nodes[s].next;
                        }
                        match found {
                            Some(close) => self.code_span(n, close, backslash),
                            None => self.make_text(n),
                        }
                    }
                }
                Kind::LinkOpen => {
                    self.make_text(n);
                    let doubled = self.nodes[n]
                        .next
                        .is_some_and(|x| self.nodes[x].kind == Kind::LinkOpen);
                    if doubled {
                        wikilinks.push(n, Opener::Link);
                    }
                    links.push(n, Opener::Link);
                }
                Kind::ImageOpen => {
                    self.make_text(n);
                    let doubled = self.nodes[n]
                        .next
                        .is_some_and(|x| self.nodes[x].kind == Kind::LinkOpen);
                    if doubled {
                        wikilinks.push(n, Opener::Image);
                    }
                    links.push(n, Opener::Image);
                }
                Kind::LinkClose { could_be_ref } => {
                    self.make_text(n);
                    let top = links.pop();
                    let doubled = self.nodes[n]
                        .next
                        .is_some_and(|x| matches!(self.nodes[x].kind, Kind::LinkClose { .. }));
                    if doubled && let Some(link) = self.wikilink(n, prev, &mut wikilinks) {
                        // Its own brackets, and those inside it, open nothing else.
                        links.pop_from(link);
                        if matches!(self.nodes[link].kind, Kind::Link(..)) {
                            links.disable_links();
                        }
                        // The innermost one counts. An image around it would read it all again.
                        wikilinks.clear();
                        prev = Some(link);
                        cur = self.nodes[link].next;
                        continue;
                    }
                    if let Some((opener, ty)) = top
                        && ty != Opener::Disabled
                    {
                        let next = self.nodes[n].next;
                        let close_end = self.nodes[n].end;
                        if let Some((after_ix, dest, title)) =
                            scan::inline_link_tail(&self.lines.text, close_end)
                        {
                            let after = self.skip_to(next, after_ix);
                            if let Some(p) = prev {
                                self.nodes[p].next = None;
                            }
                            let dest = unescape(&self.lines.text[dest.0..dest.1], true);
                            let title = title.map_or_else(String::new, |(s, e)| {
                                unescape(&self.lines.text[s + 1..e - 1], false)
                            });
                            self.nodes[opener].kind = if ty == Opener::Image {
                                Kind::Image(LinkKind::Inline, dest, title)
                            } else {
                                Kind::Link(LinkKind::Inline, dest, title)
                            };
                            self.nodes[opener].child = self.nodes[opener].next;
                            self.nodes[opener].next = after;
                            self.nodes[opener].end = after_ix;
                            if ty == Opener::Link {
                                links.disable_links();
                                wikilinks.disable_links();
                            }
                            n = opener;
                            prev = Some(n);
                            cur = self.nodes[n].next;
                            continue;
                        }

                        // A reference link: full `[text][label]`, collapsed `[text][]` or
                        // shortcut `[text]`.
                        let text = &self.lines.text;
                        let mut label_end = None;
                        let (after, kind, label) = if text.get(close_end) == Some(&b'[') {
                            if text.get(close_end + 1) == Some(&b']') {
                                if !could_be_ref {
                                    prev = Some(n);
                                    cur = self.nodes[n].next;
                                    continue;
                                }
                                (self.skip_to(next, close_end + 2), LinkKind::Collapsed, None)
                            } else if let Some((end, label)) = scan::link_label(text, close_end)
                                && !(label.len() > 1 && label.first() == Some(&b'^'))
                            {
                                // Mark the label's closing bracket so it is not tried again.
                                let label_close = {
                                    let mut s = next;
                                    let mut found = None;
                                    while let Some(x) = s {
                                        if self.nodes[x].start == end - 1 {
                                            found = Some(x);
                                            break;
                                        }
                                        s = self.nodes[x].next;
                                    }
                                    found
                                };
                                let Some(label_close) = label_close else {
                                    prev = Some(n);
                                    cur = self.nodes[n].next;
                                    continue;
                                };
                                self.nodes[label_close].kind = Kind::LinkClose {
                                    could_be_ref: false,
                                };
                                label_end = Some(end);
                                (
                                    self.nodes[label_close].next,
                                    LinkKind::Reference,
                                    Some(label.to_vec()),
                                )
                            } else {
                                if !could_be_ref {
                                    prev = Some(n);
                                    cur = self.nodes[n].next;
                                    continue;
                                }
                                (next, LinkKind::Shortcut, None)
                            }
                        } else {
                            if !could_be_ref {
                                prev = Some(n);
                                cur = self.nodes[n].next;
                                continue;
                            }
                            (next, LinkKind::Shortcut, None)
                        };

                        let (label, end) = match label {
                            Some(label) => (Some(label), label_end.expect("label end")),
                            None => {
                                // The link text itself is the label.
                                let label_start = self.nodes[opener].end - 1;
                                match scan::link_label(&self.lines.text, label_start) {
                                    Some((e, l)) if e == close_end => (Some(l.to_vec()), e),
                                    _ => (None, close_end),
                                }
                            }
                        };

                        if let Some(label) = label {
                            if label.len() > 1 && label.first() == Some(&b'^') {
                                // A footnote reference.
                                let name = String::from_utf8_lossy(&label[1..]).into_owned();
                                let foot = if ty == Opener::Image {
                                    // The `!` stays text.
                                    let bang = opener;
                                    self.nodes[bang].end = self.nodes[bang].start + 1;
                                    self.nodes[bang].next = Some(n);
                                    self.nodes[n].start = self.nodes[bang].start + 1;
                                    n
                                } else {
                                    opener
                                };
                                self.nodes[foot].kind = Kind::FootnoteReference(name);
                                self.nodes[foot].child = None;
                                self.nodes[foot].next = next;
                                self.nodes[foot].end = end;
                                links.clear();
                                prev = Some(foot);
                                cur = next;
                                continue;
                            }
                            let key = scan::normalize_label(&label);
                            if let Some(def) = self.refs.get(&key) {
                                let (dest, title) = (def.dest.clone(), def.title.clone());
                                self.nodes[opener].kind = if ty == Opener::Image {
                                    Kind::Image(kind, dest, title)
                                } else {
                                    Kind::Link(kind, dest, title)
                                };
                                let label_node = self.nodes[opener].next;
                                self.nodes[opener].next = after;
                                if label_node != Some(n) {
                                    self.nodes[opener].child = label_node;
                                    if let Some(p) = prev {
                                        self.nodes[p].next = None;
                                    }
                                }
                                self.nodes[opener].end = end;
                                if ty == Opener::Link {
                                    links.disable_links();
                                    wikilinks.disable_links();
                                }
                                n = opener;
                                prev = Some(n);
                                cur = self.nodes[n].next;
                                continue;
                            }
                        }
                    }
                }
                _ => {}
            }
            prev = Some(n);
            cur = self.nodes[n].next;
        }
    }

    /// The first `|` from the node `first` on and before `end`. One inside code, math, HTML or a
    /// link is a part of that, which binds tighter than the brackets around it.
    fn wikilink_separator(&self, first: usize, end: usize) -> Option<usize> {
        let mut next = Some(first);
        while let Some(n) = next {
            let node = &self.nodes[n];
            if node.start >= end {
                break;
            }
            let is_resolved = matches!(
                node.kind,
                Kind::Code
                    | Kind::Math { .. }
                    | Kind::InlineHtml
                    | Kind::Link(..)
                    | Kind::Image(..)
                    | Kind::FootnoteReference(_)
            );
            if !is_resolved {
                let text = &self.lines.text[node.start..node.end.min(end)];
                if let Some(at) = text.iter().position(|&b| b == b'|') {
                    return Some(node.start + at);
                }
            }
            next = node.next;
        }
        None
    }

    /// `[[target]]` or `[[target|shown text]]`, closed by the `]` at `close` and the one after.
    fn wikilink(
        &mut self,
        close: usize,
        prev: Option<usize>,
        openers: &mut Openers,
    ) -> Option<usize> {
        let (opener, ty) = openers.pop()?;
        if ty == Opener::Disabled {
            return None;
        }
        let body = self.nodes[opener].next.and_then(|x| self.nodes[x].next)?;
        let body_start = self.nodes[body].start;
        let body_end = self.nodes[close].start;
        if body_end < body_start {
            return None;
        }
        let pipe = self.wikilink_separator(body, body_end);
        let text = |end: usize| String::from_utf8_lossy(&self.lines.text[body_start..end]);
        let (shown_node, target) = match pipe {
            Some(at) => {
                let target = text(at).into_owned();
                if target.is_empty() {
                    return None;
                }
                let rest = at + 1;
                // An empty label shows nothing; it has no node of its own to start at.
                if rest >= body_end {
                    (None, target)
                } else {
                    let node = self.skip_to(Some(body), rest)?;
                    if self.nodes[node].kind == Kind::Text {
                        self.nodes[node].start = rest;
                    }
                    (Some(node), target)
                }
            }
            None => {
                let target = text(body_end).into_owned();
                if target.is_empty() {
                    return None;
                }
                let node = self.nodes.len();
                self.nodes.push(Node {
                    kind: Kind::Text,
                    start: body_start,
                    end: body_end,
                    next: None,
                    child: None,
                });
                (Some(node), target)
            }
        };
        if let Some(p) = prev {
            self.nodes[p].next = None;
        }
        let image = ty == Opener::Image;
        let kind = LinkKind::WikiLink {
            has_pothole: pipe.is_some(),
        };
        self.nodes[opener].kind = if image {
            Kind::Image(kind, target, String::new())
        } else {
            Kind::Link(kind, target, String::new())
        };
        self.nodes[opener].child = shown_node;
        let after_second = self.nodes[close].next.and_then(|x| self.nodes[x].next);
        self.nodes[opener].next = after_second;
        self.nodes[opener].end = body_end + 2;
        Some(opener)
    }

    fn code_span(&mut self, open: usize, close: usize, backslash: bool) {
        if backslash {
            self.nodes[open].kind = Kind::Text;
            self.nodes[open].end = self.nodes[open].start + 1;
            self.nodes[open].next = Some(close);
            self.nodes[close].kind = Kind::Code;
            self.nodes[close].start = self.nodes[open].start + 1;
        } else {
            self.nodes[open].kind = Kind::Code;
            self.nodes[open].end = self.nodes[close].end;
            self.nodes[open].next = self.nodes[close].next;
        }
    }

    fn math_span(&mut self, open: usize, mut close: usize) {
        let is_math = |s: &Self, x: Option<usize>| {
            x.is_some_and(|x| matches!(s.nodes[x].kind, Kind::MaybeMath { .. }))
        };
        let start_display =
            self.nodes[open].next != Some(close) && is_math(self, self.nodes[open].next);
        let end_display = is_math(self, self.nodes[close].next);
        let display = start_display && end_display;
        if display {
            close = self.nodes[close].next.expect("display closer");
            self.nodes[open].end += 1;
        } else if self.nodes[open].end == self.nodes[close].start {
            // Inline math may not be empty.
            self.make_text(open);
            return;
        }
        self.nodes[open].kind = Kind::Math { display };
        self.nodes[open].end = self.nodes[close].end;
        self.nodes[open].next = self.nodes[close].next;
    }

    /// Resolves emphasis in the list of siblings starting at `first`, then in nested lists.
    /// Lists wait on an explicit stack, so deep nesting does not use the call stack.
    fn emphasis(&mut self, first: Option<usize>) {
        // Each list, and whether its emphasis is still to be resolved. The lists inside
        // emphasis the pass created are only searched for links and images, which resolve
        // their own text's emphasis.
        let mut work = vec![(first, true)];
        let mut nested = Vec::new();
        while let Some((list, resolve)) = work.pop() {
            if resolve {
                self.resolve_emphasis(list);
            }
            let mut walk = list;
            while let Some(n) = walk {
                let node = &self.nodes[n];
                if matches!(node.kind, Kind::Link(..) | Kind::Image(..)) {
                    nested.push((node.child, true));
                } else if let Some(child) = node.child
                    && !(resolve
                        && matches!(node.kind, Kind::Code | Kind::Math { .. } | Kind::InlineHtml))
                {
                    nested.push((Some(child), false));
                }
                walk = node.next;
            }
            // Visit the nested lists in document order.
            work.extend(nested.drain(..).rev());
        }
    }

    /// Resolves emphasis in the list of siblings starting at `first`.
    fn resolve_emphasis(&mut self, first: Option<usize>) {
        #[derive(Clone, Copy)]
        struct Delim {
            start: usize,
            count: usize,
            run_length: usize,
            c: u8,
            both: bool,
        }
        let mut stack: Vec<Delim> = Vec::new();
        // Lower bounds for searching the stack, per delimiter class. What finds no opener as a closer
        // alone finds none as both either, so it sets the bounds of both.
        const BOUNDS: usize = 14;
        let mut bounds = [0usize; BOUNDS];
        const UNDERSCORE_NOT_BOTH: usize = 0;
        const ASTERISK_NOT_BOTH: usize = 1;
        const ASTERISK_BASE: usize = 2;
        const UNDERSCORE_BASE: usize = 5;
        const CARET_NOT_BOTH: usize = 8;
        const CARET_BASE: usize = 9;
        // One tilde and two are different delimiters, which never match each other.
        const TILDES_BASE: usize = 11;

        let lower_bound = |bounds: &[usize; BOUNDS], c: u8, count: usize, both: bool| -> usize {
            match c {
                b'^' => {
                    let m = bounds[CARET_BASE + count % 3];
                    if both {
                        m
                    } else {
                        m.min(bounds[CARET_NOT_BOTH])
                    }
                }
                b'_' => {
                    let m = bounds[UNDERSCORE_BASE + count % 3];
                    if both {
                        m
                    } else {
                        m.min(bounds[UNDERSCORE_NOT_BOTH])
                    }
                }
                b'*' => {
                    let m = bounds[ASTERISK_BASE + count % 3];
                    if both {
                        m
                    } else {
                        m.min(bounds[ASTERISK_NOT_BOTH])
                    }
                }
                _ => bounds[TILDES_BASE + count],
            }
        };
        let set_bound =
            |bounds: &mut [usize; BOUNDS], c: u8, count: usize, both: bool, value: usize| match c {
                b'^' => {
                    bounds[CARET_BASE + count % 3] = value;
                    if !both {
                        bounds[CARET_NOT_BOTH] = value;
                    }
                }
                b'_' => {
                    bounds[UNDERSCORE_BASE + count % 3] = value;
                    if !both {
                        bounds[UNDERSCORE_NOT_BOTH] = value;
                    }
                }
                b'*' => {
                    bounds[ASTERISK_BASE + count % 3] = value;
                    if !both {
                        bounds[ASTERISK_NOT_BOTH] = value;
                    }
                }
                _ => bounds[TILDES_BASE + count] = value,
            };

        let mut prev: Option<usize> = None;
        let mut cur = first;
        while let Some(mut n) = cur {
            match self.nodes[n].kind {
                Kind::MaybeEmphasis {
                    mut count,
                    can_open,
                    can_close,
                } => {
                    let run_length = count;
                    let c = self.lines.text[self.nodes[n].start];
                    let both = can_open && can_close;
                    if can_close {
                        loop {
                            let low = stack.len().min(lower_bound(&bounds, c, run_length, both));
                            let found = stack[low..]
                                .iter()
                                .enumerate()
                                .rev()
                                .find(|(_, el)| {
                                    if c == b'~' && run_length != el.run_length {
                                        return false;
                                    }
                                    el.c == c
                                        && ((!both && !el.both)
                                            || (run_length + el.run_length) % 3 != 0
                                            || run_length % 3 == 0)
                                })
                                .map(|(i, el)| (i + low, *el));
                            let Some((index, el)) = found else {
                                set_bound(&mut bounds, c, run_length, both, stack.len());
                                break;
                            };
                            for above in &stack[index + 1..] {
                                for k in 0..above.count {
                                    self.nodes[above.start + k].kind = Kind::Text;
                                }
                            }
                            stack.truncate(index);
                            for bound in &mut bounds {
                                *bound = (*bound).min(index);
                            }

                            if let Some(p) = prev {
                                self.nodes[p].next = None;
                            }
                            let matched = count.min(el.count);
                            let mut end = n - 1;
                            let mut start = el.start + el.count;
                            let floor = el.start + el.count - matched;
                            while start > floor {
                                let inc = if start > floor + 1 { 2 } else { 1 };
                                let kind = match c {
                                    b'~' if inc == 2 => Kind::Strikethrough,
                                    b'~' => Kind::Subscript,
                                    b'^' => Kind::Superscript,
                                    _ if inc == 2 => Kind::Strong,
                                    _ => Kind::Emphasis,
                                };
                                let root = start - inc;
                                end += inc;
                                self.nodes[root].kind = kind;
                                self.nodes[root].end = self.nodes[end].end;
                                self.nodes[root].child = Some(start);
                                self.nodes[root].next = None;
                                start = root;
                            }
                            let outer = floor;
                            prev = Some(outer);
                            cur = self.nodes[n + matched - 1].next;
                            self.nodes[outer].next = cur;

                            if el.count > matched {
                                if el.c == b'~' {
                                    let bound = &mut bounds[TILDES_BASE + el.run_length];
                                    *bound = (*bound).min(stack.len());
                                }
                                stack.push(Delim {
                                    count: el.count - matched,
                                    ..el
                                });
                            }
                            count -= matched;
                            if count > 0 {
                                n = cur.expect("the rest of the run");
                            } else {
                                break;
                            }
                        }
                    }
                    if count > 0 {
                        if can_open {
                            if c == b'~' {
                                let bound = &mut bounds[TILDES_BASE + run_length];
                                *bound = (*bound).min(stack.len());
                            }
                            stack.push(Delim {
                                start: n,
                                count,
                                run_length,
                                c,
                                both,
                            });
                        } else {
                            for k in 0..count {
                                self.nodes[n + k].kind = Kind::Text;
                            }
                        }
                        let last = n + count - 1;
                        prev = Some(last);
                        cur = self.nodes[last].next;
                    }
                }
                Kind::HardBreak { backslash: true } => {
                    if self.nodes[n].next.is_none() {
                        // A backslash ending the block is just a backslash.
                        self.nodes[n].kind = Kind::Text;
                        self.nodes[n].end = self.nodes[n].start + 1;
                    }
                    prev = Some(n);
                    cur = self.nodes[n].next;
                }
                _ => {
                    prev = Some(n);
                    cur = self.nodes[n].next;
                }
            }
        }
        for el in stack {
            for k in 0..el.count {
                self.nodes[el.start + k].kind = Kind::Text;
            }
        }
    }

    /// Writes the events of the list of siblings starting at `first`. Open tags wait on an
    /// explicit stack, so deep nesting does not use the call stack.
    fn emit(&self, first: Option<usize>, out: &mut Vec<(Event<'a>, std::ops::Range<usize>)>) {
        let lines = self.lines;
        // Each open tag, its range and the sibling after its node.
        let mut open: Vec<(Tag<'a>, std::ops::Range<usize>, Option<usize>)> = Vec::new();
        let mut cur = first;
        loop {
            let Some(n) = cur else {
                let Some((tag, range, next)) = open.pop() else {
                    break;
                };
                out.push((Event::End(tag), range));
                cur = next;
                continue;
            };
            let node = &self.nodes[n];
            let range = lines.source_pos(node.start)..lines.source_pos(node.end);
            match &node.kind {
                Kind::SoftBreak => {
                    let (s, e) = lines.line_ending(node.start);
                    out.push((Event::SoftBreak, s..e));
                }
                Kind::HardBreak { .. } => {
                    let (_, e) = lines.line_ending(node.end - 1);
                    out.push((Event::HardBreak, lines.source_pos(node.start)..e));
                }
                Kind::Entity(value) => out.push((Event::Text(Cow::Owned(value.clone())), range)),
                Kind::Code => {
                    let raw = lines.str(node.start, node.end);
                    let ticks = raw.bytes().take_while(|&b| b == b'`').count();
                    let inner = &raw[ticks..raw.len() - ticks];
                    out.push((Event::Code(Cow::Owned(code_content(inner))), range));
                }
                Kind::Math { display } => {
                    let width = if *display { 2 } else { 1 };
                    let raw = lines.str(node.start + width, node.end - width).to_owned();
                    let event = if *display {
                        Event::DisplayMath(Cow::Owned(raw))
                    } else {
                        Event::InlineMath(Cow::Owned(raw))
                    };
                    out.push((event, range));
                }
                Kind::InlineHtml => out.push((
                    Event::InlineHtml(Cow::Owned(lines.str(node.start, node.end).to_owned())),
                    range,
                )),
                Kind::FootnoteReference(label) => {
                    out.push((Event::FootnoteReference(Cow::Owned(label.clone())), range));
                }
                Kind::Link(..)
                | Kind::Image(..)
                | Kind::Emphasis
                | Kind::Strong
                | Kind::Strikethrough
                | Kind::Superscript
                | Kind::Subscript => {
                    let tag = match &node.kind {
                        Kind::Link(kind, dest, title) => Tag::Link {
                            kind: *kind,
                            dest: Cow::Owned(dest.clone()),
                            title: Cow::Owned(title.clone()),
                        },
                        Kind::Image(kind, dest, title) => Tag::Image {
                            kind: *kind,
                            dest: Cow::Owned(dest.clone()),
                            title: Cow::Owned(title.clone()),
                        },
                        Kind::Emphasis => Tag::Emphasis,
                        Kind::Strong => Tag::Strong,
                        Kind::Strikethrough => Tag::Strikethrough,
                        Kind::Superscript => Tag::Superscript,
                        _ => Tag::Subscript,
                    };
                    out.push((Event::Start(tag.clone()), range.clone()));
                    open.push((tag, range, node.next));
                    cur = node.child;
                    continue;
                }
                _ => {
                    // Text, and anything left unresolved.
                    let text = lines.source_str(range.start, range.end);
                    out.push((Event::Text(Cow::Borrowed(text)), range));
                }
            }
            cur = node.next;
        }
    }
}

/// A code span's content: line endings become spaces, and one space is stripped from each
/// side when both sides have one and the content is not all spaces.
fn code_content(inner: &str) -> String {
    let joined: String = inner
        .chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    let bytes = joined.as_bytes();
    if bytes.len() >= 2
        && bytes[0] == b' '
        && bytes[bytes.len() - 1] == b' '
        && !bytes.iter().all(|&b| b == b' ')
    {
        joined[1..joined.len() - 1].to_owned()
    } else {
        joined
    }
}

/// Removes backslash escapes and decodes character references; for destinations, also drops
/// angle brackets.
pub fn unescape(raw: &[u8], destination: bool) -> String {
    let raw =
        if destination && raw.first() == Some(&b'<') && raw.last() == Some(&b'>') && raw.len() >= 2
        {
            &raw[1..raw.len() - 1]
        } else {
            raw
        };
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        match raw[i] {
            b'\\' if raw.get(i + 1).is_some_and(|&b| is_ascii_punctuation(b)) => {
                out.push(raw[i + 1] as char);
                i += 2;
            }
            b'&' => match scan_entity(&raw[i..]) {
                Some((n, value)) => {
                    out.push_str(&value);
                    i += n;
                }
                None => {
                    out.push('&');
                    i += 1;
                }
            },
            _ => {
                let len = utf8_len(raw[i]);
                out.push_str(std::str::from_utf8(&raw[i..(i + len).min(raw.len())]).unwrap_or(""));
                i += len;
            }
        }
    }
    out
}

fn utf8_len(first: u8) -> usize {
    match first {
        0..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    }
}

/// Reads the inline content of a leaf block's lines into events.
pub fn parse<'a>(
    source: &'a str,
    segs: &[Seg],
    refs: &HashMap<String, LinkDef>,
    keep_end: bool,
    out: &mut Vec<(Event<'a>, std::ops::Range<usize>)>,
) {
    if segs.is_empty() {
        return;
    }
    let lines = Lines::new(source, segs);
    let mut inline = Inline {
        lines: &lines,
        nodes: Vec::new(),
        refs,
        keep_end,
    };
    inline.scan();
    if inline.nodes.is_empty() {
        return;
    }
    inline.first_pass();
    inline.emphasis(Some(0));
    inline.emit(Some(0), out);
}
