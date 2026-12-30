use crate::linting::{Lint, LintKind, Linter};
use crate::{Document, Punctuation};

/// The number of em dashes that any text may have.
const ALLOWED: usize = 2;

/// The number of words for which a text may have one more.
const WORDS_FOR_ONE_MORE: usize = 250;

/// Flags the em dashes beyond a few. A text with one in every other sentence leans on them.
pub(super) struct SlopDashes;

impl Linter for SlopDashes {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let tokens = document.get_tokens();
        let words = tokens.iter().filter(|token| token.kind.is_word()).count();
        let allowed = ALLOWED + words / WORDS_FOR_ONE_MORE;

        let dashes: Vec<_> = tokens
            .iter()
            .filter(|token| token.kind.as_punctuation() == Some(&Punctuation::EmDash))
            .collect();
        let count = dashes.len();

        dashes
            .into_iter()
            .skip(allowed)
            .map(|dash| Lint {
                span: dash.span,
                lint_kind: LintKind::Style,
                suggestions: vec![],
                message: format!(
                    "This text has {count} em dashes in {words} words. A comma, a period or parentheses often read better."
                ),
                priority: 127,
            })
            .collect()
    }

    fn description(&self) -> &str {
        "Flags em dashes beyond two, plus one for every 250 words of the text."
    }
}

#[cfg(test)]
mod tests {
    use super::SlopDashes;
    use crate::linting::tests::{assert_lint_count, assert_no_lints};

    #[test]
    fn allows_a_few() {
        assert_no_lints("It works \u{2014} mostly \u{2014} on Windows.", SlopDashes);
    }

    #[test]
    fn flags_the_rest() {
        assert_lint_count(
            "It works \u{2014} mostly \u{2014} on Windows \u{2014} and on Linux \u{2014} too.",
            SlopDashes,
            2,
        );
    }

    #[test]
    fn allows_more_in_long_text() {
        let text =
            "The cache keeps files. ".repeat(70) + "It \u{2014} works \u{2014} well \u{2014} here.";
        assert_no_lints(&text, SlopDashes);
    }
}
