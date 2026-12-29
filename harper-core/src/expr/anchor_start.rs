use crate::{Token, TokenStringExt};

use super::Step;

/// A [`Step`] which will match only if the cursor is over the first word-like of a token stream.
/// It will return that token.
pub struct AnchorStart;

impl Step for AnchorStart {
    fn step(&self, tokens: &[Token], cursor: usize, _source: &[char]) -> Option<isize> {
        // Only at a word-like is it worth looking for one before it: without any, that is every token.
        if tokens.get(cursor)?.kind.is_word_like()
            && tokens.iter_word_like_indices().next() == Some(cursor)
        {
            Some(0)
        } else {
            None
        }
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
    fn tokens_before_the_first_word_do_not_search_for_it_again() {
        let brackets = "[ ".repeat(50_000);
        for (text, matches) in [(brackets.clone(), 0), (format!("{brackets}word"), 1)] {
            let document = Document::new_plain_english_curated(&text);
            assert_eq!(AnchorStart.iter_matches_in_doc(&document).count(), matches);
        }
    }
}
