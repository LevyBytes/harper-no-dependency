//! A CommonMark parser with the GitHub extensions (tables, strikethrough, task lists,
//! footnotes), math, metadata blocks, heading attributes, definition lists, superscript,
//! subscript and wikilinks, written for Harper with no dependencies.
//!
//! [`parse`] returns events with the byte range of the source each one covers, and
//! [`push_html`] renders events as sanitized HTML.

mod block;
mod chars;
mod inline;
mod render;
mod scan;

use std::borrow::Cow;
use std::ops::Range;

pub use render::push_html;
pub use scan::Alignment;

/// How a link was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// `[text](destination)`
    Inline,
    /// `[text][label]`
    Reference,
    /// `[label][]`
    Collapsed,
    /// `[label]`
    Shortcut,
    /// `<scheme:address>`
    Autolink,
    /// `<name@example.com>`
    Email,
    /// `[[target]]` or `[[target|text]]`
    WikiLink { has_pothole: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeBlockKind<'a> {
    Indented,
    /// A fenced block with its info string.
    Fenced(Cow<'a, str>),
}

/// A block or inline element that contains other events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tag<'a> {
    Paragraph,
    Heading(u8),
    BlockQuote,
    CodeBlock(CodeBlockKind<'a>),
    HtmlBlock,
    /// A list, with its first number when ordered.
    List(Option<u64>),
    Item,
    FootnoteDefinition(Cow<'a, str>),
    Table(Vec<Alignment>),
    TableHead,
    TableRow,
    TableCell,
    Emphasis,
    Strong,
    Strikethrough,
    Superscript,
    Subscript,
    Link {
        kind: LinkKind,
        dest: Cow<'a, str>,
        title: Cow<'a, str>,
    },
    Image {
        kind: LinkKind,
        dest: Cow<'a, str>,
        title: Cow<'a, str>,
    },
    MetadataBlock,
    DefinitionList,
    DefinitionListTitle,
    DefinitionListDefinition,
}

/// One step of a parsed document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event<'a> {
    Start(Tag<'a>),
    End(Tag<'a>),
    /// Text, with escapes and character references resolved.
    Text(Cow<'a, str>),
    Code(Cow<'a, str>),
    InlineMath(Cow<'a, str>),
    DisplayMath(Cow<'a, str>),
    /// A line of an HTML block.
    Html(Cow<'a, str>),
    InlineHtml(Cow<'a, str>),
    SoftBreak,
    HardBreak,
    Rule,
    TaskListMarker(bool),
    FootnoteReference(Cow<'a, str>),
}

/// Parses Markdown into events, each with the range of the source it covers.
pub fn parse(source: &str) -> Vec<(Event<'_>, Range<usize>)> {
    let tree = block::parse(source);
    let mut out = Vec::new();
    let emitter = Emitter {
        source,
        tree: &tree,
    };
    for &child in &tree.blocks[0].children {
        emitter.block(child, false, &mut out);
    }
    out
}

struct Emitter<'a, 'b> {
    source: &'a str,
    tree: &'b block::Tree,
}

impl<'a> Emitter<'a, '_> {
    fn inline(&self, segs: &[block::Seg], out: &mut Vec<(Event<'a>, Range<usize>)>) {
        inline::parse(self.source, segs, &self.tree.refs, false, out);
    }

    /// Lines of code, joined where they touch in the source. A CRLF line ending becomes its
    /// LF alone, and the spaces left from a partly used tab come first as their own text.
    fn code_lines(&self, segs: &[block::Seg], out: &mut Vec<(Event<'a>, Range<usize>)>) {
        let mut current: Option<(usize, usize)> = None;
        let flush = |current: &mut Option<(usize, usize)>, out: &mut Vec<_>| {
            if let Some((start, end)) = current.take() {
                out.push((
                    Event::Text(Cow::Borrowed(&self.source[start..end])),
                    start..end,
                ));
            }
        };
        let add =
            |start: usize, end: usize, current: &mut Option<(usize, usize)>, out: &mut Vec<_>| {
                match *current {
                    Some((s, e)) if e == start => *current = Some((s, end)),
                    _ => {
                        flush(current, out);
                        *current = Some((start, end));
                    }
                }
            };
        for seg in segs {
            if seg.pad > 0 {
                flush(&mut current, out);
                out.push((
                    Event::Text(Cow::Borrowed(&"   "[..seg.pad])),
                    seg.start..seg.start,
                ));
            }
            if seg.eol_end - seg.end == 2 {
                add(seg.start, seg.end, &mut current, out);
                add(seg.eol_end - 1, seg.eol_end, &mut current, out);
            } else {
                add(seg.start, seg.eol_end, &mut current, out);
            }
        }
        flush(&mut current, out);
    }

    /// Lines of an HTML block, each its own event, with a CRLF line ending split off as LF.
    fn html_lines(&self, segs: &[block::Seg], out: &mut Vec<(Event<'a>, Range<usize>)>) {
        for seg in segs {
            if seg.pad > 0 {
                out.push((
                    Event::Text(Cow::Borrowed(&"   "[..seg.pad])),
                    seg.start..seg.start,
                ));
            }
            let pieces: &[(usize, usize)] = if seg.eol_end - seg.end == 2 {
                &[(seg.start, seg.end), (seg.eol_end - 1, seg.eol_end)]
            } else {
                &[(seg.start, seg.eol_end)]
            };
            for &(s, e) in pieces {
                out.push((Event::Html(Cow::Borrowed(&self.source[s..e])), s..e));
            }
        }
    }

    fn wrap(
        &self,
        tag: Tag<'a>,
        range: Range<usize>,
        out: &mut Vec<(Event<'a>, Range<usize>)>,
        inner: impl FnOnce(&mut Vec<(Event<'a>, Range<usize>)>),
    ) {
        out.push((Event::Start(tag.clone()), range.clone()));
        inner(out);
        out.push((Event::End(tag), range));
    }

    /// Writes a block's events, with an explicit stack instead of recursion, so deeply nested
    /// containers cannot exhaust the call stack. `tight` drops the paragraph tags of a tight
    /// list item.
    fn block(&self, root: usize, tight: bool, out: &mut Vec<(Event<'a>, Range<usize>)>) {
        let mut stack = vec![Step::Enter(root, tight)];
        while let Some(step) = stack.pop() {
            match step {
                Step::Exit(event, range) => out.push((event, range)),
                Step::Enter(index, tight) => self.enter(index, tight, out, &mut stack),
            }
        }
    }

    /// Opens a container, queueing its children and its end, or writes a leaf block whole.
    fn enter(
        &self,
        index: usize,
        tight: bool,
        out: &mut Vec<(Event<'a>, Range<usize>)>,
        stack: &mut Vec<Step<'a>>,
    ) {
        use block::Kind;
        let b = &self.tree.blocks[index];
        if b.removed_or_empty() {
            return;
        }
        let range = b.start..b.end;
        // Children are pushed in reverse, so the first is entered first.
        let open = |out: &mut Vec<(Event<'a>, Range<usize>)>,
                    stack: &mut Vec<Step<'a>>,
                    tag: Option<Tag<'a>>,
                    children: &mut dyn Iterator<Item = usize>,
                    child_tight: bool| {
            if let Some(tag) = tag {
                out.push((Event::Start(tag.clone()), range.clone()));
                stack.push(Step::Exit(Event::End(tag), range.clone()));
            }
            let children: Vec<usize> = children.collect();
            stack.extend(
                children
                    .into_iter()
                    .rev()
                    .map(|child| Step::Enter(child, child_tight)),
            );
        };
        let all = || b.children.iter().copied();
        match &b.kind {
            Kind::Document => open(out, stack, None, &mut all(), false),
            Kind::BlockQuote => open(out, stack, Some(Tag::BlockQuote), &mut all(), false),
            Kind::List { start, tight, .. } => {
                open(out, stack, Some(Tag::List(*start)), &mut all(), *tight)
            }
            Kind::Item { task, .. } => {
                let Some((checked, s, e)) = *task else {
                    open(out, stack, Some(Tag::Item), &mut all(), tight);
                    return;
                };
                let marker = (Event::TaskListMarker(checked), s..e);
                // In a loose list the marker goes inside the item's first paragraph.
                let first = b
                    .children
                    .iter()
                    .copied()
                    .find(|&c| !self.tree.blocks[c].removed_or_empty());
                match first.map(|c| (c, &self.tree.blocks[c])) {
                    Some((
                        c,
                        block::Block {
                            kind: Kind::Paragraph { segs },
                            start,
                            end,
                            ..
                        },
                    )) if !tight => {
                        out.push((Event::Start(Tag::Item), range.clone()));
                        self.wrap(Tag::Paragraph, *start..*end, out, |out| {
                            out.push(marker);
                            self.inline(segs, out);
                        });
                        stack.push(Step::Exit(Event::End(Tag::Item), range.clone()));
                        open(out, stack, None, &mut all().filter(|&x| x != c), tight);
                    }
                    _ => {
                        out.push((Event::Start(Tag::Item), range.clone()));
                        out.push(marker);
                        stack.push(Step::Exit(Event::End(Tag::Item), range.clone()));
                        open(out, stack, None, &mut all(), tight);
                    }
                }
            }
            Kind::FootnoteDefinition { label, .. } => {
                let tag = Tag::FootnoteDefinition(Cow::Owned(label.clone()));
                open(out, stack, Some(tag), &mut all(), false);
            }
            Kind::DefinitionList { tight } => {
                open(out, stack, Some(Tag::DefinitionList), &mut all(), *tight)
            }
            Kind::DefinitionTitle { segs } => {
                self.wrap(Tag::DefinitionListTitle, range, out, |out| {
                    self.inline(segs, out)
                });
            }
            Kind::Definition { .. } => open(
                out,
                stack,
                Some(Tag::DefinitionListDefinition),
                &mut all(),
                tight,
            ),
            Kind::Paragraph { segs } => {
                if tight {
                    self.inline(segs, out);
                } else {
                    self.wrap(Tag::Paragraph, range, out, |out| self.inline(segs, out));
                }
            }
            Kind::Heading { level, segs, atx } => {
                self.wrap(Tag::Heading(*level), range, out, |out| {
                    inline::parse(self.source, segs, &self.tree.refs, *atx, out);
                });
            }
            Kind::IndentedCode { segs } => {
                self.wrap(Tag::CodeBlock(CodeBlockKind::Indented), range, out, |out| {
                    self.code_lines(segs, out);
                });
            }
            Kind::FencedCode { info, segs, .. } => {
                let info_text = self.source[info.0..info.1].trim();
                let tag = Tag::CodeBlock(CodeBlockKind::Fenced(Cow::Owned(inline::unescape(
                    info_text.as_bytes(),
                    false,
                ))));
                self.wrap(tag, range, out, |out| self.code_lines(segs, out));
            }
            Kind::HtmlBlock { segs, .. } => {
                self.wrap(Tag::HtmlBlock, range, out, |out| self.html_lines(segs, out));
            }
            Kind::Rule => out.push((Event::Rule, range)),
            Kind::Table { aligns, rows, .. } => {
                self.wrap(Tag::Table(aligns.clone()), range, out, |out| {
                    for (i, row) in rows.iter().enumerate() {
                        let tag = if i == 0 {
                            Tag::TableHead
                        } else {
                            Tag::TableRow
                        };
                        self.wrap(tag, row.start..row.end, out, |out| {
                            for cell in &row.cells {
                                let seg = block::Seg::new(cell.start, cell.end, cell.end);
                                let cell_range = cell.outer_start..cell.outer_end;
                                self.wrap(Tag::TableCell, cell_range, out, |out| {
                                    if cell.end > cell.start {
                                        let from = out.len();
                                        self.inline(&[seg], out);
                                        // A pipe escaped to stay in its cell is a plain pipe,
                                        // in code spans too.
                                        for (event, _) in &mut out[from..] {
                                            if let Event::Code(text) = event
                                                && text.contains("\\|")
                                            {
                                                *text = Cow::Owned(text.replace("\\|", "|"));
                                            }
                                        }
                                    }
                                });
                            }
                        });
                    }
                });
            }
            Kind::Metadata { segs } => {
                self.wrap(Tag::MetadataBlock, range, out, |out| {
                    self.code_lines(segs, out)
                });
            }
        }
    }
}

/// A step of writing the block tree: enter a block, or close a container already opened.
enum Step<'a> {
    Enter(usize, bool),
    Exit(Event<'a>, Range<usize>),
}

#[cfg(test)]
mod tests;
