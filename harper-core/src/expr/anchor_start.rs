use crate::Token;

use super::Step;

/// A [`Step`] which will match only if the cursor is over the first word-like of a token stream.
/// It will return that token.
pub struct AnchorStart;

impl Step for AnchorStart {
    fn step(&self, tokens: &[Token], cursor: usize, _source: &[char]) -> Option<isize> {
        if !tokens.get(cursor)?.kind.is_word_like() {
            return None;
        }

        // Backward from the cursor, this stops at the word-like before it. From the start, each
        // word-like would go through everything before the first one again.
        let is_first = !tokens[..cursor].iter().rev().any(|t| t.kind.is_word_like());

        is_first.then_some(0)
    }
}

#[cfg(test)]
mod tests {
    use crate::expr::ExprExt;
    use crate::{Document, Span};

    use super::AnchorStart;

    #[test]
    fn matches_first_word() {
        let document = Document::new_markdown_default_curated("This is a test.");
        let matches: Vec<_> = AnchorStart.iter_matches_in_doc(&document).collect();

        assert_eq!(matches, vec![Span::new(0, 0)])
    }

    #[test]
    fn does_not_match_empty() {
        let document = Document::new_markdown_default_curated("");
        let matches: Vec<_> = AnchorStart.iter_matches_in_doc(&document).collect();

        assert_eq!(matches, vec![])
    }

    #[test]
    fn brackets_before_the_first_word_are_not_searched_again() {
        let brackets = "[ ".repeat(50_000);
        let words = "word ".repeat(50_000);
        for (text, matches) in [
            (brackets.clone(), vec![]),
            (format!("{brackets}word"), vec![Span::new(100_000, 100_000)]),
            (
                format!("{brackets}{words}"),
                vec![Span::new(100_000, 100_000)],
            ),
        ] {
            let document = Document::new_plain_english_curated(&text);
            let found: Vec<_> = AnchorStart.iter_matches_in_doc(&document).collect();
            assert_eq!(found, matches);
        }
    }
}
