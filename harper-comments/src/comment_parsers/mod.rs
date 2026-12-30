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
    // Skip over the comment start characters
    let actual_start = source
        .iter()
        .position(|c| !is_comment_character(*c) && !c.is_whitespace())
        .unwrap_or(source.len());

    // Chop off the end
    let actual_end = source.len()
        - source
            .iter()
            .rev()
            .position(|c| !is_comment_character(*c) && !c.is_whitespace())
            .unwrap_or(0);

    Span::new(actual_start, actual_end)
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
        if matches!(marker, Some('`' | '~')) && count >= 3 {
            self.open = Some((marker.unwrap(), count));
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
}
