mod go;
mod javadoc;
mod jsdoc;
mod lua;
mod solidity;
mod unit;

pub use go::Go;
use harper_core::Span;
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
