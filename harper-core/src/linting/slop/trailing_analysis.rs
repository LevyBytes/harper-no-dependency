use crate::linting::{Lint, LintKind, Linter};
use crate::{CharStringExt, Document, Token, TokenKind};

/// Verbs that end a sentence with a comment on what it means.
const VERBS: &[&str] = &[
    "cementing",
    "demonstrating",
    "emphasising",
    "emphasizing",
    "highlighting",
    "illustrating",
    "reflecting",
    "showcasing",
    "signaling",
    "signalling",
    "solidifying",
    "underlining",
    "underscoring",
];

/// Words that follow such a verb when it comments, as in ", highlighting the importance".
const NEXT: &[&str] = &[
    "a", "an", "her", "his", "how", "its", "our", "that", "the", "their", "this",
];

/// Words that go on with a clause after a comma, as in ", highlighting the risk, which grows".
const GOES_ON: &[&str] = &[
    "and", "as", "but", "or", "that", "which", "while", "who", "whose",
];

/// How far the rest of a sentence is read to tell where a clause ends.
const MAX_TOKENS_TO_THE_END: usize = 120;

/// Whether the clause that these tokens are the rest of runs to the end of its sentence. After
/// a later comma, the sentence can go on with its own verb, as in "The editor, highlighting the
/// passages, kept reading." Then the clause is an aside about what somebody does. A comma
/// before a word such as "which" goes on with the clause, and the next comma decides.
fn runs_to_the_end(rest: &[Token], source: &[char]) -> bool {
    for (at, token) in rest.iter().enumerate().take(MAX_TOKENS_TO_THE_END) {
        if token.kind.is_sentence_terminator() || matches!(token.kind, TokenKind::ParagraphBreak) {
            return true;
        }
        if token.kind.is_comma() {
            let goes_on = rest[at + 1..]
                .iter()
                .find(|token| !token.kind.is_whitespace())
                .is_none_or(|word| word.get_ch(source).eq_any_ignore_ascii_case_str(GOES_ON));
            if !goes_on {
                return false;
            }
        }
    }

    true
}

/// Flags a clause after a comma that comments on the sentence: ", highlighting its importance".
pub(super) struct SlopTrailingAnalysis;

impl Linter for SlopTrailingAnalysis {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let source = document.get_source();

        let tokens = document.get_tokens();

        tokens
            .windows(5)
            .enumerate()
            .filter_map(|(at, window)| {
                let [comma, space, verb, space_after, next] = window else {
                    return None;
                };

                (comma.kind.is_comma()
                    && space.kind.is_whitespace()
                    && verb.kind.is_word()
                    && verb.get_ch(source).eq_any_ignore_ascii_case_str(VERBS)
                    && space_after.kind.is_whitespace()
                    && next.kind.is_word()
                    && next.get_ch(source).eq_any_ignore_ascii_case_str(NEXT)
                    && runs_to_the_end(&tokens[at + 5..], source))
                .then(|| Lint {
                    span: verb.span,
                    lint_kind: LintKind::Style,
                    suggestions: vec![],
                    message: "This clause comments on the sentence without adding a fact. Say what follows from it, or end the sentence.".to_owned(),
                    priority: 127,
                })
            })
            .collect()
    }

    fn description(&self) -> &str {
        "Flags clauses that comment on a sentence instead of adding to it, such as `, highlighting its importance`."
    }
}

#[cfg(test)]
mod tests {
    use super::SlopTrailingAnalysis;
    use crate::linting::tests::{assert_lint_count, assert_no_lints};

    #[test]
    fn flags_trailing_analysis() {
        for text in [
            "The launch adds file search, highlighting the commitment of the team.",
            "Sales rose,\n    reflecting how the market changed.",
            "It shipped on time, Underscoring its importance.",
        ] {
            assert_lint_count(text, SlopTrailingAnalysis, 1);
        }
    }

    #[test]
    fn allows_a_clause_between_commas() {
        assert_no_lints(
            "The editor, highlighting the passages, kept reading.",
            SlopTrailingAnalysis,
        );
        assert_lint_count(
            "It shipped on time, highlighting the care of the team, which nobody doubted.",
            SlopTrailingAnalysis,
            1,
        );
        assert_no_lints(
            "The editor, highlighting the passages, which were vivid, kept reading.",
            SlopTrailingAnalysis,
        );
    }

    #[test]
    fn allows_other_uses() {
        for text in [
            "She spent the day highlighting the passages.",
            "After reflecting, we changed the plan.",
            "The editor, highlighting in yellow, kept reading.",
        ] {
            assert_no_lints(text, SlopTrailingAnalysis);
        }
    }
}
