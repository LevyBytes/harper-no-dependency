mod go;
mod javadoc;
mod jsdoc;
mod lua;
mod solidity;
mod unit;

pub use go::Go;
use harper_core::{Span, Token, TokenKind};
pub use javadoc::JavaDoc;
pub use jsdoc::JsDoc;
pub use lua::Lua;
pub use solidity::Solidity;
pub use unit::Unit;

/// Get the span of a comment that doesn't include the comment openers and closers.
fn without_initiators(source: &[char]) -> Span<char> {
    let mut start = source.iter().take_while(|c| c.is_whitespace()).count();
    let prefix = source[start..]
        .iter()
        .take_while(|c| is_comment_character(**c))
        .count();
    start += prefix;
    if prefix > 0 {
        start += source[start..]
            .iter()
            .take_while(|c| c.is_whitespace())
            .count();
    }

    // A language block comment can end in `*/`. Other trailing punctuation,
    // including the `--` of an HTML comment, belongs to its content.
    let mut end = source.len();
    while end > start && source[end - 1].is_whitespace() {
        end -= 1;
    }
    if end >= start + 2 && source[end - 2..end] == ['*', '/'] {
        end -= 2;
        while end > start && source[end - 1].is_whitespace() {
            end -= 1;
        }
    }

    Span::new(start.min(end), end)
}

fn is_comment_character(c: char) -> bool {
    matches!(c, '#' | '-' | '/' | '*' | '!')
}

/// Remove an ineligible edit region without losing adjacent editable markup.
fn exclude_html_span(ranges: &mut Vec<Span<char>>, blocked: Span<char>) {
    let mut kept = Vec::new();
    for range in ranges.drain(..) {
        if range.end <= blocked.start || range.start >= blocked.end {
            kept.push(range);
        } else {
            if range.start < blocked.start {
                kept.push(Span::new(range.start, blocked.start));
            }
            if blocked.end < range.end {
                kept.push(Span::new(blocked.end, range.end));
            }
        }
    }
    *ranges = kept;
}

/// A line parser cannot recognize a close marker for an HTML comment opened on
/// another line. The Markdown tokens identify markers outside inline code.
fn add_html_comment_closers(source: &[char], tokens: &[Token], ranges: &mut Vec<Span<char>>) {
    for start in 0..source.len().saturating_sub(2) {
        if source[start..start + 3] != ['-', '-', '>'] {
            continue;
        }
        let end = start + 3;
        let mut covered = start;
        let first = tokens.partition_point(|token| token.span.end <= start);
        for token in &tokens[first..] {
            if token.span.start > covered || token.kind.is_unlintable() {
                break;
            }
            covered = covered.max(token.span.end);
            if covered >= end {
                break;
            }
        }
        if covered < end {
            continue;
        }
        ranges.push(Span::new(start, end));
    }
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Span<char>> = Vec::with_capacity(ranges.len());
    for range in ranges.drain(..) {
        if let Some(previous) = merged.last_mut()
            && previous.end >= range.start
        {
            previous.end = previous.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    *ranges = merged;
}

/// Masked comment syntax still needs a token over every source character, so
/// later lint passes do not read the original text through an uncovered gap.
fn cover_unlintable_spans(tokens: &mut Vec<Token>, spans: &[Span<char>]) {
    let mut extra = Vec::new();
    for span in spans {
        if span.start >= span.end {
            continue;
        }
        let mut covered = span.start;
        let first = tokens.partition_point(|token| token.span.end <= span.start);
        for token in &mut tokens[first..] {
            if token.span.start >= span.end {
                break;
            }
            if covered < token.span.start {
                extra.push(Token::new(
                    Span::new(covered, token.span.start.min(span.end)),
                    TokenKind::Unlintable,
                ));
            }
            token.kind = TokenKind::Unlintable;
            covered = covered.max(token.span.end.min(span.end));
        }
        if covered < span.end {
            extra.push(Token::new(
                Span::new(covered, span.end),
                TokenKind::Unlintable,
            ));
        }
    }
    tokens.extend(extra);
    tokens.sort_by_key(|token| token.span.start);
}

/// Track Markdown fences across comment lines, which are parsed separately for tokens.
#[derive(Default)]
struct FenceState {
    open: Option<(char, usize)>,
}

impl FenceState {
    /// Whether this line belongs to a fence, including its opening and closing marks.
    fn protects(&mut self, line: &[char]) -> bool {
        let content = without_initiators(line).get_content(line);
        let marker = content.first().copied();
        let count = marker.map_or(0, |marker| {
            content.iter().take_while(|c| **c == marker).count()
        });
        if let Some((open, length)) = self.open {
            if marker == Some(open)
                && count >= length
                && content[count..].iter().all(|c| c.is_whitespace())
            {
                self.open = None;
            }
            return true;
        }
        if let Some(marker @ ('`' | '~')) = marker
            && count >= 3
            && (marker != '`' || !content[count..].contains(&'`'))
        {
            self.open = Some((marker, count));
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::without_initiators;

    #[test]
    fn cleans_empty_comment() {
        let source: Vec<_> = "///".chars().collect();
        assert_eq!(without_initiators(&source).len(), 0);
    }

    #[test]
    fn cleans_empty_comment_with_whitespace() {
        let source: Vec<_> = "///   ".chars().collect();
        assert_eq!(without_initiators(&source).len(), 0);
    }

    #[test]
    fn keeps_html_comment_markers_and_content_punctuation() {
        for (text, expected) in [
            ("/// <!--", "<!--"),
            ("/// -->", "-->"),
            ("/// - item", "- item"),
            ("/* Example. */", "Example."),
        ] {
            let source: Vec<char> = text.chars().collect();
            let actual: String = without_initiators(&source)
                .get_content(&source)
                .iter()
                .collect();
            assert_eq!(actual, expected, "{text}");
        }
    }

    #[test]
    fn inline_backtick_spans_do_not_open_fences() {
        let mut fence = super::FenceState::default();
        for text in [
            "/// ```one```",
            "/// ```two```",
            "/// This is teh sentence.",
        ] {
            let line: Vec<char> = text.chars().collect();
            assert!(!fence.protects(&line), "{text}");
        }
    }
}
