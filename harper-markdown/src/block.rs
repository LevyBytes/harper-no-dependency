//! Block structure: splits the source into container and leaf blocks, line by line.

use std::collections::HashMap;

use crate::scan::{
    self, Alignment, closing_fence, code_fence, footnote_definition, html_block_end,
    html_block_start, is_blank, line_end, list_marker, setext_underline, table_delimiter_row,
    thematic_break,
};

/// The most empty cells added to a table's short rows, which keeps a wide header from
/// multiplying into a huge table.
const MAX_PADDED_CELLS: usize = 1 << 18;

/// A piece of one line that belongs to a block: content `[start, end)` and its line ending
/// `[end, eol_end)`. `pad` counts the columns of a tab that a container's indentation only
/// partly used, which stand before the content as spaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seg {
    pub start: usize,
    pub end: usize,
    pub eol_end: usize,
    pub pad: usize,
}

impl Seg {
    pub fn new(start: usize, end: usize, eol_end: usize) -> Self {
        Self {
            start,
            end,
            eol_end,
            pad: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Row {
    pub start: usize,
    pub end: usize,
    pub cells: Vec<Cell>,
}

/// A table cell: its content, trimmed of surrounding spaces, and its range with them.
#[derive(Debug, Clone, Copy)]
pub struct Cell {
    pub start: usize,
    pub end: usize,
    pub outer_start: usize,
    pub outer_end: usize,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Document,
    BlockQuote,
    List {
        start: Option<u64>,
        delim: u8,
        tight: bool,
    },
    Item {
        indent: usize,
        blank_start: bool,
        line: usize,
        task: Option<(bool, usize, usize)>,
    },
    FootnoteDefinition {
        label: String,
    },
    DefinitionList {
        tight: bool,
    },
    DefinitionTitle {
        segs: Vec<Seg>,
    },
    Definition {
        indent: usize,
        blank_start: bool,
        line: usize,
    },
    Paragraph {
        segs: Vec<Seg>,
    },
    Heading {
        level: u8,
        segs: Vec<Seg>,
        /// Whether the heading was written with `#`.
        atx: bool,
    },
    IndentedCode {
        segs: Vec<Seg>,
    },
    FencedCode {
        c: u8,
        len: usize,
        indent: usize,
        info: (usize, usize),
        segs: Vec<Seg>,
    },
    HtmlBlock {
        kind: u8,
        segs: Vec<Seg>,
    },
    Rule,
    Table {
        aligns: Vec<Alignment>,
        rows: Vec<Row>,
        /// Empty cells added to short rows so far, limited by [`MAX_PADDED_CELLS`].
        padded: usize,
    },
    Metadata {
        segs: Vec<Seg>,
    },
}

impl Kind {
    fn is_container(&self) -> bool {
        matches!(
            self,
            Kind::Document
                | Kind::BlockQuote
                | Kind::List { .. }
                | Kind::Item { .. }
                | Kind::FootnoteDefinition { .. }
                | Kind::DefinitionList { .. }
                | Kind::Definition { .. }
        )
    }
}

#[derive(Debug, Clone)]
pub struct Block {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    pub children: Vec<usize>,
    last_line_blank: bool,
    removed: bool,
}

impl Block {
    fn kind_has_task(&self) -> bool {
        matches!(self.kind, Kind::Item { task: Some(_), .. })
    }

    /// Whether the block was dropped, as a paragraph made only of link reference definitions.
    pub fn removed_or_empty(&self) -> bool {
        self.removed
    }
}

/// A link reference definition's destination and title.
#[derive(Debug, Clone)]
pub struct LinkDef {
    pub dest: String,
    pub title: String,
}

pub struct Tree {
    pub blocks: Vec<Block>,
    pub refs: HashMap<String, LinkDef>,
}

/// Where a line is being read: a byte position and a column, with part of a tab possibly
/// already used up by a container's indentation.
#[derive(Debug, Clone, Copy)]
struct Cursor {
    pos: usize,
    col: usize,
    /// Columns of the tab at `pos` already consumed.
    partial: usize,
}

fn tab_width(col: usize) -> usize {
    4 - col % 4
}

impl Cursor {
    fn new(pos: usize) -> Self {
        Self {
            pos,
            col: 0,
            partial: 0,
        }
    }

    /// Columns of whitespace ahead, and the position of the first other byte.
    fn indent(&self, line: &[u8]) -> (usize, usize) {
        let mut cols = 0;
        let mut i = self.pos;
        let mut col = self.col;
        if self.partial > 0 && line.get(i) == Some(&b'\t') {
            cols += tab_width(col) - self.partial;
            col += tab_width(col);
            i += 1;
        }
        while let Some(&b) = line.get(i) {
            match b {
                b' ' => {
                    cols += 1;
                    col += 1;
                }
                b'\t' => {
                    let w = tab_width(col);
                    cols += w;
                    col += w;
                }
                _ => break,
            }
            i += 1;
        }
        (cols, i)
    }

    /// Whether `n` columns of whitespace are ahead, reading no more than those.
    fn has_indent(&self, line: &[u8], n: usize) -> bool {
        let mut ahead = Self { ..*self };
        let mut cols = 0;
        while cols < n {
            match line.get(ahead.pos) {
                Some(b' ') => cols += 1,
                Some(b'\t') => cols += tab_width(ahead.col) - ahead.partial,
                _ => return false,
            }
            ahead.col += if line[ahead.pos] == b'\t' {
                tab_width(ahead.col)
            } else {
                1
            };
            ahead.partial = 0;
            ahead.pos += 1;
        }
        true
    }

    /// Consumes `n` columns of whitespace, stopping early at other bytes.
    fn advance_cols(&mut self, line: &[u8], mut n: usize) {
        while n > 0 {
            match line.get(self.pos) {
                Some(b' ') => {
                    self.pos += 1;
                    self.col += 1;
                    n -= 1;
                }
                Some(b'\t') => {
                    let left = tab_width(self.col) - self.partial;
                    if n >= left {
                        n -= left;
                        self.col += tab_width(self.col);
                        self.pos += 1;
                        self.partial = 0;
                    } else {
                        self.partial += n;
                        n = 0;
                    }
                }
                _ => break,
            }
        }
    }

    fn skip_ws(&mut self, line: &[u8]) {
        let (cols, _) = self.indent(line);
        self.advance_cols(line, cols);
    }

    fn advance_bytes(&mut self, n: usize) {
        self.pos += n;
        self.col += n;
        self.partial = 0;
    }

    /// Consumes one optional space after a `>`; a tab counts as one column.
    fn optional_space(&mut self, line: &[u8]) {
        if matches!(line.get(self.pos), Some(b' ' | b'\t')) {
            self.advance_cols(line, 1);
        }
    }

    /// Where content starts: after a partly used tab, whose rest becomes padding.
    fn content(&self, line: &[u8]) -> (usize, usize) {
        if self.partial > 0 && line.get(self.pos) == Some(&b'\t') {
            (self.pos + 1, tab_width(self.col) - self.partial)
        } else {
            (self.pos, 0)
        }
    }
}

fn eol_len(bytes: &[u8]) -> usize {
    match bytes {
        [b'\r', b'\n', ..] => 2,
        [b'\r' | b'\n', ..] => 1,
        _ => 0,
    }
}

fn trim_trailing(bytes: &[u8], is_trimmed: impl Fn(u8) -> bool) -> usize {
    bytes.len() - bytes.iter().rev().take_while(|&&b| is_trimmed(b)).count()
}

/// Finds a trailing `{...}` attribute block, returning where its `{` is.
fn attribute_block(heading: &[u8]) -> Option<usize> {
    let mut ix = trim_trailing(heading, |b| matches!(b, b'\n' | b'\r' | b' ' | b'\t'));
    if ix == 0 || heading[ix - 1] != b'}' {
        return None;
    }
    ix -= 1;
    ix = trim_trailing(&heading[..ix], |b| {
        !matches!(b, b'{' | b'}' | b'<' | b'>' | b'\\' | b'\n' | b'\r')
    });
    (ix > 0 && heading[ix - 1] == b'{').then(|| ix - 1)
}

/// The content of an ATX heading line, after the `#` run: its start and end.
fn atx_content(bytes: &[u8], after_hashes: usize, end: usize) -> (usize, usize) {
    let mut start = after_hashes;
    while start < end && matches!(bytes[start], b' ' | b'\t') {
        start += 1;
    }
    let content_end = attribute_block(&bytes[start..end]).map_or(end, |open| start + open);
    let text = &bytes[start..content_end];
    // Spaces and tabs are trimmed; a closing `#` run goes when a space or tab precedes it or
    // it is all there is.
    let mut limit = trim_trailing(text, |b| matches!(b, b'\n' | b'\r' | b' ' | b'\t'));
    let closer = trim_trailing(&text[..limit], |b| b == b'#');
    if closer == 0 {
        limit = 0;
    } else {
        let spaces = closer - trim_trailing(&text[..closer], |b| matches!(b, b' ' | b'\t'));
        if spaces > 0 {
            limit = closer - spaces;
        }
    }
    (start, start + limit)
}

/// Whether a document starts with a metadata block: `---` or `+++` alone on its line, a non-blank
/// first line, and a closing line before the end.
fn metadata_opening(bytes: &[u8]) -> bool {
    let Some(&c) = bytes.first() else {
        return false;
    };
    if c != b'-' && c != b'+' {
        return false;
    }
    if bytes.iter().take_while(|&&b| b == c).count() != 3 {
        return false;
    }
    let first_end = line_end(bytes);
    if !bytes[3..first_end].iter().all(u8::is_ascii_whitespace) {
        return false;
    }
    let mut pos = first_end + eol_len(&bytes[first_end..]);
    let mut first_line = true;
    while pos < bytes.len() {
        let end = pos + line_end(&bytes[pos..]);
        let closed = metadata_closing(bytes, pos, c);
        if first_line {
            if closed || is_blank(&bytes[pos..end]) {
                return false;
            }
            first_line = false;
        }
        if closed {
            return true;
        }
        pos = end + eol_len(&bytes[end..]);
    }
    false
}

/// Whether the line at `pos` closes a metadata block of `c`.
fn metadata_closing(bytes: &[u8], pos: usize, c: u8) -> bool {
    let rest = &bytes[pos..];
    let mut run = rest.iter().take_while(|&&b| b == c).count();
    if run != 3 {
        if c != b'-' {
            return false;
        }
        run = rest.iter().take_while(|&&b| b == b'.').count();
        if run != 3 {
            return false;
        }
    }
    let spaces = rest[run..].iter().take_while(|&&b| b == b' ').count();
    matches!(rest.get(run + spaces), None | Some(b'\n' | b'\r'))
}

/// Whether a line, after its indentation, ends a table: anything that would end a paragraph,
/// with any list item and only the HTML blocks that may interrupt a paragraph.
fn table_interrupt(rest: &[u8]) -> bool {
    is_blank(rest)
        || thematic_break(rest).is_ok()
        || scan::atx_heading(rest).is_some()
        || code_fence(rest).is_some()
        || rest[0] == b'>'
        || list_marker(rest).is_some()
        || (rest[0] == b'<' && html_block_start(rest, true).is_some())
        || (rest[0] == b'[' && footnote_definition(rest).is_some())
}

/// A GitHub alert tag, such as `[!NOTE]`, alone on the rest of a block quote's first line.
fn alert_tag(rest: &[u8]) -> bool {
    let Some(inner) = rest.strip_prefix(b"[!") else {
        return false;
    };
    ["note", "tip", "important", "warning", "caution"]
        .iter()
        .any(|tag| {
            inner.len() > tag.len()
                && inner[..tag.len()].eq_ignore_ascii_case(tag.as_bytes())
                && inner[tag.len()] == b']'
                && inner[tag.len() + 1..].iter().all(u8::is_ascii_whitespace)
        })
}

struct Parser<'a> {
    bytes: &'a [u8],
    blocks: Vec<Block>,
    open: Vec<usize>,
    /// Where in `open` the block quotes are.
    open_quotes: Vec<usize>,
    refs: HashMap<String, LinkDef>,
    line_number: usize,
    /// Lines already consumed by a lookahead, such as a table's delimiter row.
    skip_until: usize,
    /// Whether the previous line was blank.
    previous_blank: bool,
    /// A block quote whose alert tag line allows the next line to continue it lazily.
    pending_alert: Option<usize>,
    /// A footnote definition with nothing after its colon, which the next line continues.
    footnote_carry: Option<usize>,
    /// Whether a blank line came since the last definition list definition was added.
    blank_since: bool,
    /// Whether an open block can have its `last_line_blank` set.
    open_blank: bool,
}

pub fn parse(text: &str) -> Tree {
    let bytes = text.as_bytes();
    let mut parser = Parser {
        bytes,
        blocks: vec![Block {
            kind: Kind::Document,
            start: 0,
            end: bytes.len(),
            children: Vec::new(),
            last_line_blank: false,
            removed: false,
        }],
        open: vec![0],
        open_quotes: Vec::new(),
        refs: HashMap::new(),
        line_number: 0,
        skip_until: 0,
        previous_blank: false,
        pending_alert: None,
        footnote_carry: None,
        blank_since: false,
        open_blank: false,
    };

    let mut pos = 0;
    while pos < bytes.len() {
        let end = pos + line_end(&bytes[pos..]);
        let eol_end = end + eol_len(&bytes[end..]);
        if pos >= parser.skip_until {
            parser.line(pos, end, eol_end);
        }
        parser.line_number += 1;
        pos = eol_end;
    }
    while parser.open.len() > 1 {
        parser.close_top();
    }
    let refs = std::mem::take(&mut parser.refs);
    Tree {
        blocks: parser.blocks,
        refs,
    }
}

impl Parser<'_> {
    fn new_block(&mut self, kind: Kind, start: usize, end: usize) -> usize {
        self.blocks.push(Block {
            kind,
            start,
            end,
            children: Vec::new(),
            last_line_blank: false,
            removed: false,
        });
        self.blocks.len() - 1
    }

    fn top(&self) -> usize {
        *self.open.last().expect("the document stays open")
    }

    fn last_child(&self, block: usize) -> Option<usize> {
        self.blocks[block]
            .children
            .iter()
            .rev()
            .copied()
            .find(|&c| !self.blocks[c].removed)
    }

    /// Whether `parent` may hold a child of this kind directly.
    fn can_contain(&self, parent: usize, child: &Kind) -> bool {
        match &self.blocks[parent].kind {
            Kind::List { .. } => matches!(child, Kind::Item { .. }),
            Kind::DefinitionList { .. } => match child {
                Kind::DefinitionTitle { .. } | Kind::Definition { .. } => true,
                // A paragraph after a definition may be the next title.
                Kind::Paragraph { .. } => self
                    .last_child(parent)
                    .is_some_and(|c| matches!(self.blocks[c].kind, Kind::Definition { .. })),
                _ => false,
            },
            kind => kind.is_container(),
        }
    }

    /// Adds a block as the last child of the innermost open container that can hold it,
    /// closing containers that cannot, and opens it.
    fn open_block(&mut self, kind: Kind, start: usize, end: usize) -> usize {
        while !self.can_contain(self.top(), &kind) {
            self.close_top();
        }
        let parent = self.top();
        let block = self.new_block(kind, start, end);
        self.blocks[parent].children.push(block);
        if matches!(self.blocks[block].kind, Kind::BlockQuote) {
            self.open_quotes.push(self.open.len());
        }
        self.open.push(block);
        block
    }

    /// Closes open blocks until `container` is the innermost.
    fn close_to(&mut self, container: usize) {
        while self.top() != container {
            self.close_top();
        }
    }

    fn close_top(&mut self) {
        let block = self.open.pop().expect("a block to close");
        if self.open_quotes.last() == Some(&self.open.len()) {
            self.open_quotes.pop();
        }
        if let Some(last) = self.last_child(block) {
            self.blocks[block].end = self.blocks[block].end.max(self.blocks[last].end);
        }
        match &self.blocks[block].kind {
            Kind::Paragraph { .. } => self.finish_paragraph(block),
            Kind::IndentedCode { segs } => {
                // Trailing blank lines are not part of an indented code block.
                let keep = segs
                    .iter()
                    .rposition(|s| !is_blank(&self.bytes[s.start..s.end]))
                    .map_or(0, |i| i + 1);
                if let Kind::IndentedCode { segs } = &mut self.blocks[block].kind {
                    segs.truncate(keep);
                    if let Some(last) = segs.last() {
                        self.blocks[block].end = last.eol_end;
                    }
                }
            }
            Kind::List { .. } => self.finish_list(block),
            Kind::DefinitionList { .. } => self.finish_definition_list(block),
            _ => {}
        }
    }

    /// Takes link reference definitions off the start of a paragraph; removes the
    /// paragraph if nothing else is left.
    fn finish_paragraph(&mut self, block: usize) {
        let Kind::Paragraph { segs } = &self.blocks[block].kind else {
            return;
        };
        let segs = segs.clone();
        let consumed = self.take_reference_definitions(&segs);
        if consumed == segs.len() {
            self.blocks[block].removed = true;
            return;
        }
        if consumed > 0
            && let Kind::Paragraph { segs } = &mut self.blocks[block].kind
        {
            segs.drain(..consumed);
            self.blocks[block].start = segs[0].start;
        }
    }

    /// Reads link reference definitions at the start of these lines, returning how many
    /// whole lines they took.
    fn take_reference_definitions(&mut self, segs: &[Seg]) -> usize {
        if !self.bytes.get(segs[0].start).is_some_and(|&b| b == b'[') {
            return 0;
        }
        let mut text = Vec::new();
        let mut line_starts = Vec::new();
        for (i, seg) in segs.iter().enumerate() {
            if i > 0 {
                text.push(b'\n');
            }
            line_starts.push(text.len());
            text.extend_from_slice(&self.bytes[seg.start..seg.end]);
        }

        let mut lines_taken = 0;
        let mut at = 0;
        while at < text.len() {
            let Some((len, label, dest, title)) = scan::reference_definition(&text[at..]) else {
                break;
            };
            let key = scan::normalize_label(&label);
            let def = LinkDef {
                dest: crate::inline::unescape(&text[at + dest.0..at + dest.1], true),
                title: title.map_or_else(String::new, |(s, e)| {
                    crate::inline::unescape(&text[at + s + 1..at + e - 1], false)
                }),
            };
            if !key.is_empty() {
                self.refs.entry(key).or_insert(def);
            }
            at += len;
            if text.get(at) == Some(&b'\n') {
                at += 1;
            }
            lines_taken = line_starts.partition_point(|&s| s < at);
        }
        lines_taken.min(segs.len())
    }

    /// Whether a block, or the last child of a list, item or definition, down the chain,
    /// ends with a blank line. Walked with a loop, so nesting depth does not use the stack.
    fn ends_with_blank(&self, mut block: usize) -> bool {
        loop {
            let b = &self.blocks[block];
            if b.last_line_blank {
                return true;
            }
            match b.kind {
                Kind::List { .. } | Kind::Item { .. } | Kind::Definition { .. } => {
                    match self.last_child(block) {
                        Some(child) => block = child,
                        None => return false,
                    }
                }
                _ => return false,
            }
        }
    }

    fn finish_list(&mut self, list: usize) {
        let items: Vec<usize> = self.blocks[list].children.clone();
        let mut tight = true;
        'items: for (i, &item) in items.iter().enumerate() {
            let has_next_item = i + 1 < items.len();
            if self.blocks[item].last_line_blank && has_next_item {
                tight = false;
                break;
            }
            let children: Vec<usize> = self.blocks[item]
                .children
                .iter()
                .copied()
                .filter(|&c| !self.blocks[c].removed)
                .collect();
            for (j, &child) in children.iter().enumerate() {
                let has_next = j + 1 < children.len();
                if (has_next_item || has_next) && self.ends_with_blank(child) {
                    tight = false;
                    break 'items;
                }
            }
        }
        if let Kind::List { tight: t, .. } = &mut self.blocks[list].kind {
            *t = tight;
        }
    }

    fn finish_definition_list(&mut self, list: usize) {
        // Blank lines between the blocks of a definition make the list loose.
        let children: Vec<usize> = self.blocks[list].children.clone();
        let loose = children.iter().any(|&def| {
            matches!(self.blocks[def].kind, Kind::Definition { .. }) && {
                let inner: Vec<usize> = self.blocks[def]
                    .children
                    .iter()
                    .copied()
                    .filter(|&c| !self.blocks[c].removed)
                    .collect();
                inner
                    .iter()
                    .enumerate()
                    .any(|(j, &c)| j + 1 < inner.len() && self.ends_with_blank(c))
            }
        });
        if loose && let Kind::DefinitionList { tight } = &mut self.blocks[list].kind {
            *tight = false;
        }
        // A paragraph left at the end, which no definition followed, belongs after the list.
        if let Some(last) = self.last_child(list)
            && matches!(self.blocks[last].kind, Kind::Paragraph { .. })
        {
            self.blocks[list].children.retain(|&c| c != last);
            let parent = self.top();
            self.blocks[parent].children.push(last);
        }
    }

    fn set_blank(&mut self, container: usize, blank: bool) {
        if blank {
            self.open_blank = true;
            let exempt = match &self.blocks[container].kind {
                Kind::BlockQuote => true,
                Kind::Item { line, .. } | Kind::Definition { line, .. } => {
                    self.blocks[container].children.is_empty() && *line == self.line_number
                }
                _ => false,
            };
            self.blocks[container].last_line_blank = !exempt;
            if let Some(last) = self.blocks[container].children.last().copied() {
                self.blocks[last].last_line_blank = true;
            }
        } else {
            self.blank_since = false;
            // Every line of text comes here, and it can be in any number of blocks.
            if std::mem::take(&mut self.open_blank) {
                for &b in &self.open {
                    self.blocks[b].last_line_blank = false;
                }
            }
        }
    }

    /// Matches the open containers against a line, returning the cursor after their
    /// markers and the index in `open` of the last container that matched.
    fn match_containers(&self, start: usize, end: usize) -> (Cursor, usize) {
        let line = &self.bytes[..end];
        let mut cur = Cursor::new(start);
        let mut matched = 0;
        // Where the text after the markers and their whitespace starts, once it is known.
        let mut text_start = None;
        for i in 1..self.open.len() {
            let b = self.open[i];
            let ok = match &self.blocks[b].kind {
                Kind::BlockQuote => {
                    let (ind, p) = cur.indent(line);
                    if ind <= 3 && line.get(p) == Some(&b'>') {
                        cur.skip_ws(line);
                        cur.advance_bytes(1);
                        cur.optional_space(line);
                        text_start = None;
                        true
                    } else {
                        false
                    }
                }
                Kind::List { .. }
                | Kind::DefinitionList { .. }
                | Kind::FootnoteDefinition { .. } => true,
                Kind::Item { indent, .. } | Kind::Definition { indent, .. } => {
                    if *text_start.get_or_insert_with(|| cur.indent(line).1) >= end {
                        return (cur, self.last_continued_by_blank(i));
                    }
                    if cur.has_indent(line, *indent) {
                        cur.advance_cols(line, *indent);
                        true
                    } else {
                        false
                    }
                }
                _ => break,
            };
            if !ok {
                break;
            }
            matched = i;
        }
        (cur, matched)
    }

    /// The index in `open` of the last container that the blank rest of a line continues, when
    /// the ones before `from` match. It continues all but block quotes, so that a run of blank
    /// lines does not visit every open container again for each of them.
    fn last_continued_by_blank(&self, from: usize) -> usize {
        let next_quote = self.open_quotes.partition_point(|&quote| quote < from);
        if let Some(quote) = self.open_quotes.get(next_quote) {
            return quote - 1;
        }
        // Only the innermost block can be a leaf, or have nothing in it yet.
        let innermost = &self.blocks[self.top()];
        let continued = match innermost.kind {
            Kind::Item { blank_start, .. } | Kind::Definition { blank_start, .. } => {
                !(blank_start && innermost.children.is_empty())
            }
            ref kind => kind.is_container(),
        };
        self.open.len() - 1 - usize::from(!continued)
    }

    /// Counts the cells of a possible table header line.
    fn header_cells(&self, start: usize, end: usize) -> Option<usize> {
        let line = &self.bytes[start..end];
        let mut pipes = 0;
        let mut last_pipe = 0;
        for (i, &b) in line.iter().enumerate() {
            if b == b'|' && (i == 0 || line[i - 1] != b'\\') {
                pipes += 1;
                last_pipe = i;
            }
        }
        if pipes == 0 {
            return None;
        }
        let backslashes = line.iter().rev().take_while(|&&b| b == b'\\').count();
        if backslashes % 2 == 1 {
            return None;
        }
        let first = line
            .iter()
            .position(|&b| b != b' ' && b != b'\t')
            .unwrap_or(0);
        if line[first] == b'|' {
            pipes -= 1;
        }
        Some(if is_blank(&line[last_pipe + 1..]) {
            pipes
        } else {
            pipes + 1
        })
    }

    /// Whether the line at `start..end` is a table header, with the delimiter row on the next
    /// line; returns the alignments and where the delimiter row's line ends.
    fn table_header(
        &self,
        start: usize,
        end: usize,
        eol_end: usize,
    ) -> Option<(Vec<Alignment>, usize)> {
        let cells = self.header_cells(start, end)?;
        if eol_end >= self.bytes.len() {
            return None;
        }
        let next_end = eol_end + line_end(&self.bytes[eol_end..]);
        let (cur, matched) = self.match_containers(eol_end, next_end);
        let top_container = self
            .open
            .iter()
            .rposition(|&b| self.blocks[b].kind.is_container())
            .unwrap_or(0);
        if matched != top_container {
            return None;
        }
        let (ind, p) = cur.indent(&self.bytes[..next_end]);
        if ind > 3 {
            return None;
        }
        let aligns = table_delimiter_row(&self.bytes[p..next_end])?;
        (aligns.len() == cells).then(|| (aligns, next_end + eol_len(&self.bytes[next_end..])))
    }

    /// Splits a table row into cells at unescaped pipes.
    /// Also returns how many cells the line itself had.
    fn table_row(&self, start: usize, end: usize, eol_end: usize, columns: usize) -> (Row, usize) {
        let line = &self.bytes[..end];
        let mut i = start;
        if line.get(i) == Some(&b'|') {
            i += 1;
        }
        let mut cells = Vec::new();
        loop {
            let outer_start = i;
            while line.get(i).is_some_and(|&b| b == b' ' || b == b'\t') {
                i += 1;
            }
            if i >= end {
                break;
            }
            let content_start = i;
            while i < end && !(line[i] == b'|' && line[i - 1] != b'\\') {
                i += 1;
            }
            let content_end =
                content_start + trim_trailing(&line[content_start..i], |b| b == b' ' || b == b'\t');
            cells.push(Cell {
                start: content_start,
                end: content_end,
                outer_start,
                outer_end: i,
            });
            if i < end {
                i += 1;
            }
        }
        let found = cells.len();
        cells.truncate(columns);
        while cells.len() < columns {
            cells.push(Cell {
                start: eol_end,
                end: eol_end,
                outer_start: eol_end,
                outer_end: eol_end,
            });
        }
        (
            Row {
                start,
                end: eol_end,
                cells,
            },
            found,
        )
    }

    /// Turns the open paragraph into a setext heading if anything is left after its
    /// reference definitions. Returns whether it did.
    fn setext(&mut self, paragraph: usize, level: u8, eol_end: usize) -> bool {
        let Kind::Paragraph { segs } = &self.blocks[paragraph].kind else {
            return false;
        };
        let segs = segs.clone();
        let consumed = self.take_reference_definitions(&segs);
        if consumed == segs.len() {
            self.blocks[paragraph].removed = true;
            self.open.pop();
            return false;
        }
        let mut segs = segs[consumed..].to_vec();
        let last = segs.last_mut().expect("a line");
        let line = &self.bytes[last.start..last.end];
        if let Some(open) = attribute_block(line) {
            last.end = last.start + open;
        }
        if consumed > 0 {
            self.blocks[paragraph].start = segs[0].start;
        }
        self.blocks[paragraph].kind = Kind::Heading {
            level,
            segs,
            atx: false,
        };
        self.blocks[paragraph].end = eol_end;
        self.open.pop();
        // A heading ends a definition list instead of becoming its next title.
        let parent = self.top();
        if matches!(self.blocks[parent].kind, Kind::DefinitionList { .. }) {
            self.blocks[parent].children.retain(|&c| c != paragraph);
            self.close_top();
            let host = self.top();
            self.blocks[host].children.push(paragraph);
        }
        true
    }

    fn line(&mut self, start: usize, end: usize, eol_end: usize) {
        let bytes = self.bytes;
        let line = &bytes[..end];
        let pending_alert = self.pending_alert.take();
        let carry = self.footnote_carry.take();

        // 1. Which open containers does this line continue?
        let (mut cur, mut matched) =
            match carry.and_then(|f| self.open.iter().position(|&b| b == f)) {
                // The line after an empty footnote definition start continues it directly.
                Some(index) => (Cursor::new(start), index),
                None => self.match_containers(start, end),
            };

        let top = self.top();
        let leaf = (!self.blocks[top].kind.is_container()).then_some(top);
        let line_is_blank = cur.indent(line).1 >= end;

        // An old style footnote definition ends at a block that follows a blank line.
        if leaf.is_none()
            && self.previous_blank
            && matched > 0
            && matched == self.open.len() - 1
            && matches!(
                self.blocks[self.open[matched]].kind,
                Kind::FootnoteDefinition { .. }
            )
        {
            self.close_top();
            matched -= 1;
        }
        let last_container_index = self.open.len() - 1 - usize::from(leaf.is_some());
        let all_matched = matched == last_container_index;
        self.previous_blank = line_is_blank;

        // 2. Leaves that take whole lines.
        if all_matched && let Some(leaf) = leaf {
            match &self.blocks[leaf].kind {
                Kind::FencedCode { c, len, indent, .. } => {
                    let (c, len, indent) = (*c, *len, *indent);
                    let (ind, p) = cur.indent(line);
                    if ind <= 3 && closing_fence(&line[p..], c, len) {
                        self.blocks[leaf].end = eol_end;
                        self.close_top();
                        return;
                    }
                    cur.advance_cols(line, indent.min(ind));
                    let (s, pad) = cur.content(line);
                    // A last line left empty by the fence's indentation holds nothing.
                    if s >= end && pad == 0 && eol_end == end {
                        self.blocks[leaf].end = eol_end;
                        return;
                    }
                    let seg = Seg {
                        start: s,
                        end,
                        eol_end,
                        pad,
                    };
                    if let Kind::FencedCode { segs, .. } = &mut self.blocks[leaf].kind {
                        segs.push(seg);
                    }
                    self.blocks[leaf].end = eol_end;
                    return;
                }
                Kind::HtmlBlock { kind, .. } => {
                    let kind = *kind;
                    if !(kind >= 6 && line_is_blank) {
                        let (s, pad) = cur.content(line);
                        let seg = Seg {
                            start: s,
                            end,
                            eol_end,
                            pad,
                        };
                        if let Kind::HtmlBlock { segs, .. } = &mut self.blocks[leaf].kind {
                            segs.push(seg);
                        }
                        self.blocks[leaf].end = eol_end;
                        if html_block_end(kind, &line[cur.pos..]) {
                            self.close_top();
                        }
                        return;
                    }
                    self.close_top();
                }
                Kind::IndentedCode { .. } => {
                    let (ind, p) = cur.indent(line);
                    if p >= end || ind >= 4 {
                        cur.advance_cols(line, ind.min(4));
                        let (s, pad) = cur.content(line);
                        let seg = Seg {
                            start: s,
                            end,
                            eol_end,
                            pad,
                        };
                        if let Kind::IndentedCode { segs } = &mut self.blocks[leaf].kind {
                            segs.push(seg);
                        }
                        self.blocks[leaf].end = eol_end;
                        self.set_blank(self.open[matched], p >= end);
                        return;
                    }
                    self.close_top();
                }
                Kind::Metadata { .. } => {
                    let c = if bytes[self.blocks[leaf].start] == b'+' {
                        b'+'
                    } else {
                        b'-'
                    };
                    let (ind, p) = cur.indent(line);
                    if ind == 0 && metadata_closing(bytes, p, c) {
                        let run = 3 + bytes[p + 3..end].iter().take_while(|&&b| b == b' ').count();
                        self.blocks[leaf].end = p + run;
                        self.close_top();
                        return;
                    }
                    let seg = Seg::new(cur.pos, end, eol_end);
                    if let Kind::Metadata { segs } = &mut self.blocks[leaf].kind {
                        segs.push(seg);
                    }
                    self.blocks[leaf].end = eol_end;
                    return;
                }
                _ => {}
            }
        } else if let Some(leaf) = leaf
            && matches!(
                self.blocks[leaf].kind,
                Kind::FencedCode { .. }
                    | Kind::HtmlBlock { .. }
                    | Kind::IndentedCode { .. }
                    | Kind::Metadata { .. }
            )
        {
            self.close_top();
        }

        // A table ends at a row with no cells or at a line that would end a paragraph;
        // otherwise the line is its next row.
        if all_matched && matches!(self.blocks[self.top()].kind, Kind::Table { .. }) {
            let (_, p) = cur.indent(line);
            let table = self.top();
            if !table_interrupt(&line[p..]) {
                let Kind::Table { aligns, padded, .. } = &self.blocks[table].kind else {
                    unreachable!()
                };
                let (columns, padded) = (aligns.len(), *padded);
                let (row, cells) = self.table_row(p, end, eol_end, columns);
                let missing = columns.saturating_sub(cells);
                // Past the limit, the table ends and the line is read as ordinary Markdown.
                if cells > 0 && padded + missing <= MAX_PADDED_CELLS {
                    if let Kind::Table { rows, padded, .. } = &mut self.blocks[table].kind {
                        rows.push(row);
                        *padded += missing;
                    }
                    self.blocks[table].end = eol_end;
                    self.set_blank(self.open[matched], false);
                    return;
                }
            }
            self.close_top();
        }

        // 3. New block starts.
        let mut container = self.open[matched];
        let mut new_container = false;
        let mut tip = self.top();
        let mut after_refs = false;
        // Where a thematic break can start at the earliest, so that the markers of lists inside
        // each other do not read the rest of the line again.
        let mut break_from = 0;
        let tip_is_text = |blocks: &Vec<Block>, tip: usize| {
            matches!(
                blocks[tip].kind,
                Kind::Paragraph { .. } | Kind::Table { .. }
            )
        };

        loop {
            let (ind, p) = cur.indent(line);
            if p >= end {
                break;
            }
            let rest = &line[p..];
            let continuing = tip_is_text(&self.blocks, tip) && !new_container;
            // A paragraph that this line would continue without laziness: only then do the
            // rules about what may interrupt a paragraph apply.
            let paragraph_open = continuing
                && all_matched
                && matches!(self.blocks[tip].kind, Kind::Paragraph { .. });
            let block_start = cur.pos;

            if ind >= 4 {
                if continuing {
                    break;
                }
                self.close_to(container);
                cur.advance_cols(line, 4);
                let (s, pad) = cur.content(line);
                let seg = Seg {
                    start: s,
                    end,
                    eol_end,
                    pad,
                };
                self.open_block(Kind::IndentedCode { segs: vec![seg] }, s, eol_end);
                self.set_blank(container, false);
                return;
            }

            // Footnote definitions; they can interrupt a paragraph.
            if rest[0] == b'['
                && let Some((label, n)) = footnote_definition(rest)
            {
                self.close_to(container);
                if matches!(
                    self.blocks[self.top()].kind,
                    Kind::FootnoteDefinition { .. }
                ) {
                    self.close_top();
                }
                cur.advance_cols(line, ind);
                cur.advance_bytes(n);
                // Columns count again from the end of the label.
                cur = Cursor::new(cur.pos);
                container =
                    self.open_block(Kind::FootnoteDefinition { label }, block_start, eol_end);
                tip = container;
                new_container = true;
                if is_blank(&line[cur.pos..]) {
                    self.footnote_carry = Some(container);
                    self.set_blank(container, false);
                    return;
                }
                continue;
            }

            // Definition list definitions, after a paragraph or another definition.
            if rest[0] == b':'
                && !new_container
                && let Some(list) = self.definition_host(container, tip, paragraph_open)
            {
                cur.advance_cols(line, ind);
                cur.advance_bytes(1);
                let (spaces, _) = cur.indent(line);
                let take = if spaces >= 5 { 1 } else { spaces };
                cur.advance_cols(line, take);
                let blank_after = cur.indent(line).1 >= end;
                if self.blank_since
                    && let Kind::DefinitionList { tight } = &mut self.blocks[list].kind
                {
                    *tight = false;
                }
                self.blank_since = false;
                container = self.open_block(
                    Kind::Definition {
                        indent: ind + 1 + take,
                        blank_start: blank_after,
                        line: self.line_number,
                    },
                    block_start,
                    eol_end,
                );
                tip = container;
                new_container = true;
                continue;
            }

            if rest[0] == b'>' {
                self.close_to(container);
                cur.skip_ws(line);
                cur.advance_bytes(1);
                cur.optional_space(line);
                container = self.open_block(Kind::BlockQuote, block_start, eol_end);
                tip = container;
                new_container = true;
                if alert_tag(&line[cur.pos..]) {
                    self.pending_alert = Some(container);
                    self.set_blank(container, false);
                    return;
                }
                continue;
            }
            // Only the start of the document is metadata. The same lines later on are a rule and a
            // heading.
            if p == 0 && metadata_opening(bytes) {
                self.close_to(container);
                self.open_block(Kind::Metadata { segs: Vec::new() }, p, eol_end);
                self.set_blank(container, false);
                return;
            }
            if rest[0] == b'#'
                && let Some((level, _, _)) = scan::atx_heading(rest)
            {
                self.close_to(container);
                let (s, e) = atx_content(bytes, p + usize::from(level), end);
                self.open_block(
                    Kind::Heading {
                        level,
                        segs: vec![Seg::new(s, e, e)],
                        atx: true,
                    },
                    p,
                    eol_end,
                );
                self.close_top();
                self.set_blank(container, false);
                return;
            }
            if (rest[0] == b'`' || rest[0] == b'~')
                && let Some((c, len)) = code_fence(rest)
            {
                self.close_to(container);
                self.open_block(
                    Kind::FencedCode {
                        c,
                        len,
                        indent: ind,
                        info: (p + len, end),
                        segs: Vec::new(),
                    },
                    block_start,
                    eol_end,
                );
                self.set_blank(container, false);
                return;
            }
            if rest[0] == b'<'
                && let Some(kind) = html_block_start(
                    rest,
                    continuing && matches!(self.blocks[tip].kind, Kind::Paragraph { .. }),
                )
            {
                self.close_to(container);
                let seg = Seg {
                    start: p,
                    end,
                    eol_end,
                    pad: ind.min(3),
                };
                self.open_block(
                    Kind::HtmlBlock {
                        kind,
                        segs: vec![seg],
                    },
                    block_start,
                    eol_end,
                );
                if html_block_end(kind, rest) {
                    self.close_top();
                }
                self.set_blank(container, false);
                return;
            }
            if paragraph_open && let Some(level) = setext_underline(rest) {
                if self.setext(tip, level, eol_end) {
                    self.set_blank(container, false);
                    return;
                }
                // The paragraph was only reference definitions: the underline may still be a
                // rule, but not a list item.
                tip = self.top();
                after_refs = true;
                continue;
            }
            if p >= break_from {
                match thematic_break(rest) {
                    Ok(()) => {
                        self.close_to(container);
                        self.open_block(Kind::Rule, block_start, eol_end);
                        self.close_top();
                        self.set_blank(container, false);
                        return;
                    }
                    Err(next) => break_from = p + next,
                }
            }
            if let Some((number, delim, width)) = list_marker(rest) {
                let blank_after = is_blank(&line[p + width..end]);
                let mut after_cur = cur;
                after_cur.advance_cols(line, ind);
                after_cur.advance_bytes(width);
                let (spaces, _) = after_cur.indent(line);
                let allowed = !(paragraph_open || after_refs)
                    || (!blank_after && number.is_none_or(|n| n == 1));
                if allowed {
                    self.close_to(container);
                    let padding = if blank_after || spaces >= 5 {
                        width + 1
                    } else {
                        width + spaces
                    };
                    let joins = matches!(
                        self.blocks[self.top()].kind,
                        Kind::List { start: s, delim: d, .. } if d == delim && s.is_some() == number.is_some()
                    );
                    if !joins {
                        if matches!(self.blocks[self.top()].kind, Kind::List { .. }) {
                            self.close_top();
                        }
                        self.open_block(
                            Kind::List {
                                start: number,
                                delim,
                                tight: true,
                            },
                            p.saturating_sub(ind),
                            eol_end,
                        );
                    }
                    cur = after_cur;
                    if !blank_after {
                        cur.advance_cols(line, if spaces >= 5 { 1 } else { spaces });
                    }
                    let task = self.task_marker(line, &mut cur, end);
                    container = self.open_block(
                        Kind::Item {
                            indent: ind + padding,
                            blank_start: blank_after,
                            line: self.line_number,
                            task,
                        },
                        p.saturating_sub(ind),
                        eol_end,
                    );
                    tip = container;
                    new_container = true;
                    if self.blocks[container].kind_has_task() {
                        // The rest of a task item's line is a paragraph.
                        break;
                    }
                    continue;
                }
            }
            // A table header can interrupt a paragraph.
            if paragraph_open
                && rest[0] == b'|'
                && let Some((aligns, delim_end)) = self.table_header(p, end, eol_end)
            {
                self.close_to(container);
                self.start_table(aligns, block_start, p, end, eol_end, delim_end);
                self.set_blank(container, false);
                return;
            }
            break;
        }

        // 4. The rest of the line is text.
        let (_, p) = cur.indent(line);
        let blank = p >= end;
        if !blank
            && !new_container
            && !self.blocks[tip].removed
            && tip_is_text(&self.blocks, tip)
            && let Kind::Paragraph { segs } = &mut self.blocks[tip].kind
        {
            segs.push(Seg::new(p, end, eol_end));
            self.blocks[tip].end = eol_end;
            self.set_blank(container, false);
            return;
        }

        // The line after an alert tag continues its block quote, even without `>`.
        if !blank
            && !new_container
            && let Some(quote) = pending_alert
            && self.open.contains(&quote)
        {
            container = quote;
        }

        self.close_to(container);
        if blank {
            self.blank_since = true;
            self.set_blank(container, true);
            return;
        }

        if let Some((aligns, delim_end)) = self.table_header(p, end, eol_end) {
            self.start_table(aligns, p, p, end, eol_end, delim_end);
        } else {
            self.open_block(
                Kind::Paragraph {
                    segs: vec![Seg::new(p, end, eol_end)],
                },
                p,
                eol_end,
            );
        }
        self.set_blank(container, false);
    }

    /// A task list marker at the start of a list item's content, `[ ]` or `[x]`, followed by
    /// a space or tab.
    fn task_marker(
        &self,
        line: &[u8],
        cur: &mut Cursor,
        end: usize,
    ) -> Option<(bool, usize, usize)> {
        let (_, p) = cur.indent(line);
        let marker = line.get(p..p + 3)?;
        if marker[0] != b'[' || marker[2] != b']' {
            return None;
        }
        let checked = match marker[1] {
            b' ' | b'\t' => false,
            b'x' | b'X' => true,
            _ => return None,
        };
        if p + 3 < end && !matches!(line[p + 3], b' ' | b'\t') {
            return None;
        }
        cur.skip_ws(line);
        cur.advance_bytes(3);
        cur.skip_ws(line);
        Some((checked, p, p + 3))
    }

    fn start_table(
        &mut self,
        aligns: Vec<Alignment>,
        block_start: usize,
        p: usize,
        end: usize,
        eol_end: usize,
        delim_end: usize,
    ) {
        let (header, _) = self.table_row(p, end, eol_end, aligns.len());
        self.open_block(
            Kind::Table {
                aligns,
                rows: vec![header],
                padded: 0,
            },
            block_start,
            delim_end,
        );
        self.skip_until = delim_end;
    }

    /// The definition list a definition starting here belongs to, turning the paragraph before
    /// it into a title (and into a new list, when it is not in one) as needed.
    fn definition_host(
        &mut self,
        container: usize,
        tip: usize,
        paragraph_open: bool,
    ) -> Option<usize> {
        // The candidate before the marker: the open paragraph, or the container's last child.
        let before = if paragraph_open {
            tip
        } else {
            let last = self.last_child(container)?;
            // A lazy line ends a paragraph only to start the next definition of its list.
            if tip != container
                && matches!(self.blocks[tip].kind, Kind::Paragraph { .. })
                && !matches!(self.blocks[last].kind, Kind::Definition { .. })
            {
                return None;
            }
            last
        };
        match self.blocks[before].kind.clone() {
            Kind::Paragraph { segs } => {
                if self.open.last() == Some(&before) {
                    self.open.pop();
                }
                let consumed = self.take_reference_definitions(&segs);
                if consumed == segs.len() {
                    self.blocks[before].removed = true;
                    return None;
                }
                let segs = segs[consumed..].to_vec();
                let (start, end) = (segs[0].start, self.blocks[before].end);
                if matches!(self.blocks[container].kind, Kind::DefinitionList { .. }) {
                    // A paragraph after a definition becomes the next title.
                    self.blocks[before].kind = Kind::DefinitionTitle { segs };
                    self.close_to(container);
                    return Some(container);
                }
                self.close_to(container);
                self.blocks[container].children.retain(|&c| c != before);
                let list = self.open_block(Kind::DefinitionList { tight: true }, start, end);
                let title = self.new_block(Kind::DefinitionTitle { segs }, start, end);
                self.blocks[list].children.push(title);
                Some(list)
            }
            Kind::Definition { .. }
                if matches!(self.blocks[container].kind, Kind::DefinitionList { .. }) =>
            {
                self.close_to(container);
                Some(container)
            }
            Kind::DefinitionList { .. } if self.open.contains(&before) => {
                self.close_to(before);
                Some(before)
            }
            _ => None,
        }
    }
}
