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

    fn children(&self, block: usize, tight: bool, out: &mut Vec<(Event<'a>, Range<usize>)>) {
        for &child in &self.tree.blocks[block].children {
            self.block(child, tight, out);
        }
    }

    /// Writes a block's events. `tight` drops the paragraph tags of a tight list item.
    fn block(&self, index: usize, tight: bool, out: &mut Vec<(Event<'a>, Range<usize>)>) {
        use block::Kind;
        let b = &self.tree.blocks[index];
        if b.removed_or_empty() {
            return;
        }
        let range = b.start..b.end;
        match &b.kind {
            Kind::Document => self.children(index, false, out),
            Kind::BlockQuote => {
                self.wrap(Tag::BlockQuote, range, out, |out| {
                    self.children(index, false, out)
                });
            }
            Kind::List { start, tight, .. } => {
                let tight = *tight;
                self.wrap(Tag::List(*start), range, out, |out| {
                    self.children(index, tight, out)
                });
            }
            Kind::Item { task, .. } => {
                self.wrap(Tag::Item, range, out, |out| {
                    let Some((checked, s, e)) = *task else {
                        self.children(index, tight, out);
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
                            self.wrap(Tag::Paragraph, *start..*end, out, |out| {
                                out.push(marker);
                                self.inline(segs, out);
                            });
                            for &child in b.children.iter().filter(|&&x| x != c) {
                                self.block(child, tight, out);
                            }
                        }
                        _ => {
                            out.push(marker);
                            self.children(index, tight, out);
                        }
                    }
                });
            }
            Kind::FootnoteDefinition { label, .. } => {
                let tag = Tag::FootnoteDefinition(Cow::Owned(label.clone()));
                self.wrap(tag, range, out, |out| self.children(index, false, out));
            }
            Kind::DefinitionList { tight } => {
                let tight = *tight;
                self.wrap(Tag::DefinitionList, range, out, |out| {
                    self.children(index, tight, out);
                });
            }
            Kind::DefinitionTitle { segs } => {
                self.wrap(Tag::DefinitionListTitle, range, out, |out| {
                    self.inline(segs, out)
                });
            }
            Kind::Definition { .. } => {
                self.wrap(Tag::DefinitionListDefinition, range, out, |out| {
                    self.children(index, tight, out);
                });
            }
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
            Kind::Table { aligns, rows } => {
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
                                        self.inline(&[seg], out);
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

#[cfg(test)]
mod tests;
