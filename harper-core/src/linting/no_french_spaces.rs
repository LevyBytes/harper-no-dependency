use super::spaces::spaces_before_line_break;
use super::{Lint, LintKind, Linter, Suggestion};
use crate::TokenStringExt;
use crate::{Document, Span, TokenKind};

#[derive(Debug, Default)]
pub struct NoFrenchSpaces;

impl Linter for NoFrenchSpaces {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let mut output = Vec::new();

        for sentence in document.iter_sentences() {
            // The spaces before a line break are part of its token.
            if let Some(first) = sentence.first()
                && matches!(
                    first.kind,
                    TokenKind::Newline(_) | TokenKind::ParagraphBreak
                )
            {
                let (length, count) = spaces_before_line_break(first, document.get_source());

                if count > 1 {
                    output.push(Lint {
                        span: Span::new(first.span.start, first.span.start + length),
                        lint_kind: LintKind::Formatting,
                        suggestions: vec![Suggestion::ReplaceWith(vec![' '])],
                        message: "French spaces are generally not recommended.".to_owned(),
                        priority: 15,
                    })
                }
                continue;
            }

            if let Some(space_idx) = sentence.iter_space_indices().next() {
                let space = &sentence[space_idx];

                if matches!(space.kind, TokenKind::Space(0)) {
                    continue;
                }
                if space_idx == 0 && space.span.len() != 1 {
                    output.push(Lint {
                        span: space.span,
                        lint_kind: LintKind::Formatting,
                        suggestions: vec![Suggestion::ReplaceWith(vec![' '])],
                        message: "French spaces are generally not recommended.".to_owned(),
                        priority: 15,
                    })
                }
            }
        }

        output
    }

    fn description(&self) -> &str {
        "Stops users from accidentally inserting French spaces."
    }
}

#[cfg(test)]
mod tests {
    use crate::linting::tests::{assert_no_lints, assert_suggestion_result};

    use super::NoFrenchSpaces;

    #[test]
    fn fixes_basic() {
        assert_suggestion_result(
            "This is a short sentence.  This is another short sentence.",
            NoFrenchSpaces::default(),
            "This is a short sentence. This is another short sentence.",
        );
    }

    #[test]
    fn fixes_spaces_before_a_line_break() {
        assert_suggestion_result(
            "This is a short sentence.   \nThis is another short sentence.",
            NoFrenchSpaces,
            "This is a short sentence. \nThis is another short sentence.",
        );
    }

    #[test]
    fn detects_spaces_after_a_tab_before_a_line_break() {
        assert_suggestion_result(
            "This is a short sentence.\t  \nThis is another short sentence.",
            NoFrenchSpaces,
            "This is a short sentence. \nThis is another short sentence.",
        );
    }

    #[test]
    fn detects_a_tab_before_a_line_break() {
        assert_suggestion_result(
            "This is a short sentence.\t\nThis is another short sentence.",
            NoFrenchSpaces,
            "This is a short sentence. \nThis is another short sentence.",
        );
    }

    #[test]
    fn allows_one_space_before_a_line_break() {
        assert_no_lints(
            "This is a short sentence. \n    This is another short sentence.",
            NoFrenchSpaces,
        );
    }
}
