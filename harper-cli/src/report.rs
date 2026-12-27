//! Shows parts of a text in a frame, with a message for each of them:
//!
//! ```text
//! Advice:
//!    ╭─[ text.md:1:1 ]
//!    │
//!  1 │ An errorz and anothr one.
//!    │    ───┬──     ───┬──
//!    │       ╰─────────────── [Spelling] Did you mean `errors`?
//!    │                  │
//!    │                  ╰──── [Spelling] Did you mean `another`?
//! ───╯
//! ```

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::ops::Range;

/// A color of the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Red,
    Blue,
    Magenta,
    /// One of the 256 numbered colors.
    Fixed(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    /// The text in this color. If `enabled` is false, it stays as it is.
    pub fn paint(self, text: impl std::fmt::Display, enabled: bool) -> String {
        if !enabled {
            return text.to_string();
        }

        let code = match self {
            Self::Red => "31".to_owned(),
            Self::Blue => "34".to_owned(),
            Self::Magenta => "35".to_owned(),
            Self::Fixed(number) => format!("38;5;{number}"),
            Self::Rgb(r, g, b) => format!("38;2;{r};{g};{b}"),
        };
        format!("\x1b[{code}m{text}\x1b[0m")
    }
}

/// The frame next to a line of the text.
const FRAME: Color = Color::Fixed(246);
/// The frame next to the messages.
const FAINT_FRAME: Color = Color::Fixed(240);
/// The parts of the text without a label.
const TEXT: Color = Color::Fixed(249);

/// The number of columns from one place to the next at which a tab can end.
const TAB_WIDTH: usize = 4;

/// A message about a part of the text.
#[derive(Debug, Clone)]
pub struct Label {
    /// The part, in characters.
    pub span: Range<usize>,
    pub message: String,
    pub color: Color,
}

/// Labels for a text, under a title.
pub struct Report<'a> {
    pub title: &'a str,
    pub title_color: Color,
    /// Where the text comes from.
    pub source_name: &'a str,
    /// Whether to use colors.
    pub color: bool,
    pub labels: Vec<Label>,
}

impl Report<'_> {
    pub fn print(&self, source: &str) -> io::Result<()> {
        io::stdout()
            .lock()
            .write_all(self.render(source).as_bytes())
    }

    /// Only the title is shown if there is no label. A label that ends after the text is left out.
    fn render(&self, source: &str) -> String {
        let title = self
            .title_color
            .paint(format_args!("{}:", self.title), self.color);
        let text = Text::new(source);
        let labels: Vec<Placed> = self
            .labels
            .iter()
            .enumerate()
            .filter_map(|(order, label)| Placed::new(order, label, &text))
            .collect();
        let Some(last_shown) = labels.iter().map(|label| label.lines.1).max() else {
            return format!("{title} \n\n");
        };

        let frame = |text: &str| FRAME.paint(text, self.color);
        let number_width = (last_shown + 1).to_string().len();
        let indent = " ".repeat(number_width + 2);
        let margin = Margin::new(&labels);
        let mut out = format!(
            "{title} \n{indent}{}{} {}:1:1 {}\n{indent}{}\n",
            frame("╭─"),
            frame("["),
            self.source_name,
            frame("]"),
            frame("│"),
        );

        // The lines to show, with the labels that are on no other line.
        let mut shown: BTreeMap<usize, Vec<&Placed>> = BTreeMap::new();
        for label in &labels {
            let on_first = shown.entry(label.lines.0).or_default();
            if label.is_on_one_line() {
                on_first.push(label);
            } else {
                shown.entry(label.lines.1).or_default();
            }
        }
        let mut previous = None;

        for (line, inline) in shown {
            // Something for the lines that are left out.
            if previous.is_some_and(|previous| previous + 1 < line) {
                let gap = margin.between(line);
                let side = if gap.is_blank() { "│" } else { "┆" };
                out += &format!("{indent}{} ", FAINT_FRAME.paint(side, self.color));
                gap.write(&mut out, self.color);
            }
            previous = Some(line);

            out += &format!(" {} ", frame(&format!("{:>number_width$} │", line + 1)));
            margin
                .beside_text(line)
                .followed_by(text.row(line, &inline, &margin))
                .write(&mut out, self.color);

            for row in message_rows(line, &text, &inline, &margin) {
                out += &format!("{indent}{} ", FAINT_FRAME.paint("│", self.color));
                row.write(&mut out, self.color);
            }
        }

        out += &frame(&format!("{}╯", "─".repeat(number_width + 2)));
        out.push('\n');
        out
    }
}

/// A line of output: characters with their colors.
#[derive(Default)]
struct Row {
    cells: Vec<(char, Option<Color>)>,
    /// Goes after the cells as it is.
    message: Option<String>,
}

impl Row {
    fn blank(width: usize) -> Self {
        Self {
            cells: vec![(' ', None); width],
            message: None,
        }
    }

    fn is_blank(&self) -> bool {
        self.message.is_none() && self.cells.iter().all(|(c, _)| *c == ' ')
    }

    fn set(&mut self, column: usize, c: char, color: Color) {
        self.cells[column] = (c, Some(color));
    }

    /// Draw a horizontal line up to the end of the row, and the message after it.
    fn end_with_message(&mut self, from: usize, label: &Label) {
        for column in from..self.cells.len() {
            self.set(column, '─', label.color);
        }
        self.set(from, '╰', label.color);
        self.message = Some(label.message.clone());
    }

    fn followed_by(mut self, other: Self) -> Self {
        self.cells.extend(other.cells);
        self.message = other.message;
        self
    }

    /// Write the row without the spaces at its end.
    fn write(&self, out: &mut String, color: bool) {
        let end = match self.message {
            Some(_) => self.cells.len(),
            None => self
                .cells
                .iter()
                .rposition(|(c, _)| *c != ' ')
                .map_or(0, |last| last + 1),
        };

        for run in self.cells[..end].chunk_by(|a, b| a.1 == b.1) {
            let text: String = run.iter().map(|(c, _)| c).collect();
            match run[0].1 {
                Some(run_color) => *out += &run_color.paint(text, color),
                None => *out += &text,
            }
        }
        if let Some(message) = &self.message {
            out.push(' ');
            *out += message;
        }

        out.truncate(out.trim_end_matches(' ').len());
        out.push('\n');
    }
}

/// The text, divided into lines.
struct Text {
    chars: Vec<char>,
    /// The characters of each line, with those that end it.
    lines: Vec<Range<usize>>,
}

impl Text {
    fn new(source: &str) -> Self {
        let chars: Vec<char> = source.chars().collect();
        let mut lines = Vec::new();
        let mut start = 0;

        for (i, c) in chars.iter().enumerate() {
            if is_line_end(*c) && !(*c == '\r' && chars.get(i + 1) == Some(&'\n')) {
                lines.push(start..i + 1);
                start = i + 1;
            }
        }
        if start < chars.len() || lines.is_empty() {
            lines.push(start..chars.len());
        }

        Self { chars, lines }
    }

    /// The line of a character. The end of the text belongs to the last line.
    fn line_of(&self, index: usize) -> usize {
        self.lines
            .partition_point(|line| line.end <= index)
            .min(self.lines.len() - 1)
    }

    /// The column of every character of a line, and the one after the last.
    fn columns(&self, line: usize) -> Vec<usize> {
        let mut columns = vec![0];
        let mut column = 0;
        for c in &self.chars[self.lines[line].clone()] {
            column += match c {
                '\t' => TAB_WIDTH - column % TAB_WIDTH,
                _ => char_width(*c),
            };
            columns.push(column);
        }
        columns
    }

    /// The characters of a line, in the colors of their labels: those of this line only, and those
    /// in the margin.
    fn row(&self, line: usize, inline: &[&Placed], margin: &Margin) -> Row {
        let range = self.lines[line].clone();
        let columns = self.columns(line);
        let mut row = Row::default();

        // The shortest label of a character gives it its color, and the first one of the same
        // length, so they come last.
        let mut labels: Vec<&Placed> = inline.to_vec();
        labels.extend(margin.labels_at(line).map(|(_, placed)| placed));
        labels.sort_by_key(|placed| Reverse((placed.label.span.len(), placed.order)));
        let mut colors = vec![TEXT; range.len()];
        for Placed { label, .. } in labels {
            let start = label.span.start.max(range.start);
            let end = label.span.end.min(range.end);
            if start < end {
                colors[start - range.start..end - range.start].fill(label.color);
            }
        }

        for (place, (&c, color)) in self.chars[range].iter().zip(colors).enumerate() {
            let shown = match c {
                '\t' => {
                    let width = columns[place + 1] - columns[place];
                    row.cells.extend(vec![(' ', Some(color)); width]);
                    continue;
                }
                c if is_line_end(c) => continue,
                // The picture of a control character, since the terminal would follow the character.
                '\0'..='\u{1F}' => char::from_u32(0x2400 + c as u32).unwrap_or(' '),
                '\u{7F}' => '␡',
                c if c.is_control() => char::REPLACEMENT_CHARACTER,
                c => c,
            };
            row.cells.push((shown, Some(color)));
        }

        row
    }
}

fn is_line_end(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// About how many columns a character takes in a terminal, for the scripts that are used most. If a
/// terminal has another opinion, the marks under a line are not below their words.
fn char_width(c: char) -> usize {
    match c {
        // Marks on the character before them, and invisible characters.
        '\u{0300}'..='\u{036F}'
        | '\u{0483}'..='\u{0489}'
        | '\u{0591}'..='\u{05BD}'
        | '\u{064B}'..='\u{065F}'
        | '\u{1AB0}'..='\u{1AFF}'
        | '\u{1DC0}'..='\u{1DFF}'
        | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{20D0}'..='\u{20F0}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FE20}'..='\u{FE2F}'
        | '\u{FEFF}'
        | '\u{E0100}'..='\u{E01EF}' => 0,
        // East Asian scripts and most emoji.
        '\u{1100}'..='\u{115F}'
        | '\u{2E80}'..='\u{303E}'
        | '\u{3041}'..='\u{33FF}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{A4CF}'
        | '\u{A960}'..='\u{A97F}'
        | '\u{AC00}'..='\u{D7A3}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FE30}'..='\u{FE6F}'
        | '\u{FF01}'..='\u{FF60}'
        | '\u{FFE0}'..='\u{FFE6}'
        | '\u{1F300}'..='\u{1F64F}'
        | '\u{1F680}'..='\u{1F6FF}'
        | '\u{1F900}'..='\u{1F9FF}'
        | '\u{1FA70}'..='\u{1FAFF}'
        | '\u{20000}'..='\u{3FFFD}' => 2,
        _ => 1,
    }
}

/// A label and its place in the text.
struct Placed<'a> {
    label: &'a Label,
    /// Its place among all labels.
    order: usize,
    /// The first and the last line it is on.
    lines: (usize, usize),
}

impl<'a> Placed<'a> {
    fn new(order: usize, label: &'a Label, text: &Text) -> Option<Self> {
        let Range { start, end } = label.span;
        if start > end || end > text.chars.len() {
            return None;
        }

        Some(Self {
            label,
            order,
            lines: (
                text.line_of(start),
                text.line_of(start.max(end.saturating_sub(1))),
            ),
        })
    }

    fn is_on_one_line(&self) -> bool {
        self.lines.0 == self.lines.1
    }
}

/// The space at the left of the text, where labels of several lines have a vertical line each.
struct Margin<'a> {
    /// The labels of every vertical line, from left to right. Those of one never share a line of the
    /// text, and are in the order of the text.
    tracks: Vec<Vec<&'a Placed<'a>>>,
}

impl<'a> Margin<'a> {
    fn new(labels: &'a [Placed]) -> Self {
        let mut long: Vec<&Placed> = labels.iter().filter(|l| !l.is_on_one_line()).collect();
        // Labels that go on for longer are further left.
        long.sort_by_key(|placed| (placed.lines.0, usize::MAX - placed.lines.1));

        let mut tracks: Vec<Vec<&Placed>> = Vec::new();
        for placed in long {
            let free = tracks.iter_mut().find(|track| {
                track
                    .last()
                    .is_none_or(|last| last.lines.1 < placed.lines.0)
            });
            match free {
                Some(track) => track.push(placed),
                None => tracks.push(vec![placed]),
            }
        }

        Self { tracks }
    }

    fn width(&self) -> usize {
        match self.tracks.len() {
            0 => 0,
            count => count * 2 + 2,
        }
    }

    /// Every vertical line with its label at a line of the text.
    fn labels_at(&self, line: usize) -> impl Iterator<Item = (usize, &'a Placed<'a>)> {
        self.tracks
            .iter()
            .enumerate()
            .filter_map(move |(i, track)| {
                let next = track.partition_point(|placed| placed.lines.1 < line);
                track
                    .get(next)
                    .filter(|placed| placed.lines.0 <= line)
                    .map(|placed| (i * 2, *placed))
            })
    }

    /// The margin beside a line of the text, with arrows for the labels that start or end there.
    fn beside_text(&self, line: usize) -> Row {
        let mut row = Row::blank(self.width());
        let mut arrow = None;

        for (column, placed) in self.labels_at(line) {
            let color = placed.label.color;
            let corner = if placed.lines.0 == line {
                '╭'
            } else if placed.lines.1 == line {
                '├'
            } else {
                row.set(column, '│', color);
                continue;
            };
            for column in column..row.cells.len() - 2 {
                row.set(column, '─', color);
            }
            row.set(column, corner, color);
            arrow = Some(color);
        }
        if let Some(color) = arrow {
            row.set(self.width() - 2, '▶', color);
        }

        row
    }

    /// The margin beside a message for a line of the text.
    fn beside_message(&self, line: usize) -> Row {
        let mut row = Row::blank(self.width());
        for (column, placed) in self.labels_at(line) {
            row.set(column, '│', placed.label.color);
        }
        row
    }

    /// The margin beside the lines that are left out before a line.
    fn between(&self, line: usize) -> Row {
        let mut row = Row::blank(self.width());
        for (column, placed) in self.labels_at(line) {
            if placed.lines.0 < line {
                row.set(column, '┆', placed.label.color);
            }
        }
        row
    }
}

/// The rows below a line of the text: marks under its labels, and the messages.
fn message_rows(line: usize, text: &Text, inline: &[&Placed], margin: &Margin) -> Vec<Row> {
    let range = text.lines[line].clone();
    let columns = text.columns(line);
    let column = |index: usize| columns[index - range.start];

    let mut inline: Vec<(usize, &Label)> = inline
        .iter()
        .map(|placed| {
            let span = &placed.label.span;
            (column(span.start + span.len() / 2), placed.label)
        })
        .collect();
    // Where labels overlap, the shortest one is drawn last, and the first one of the same length.
    let mut by_length = inline.clone();
    by_length.reverse();
    by_length.sort_by_key(|(_, label)| usize::MAX - label.span.len());
    inline.sort_by_key(|(middle, label)| (*middle, usize::MAX - label.span.start));

    // The labels that end here, from the right to the left.
    let ending: Vec<(usize, &Label)> = margin
        .labels_at(line)
        .filter(|(_, placed)| placed.lines.1 == line)
        .map(|(column, placed)| (column, placed.label))
        .collect();

    let mut width = inline
        .iter()
        .map(|(_, label)| column(label.span.end))
        .max()
        .unwrap_or(0);
    if !ending.is_empty() {
        width = width.max(columns[columns.len() - 1]);
    }
    width += 2;

    let mut rows = Vec::new();
    if inline.is_empty() && ending.is_empty() {
        return rows;
    }

    // The marks.
    let mut marks = Row::blank(width);
    for (_, label) in &by_length {
        for column in column(label.span.start)..column(label.span.end) {
            marks.set(column, '─', label.color);
        }
    }
    // Labels that share a mark give it the color of the first message below it.
    for (middle, label) in inline.iter().rev() {
        let mark = if label.span.is_empty() { '│' } else { '┬' };
        marks.set(*middle, mark, label.color);
    }
    rows.push(margin.beside_message(line).followed_by(marks));

    // The messages of labels of several lines.
    for (i, (start, label)) in ending.iter().enumerate().rev() {
        let mut row = margin.beside_message(line).followed_by(Row::blank(width));
        for (column, _) in &ending[i + 1..] {
            row.cells[*column] = (' ', None);
        }
        row.end_with_message(*start, label);
        rows.push(row);
    }

    // The messages of labels of one line, from the left to the right.
    let beside = || {
        let mut row = margin.beside_message(line);
        for (column, _) in &ending {
            row.cells[*column] = (' ', None);
        }
        row
    };
    for (i, (middle, label)) in inline.iter().enumerate() {
        if i > 0 || !ending.is_empty() {
            let mut row = Row::blank(width);
            for (middle, label) in inline[i..].iter().rev() {
                row.set(*middle, '│', label.color);
            }
            rows.push(beside().followed_by(row));
        }

        let mut row = Row::blank(width);
        row.end_with_message(*middle, label);
        rows.push(beside().followed_by(row));
    }

    rows
}

#[cfg(test)]
mod tests {
    use super::{Color, Label, Report};

    fn render(source: &str, spans: &[(usize, usize)], color: bool) -> String {
        Report {
            title: "Advice",
            title_color: Color::Blue,
            source_name: "text.md",
            color,
            labels: spans
                .iter()
                .enumerate()
                .map(|(i, (start, end))| Label {
                    span: *start..*end,
                    message: format!("message {i}"),
                    color: [Color::Red, Color::Magenta][i % 2],
                })
                .collect(),
        }
        .render(source)
    }

    /// Compare a report without its title and frame.
    #[track_caller]
    fn assert_report(source: &str, spans: &[(usize, usize)], expected: &str) {
        let report = render(source, spans, false);
        let body = report
            .strip_prefix("Advice: \n   ╭─[ text.md:1:1 ]\n   │\n")
            .and_then(|rest| rest.strip_suffix("───╯\n"));
        assert_eq!(body, Some(expected), "{report}");
    }

    #[test]
    fn marks_and_messages() {
        assert_report(
            "An errorz and anothr one,\nthe the end.\n",
            &[(3, 9), (14, 20), (30, 33), (33, 33)],
            " 1 │ An errorz and anothr one,
   │    ───┬──     ───┬──
   │       ╰─────────────── message 0
   │                  │
   │                  ╰──── message 1
 2 │ the the end.
   │     ─┬─│
   │      ╰─── message 2
   │        │
   │        ╰─ message 3
",
        );
    }

    #[test]
    fn labels_in_any_order_share_one_frame() {
        assert_report(
            "one\ntwo\nthree\nfour",
            &[(14, 18), (0, 3)],
            " 1 │ one
   │ ─┬─
   │  ╰─── message 1
   │
 4 │ four
   │ ──┬─
   │   ╰─── message 0
",
        );
    }

    #[test]
    fn overlapping_labels() {
        // The shorter of two labels is drawn over the longer one.
        assert_report(
            "one two three",
            &[(0, 13), (4, 7), (4, 7)],
            " 1 │ one two three
   │ ─────┬┬──────
   │      ╰───────── message 1
   │      ││
   │      ╰───────── message 2
   │       │
   │       ╰──────── message 0
",
        );
    }

    #[test]
    fn labels_of_several_lines() {
        assert_report(
            "one two three\nfour five six\nseven\neight\n",
            &[(4, 18), (8, 36), (19, 23)],
            " 1 │ ╭─╭─▶ one two three
 2 │ │ ├─▶ four five six
   │ │ │        ──┬─
   │ │ ╰─────────────────── message 0
   │ │            │
   │ │            ╰──────── message 2
   ┆ ┆
 4 │ ├───▶ eight
   │ │
   │ ╰───────────── message 1
",
        );
    }

    #[test]
    fn special_characters_keep_the_marks_in_place() {
        // A tab, wide characters, a mark on a letter, and a control character, which is not sent to
        // the terminal.
        assert_report(
            "a\t\tb 中文 e\u{301}f \u{1b}g\r\nh\n",
            &[(3, 4), (5, 7), (8, 11), (12, 14), (14, 16)],
            " 1 │ a       b 中文 e\u{301}f ␛g
   │         ┬ ──┬─ ─┬ ─┬─┬
   │         ╰─────────────── message 0
   │             │   │  │ │
   │             ╰─────────── message 1
   │                 │  │ │
   │                 ╰─────── message 2
   │                    │ │
   │                    ╰──── message 3
   │                      │
   │                      ╰── message 4
",
        );
    }

    #[test]
    fn colors_of_overlapping_labels() {
        // The third label is on both lines, and as long as the last one. The shortest label of a
        // character colors it, and of those that are as short, the first one.
        let report = render("ab cd\nef gh", &[(0, 2), (0, 2), (3, 8), (0, 5)], true);
        let first_line = report.lines().find(|line| line.contains("1 │")).unwrap();
        let second_line = report.lines().find(|line| line.contains("2 │")).unwrap();
        assert!(
            first_line.ends_with("\x1b[31mab\x1b[0m\x1b[35m \x1b[0m\x1b[31mcd\x1b[0m"),
            "{first_line:?}"
        );
        assert!(
            second_line.ends_with("\x1b[31mef\x1b[0m\x1b[38;5;249m gh\x1b[0m"),
            "{second_line:?}"
        );
    }

    #[test]
    fn labels_on_other_lines_cost_nothing() {
        // With a look at every label for every character, this would take more than a minute.
        let line = "one two three four five six\n";
        let words = [(0, 3), (4, 7), (8, 13), (14, 18), (19, 23), (24, 27)];
        let lines = 30_000;
        let mut spans = Vec::new();
        for i in 0..lines {
            let start = i * line.len();
            spans.extend(words.map(|(from, to)| (start + from, start + to)));
            if i % 2 == 1 {
                spans.push((start - line.len(), start + 3));
            }
        }

        let report = render(&line.repeat(lines), &spans, false);
        assert_eq!(report.matches(" message ").count(), spans.len());
    }

    #[test]
    fn a_text_without_characters() {
        assert_report("", &[(0, 0)], " 1 │\n   │ │\n   │ ╰─ message 0\n");
    }

    #[test]
    fn nothing_to_show() {
        assert_eq!(render("one", &[], false), "Advice: \n\n");
        // This label is for another text.
        assert_eq!(render("one", &[(2, 4)], false), "Advice: \n\n");
    }

    #[test]
    fn line_numbers_are_aligned() {
        assert_eq!(
            render(&"a\n".repeat(10), &[(16, 17), (18, 19)], false),
            "Advice: \n    ╭─[ text.md:1:1 ]\n    │\n  9 │ a\n    │ ┬\n    │ ╰── message 0\n \
             10 │ a\n    │ ┬\n    │ ╰── message 1\n────╯\n"
        );
    }

    #[test]
    fn colors() {
        assert_eq!(
            render("a b", &[(2, 3)], true),
            "\x1b[34mAdvice:\x1b[0m \n   \x1b[38;5;246m╭─\x1b[0m\x1b[38;5;246m[\x1b[0m text.md:1:1 \x1b[38;5;246m]\x1b[0m
   \x1b[38;5;246m│\x1b[0m
 \x1b[38;5;246m1 │\x1b[0m \x1b[38;5;249ma \x1b[0m\x1b[31mb\x1b[0m
   \x1b[38;5;240m│\x1b[0m   \x1b[31m┬\x1b[0m
   \x1b[38;5;240m│\x1b[0m   \x1b[31m╰──\x1b[0m message 0
\x1b[38;5;246m───╯\x1b[0m
"
        );
        assert_eq!(
            Color::Rgb(1, 2, 3).paint("a", true),
            "\x1b[38;2;1;2;3ma\x1b[0m"
        );
        assert_eq!(Color::Rgb(1, 2, 3).paint("a", false), "a");
    }
}
