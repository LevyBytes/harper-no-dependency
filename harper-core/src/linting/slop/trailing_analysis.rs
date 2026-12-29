use crate::linting::{Lint, LintKind, Linter};
use crate::{CharStringExt, Document};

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

/// Flags a clause after a comma that comments on the sentence: ", highlighting its importance".
pub(super) struct SlopTrailingAnalysis;

impl Linter for SlopTrailingAnalysis {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let source = document.get_source();

        document
            .get_tokens()
            .windows(5)
            .filter_map(|window| {
                let [comma, space, verb, space_after, next] = window else {
                    return None;
                };

                (comma.kind.is_comma()
                    && space.kind.is_whitespace()
                    && verb.kind.is_word()
                    && verb.get_ch(source).eq_any_ignore_ascii_case_str(VERBS)
                    && space_after.kind.is_whitespace()
                    && next.kind.is_word()
                    && next.get_ch(source).eq_any_ignore_ascii_case_str(NEXT))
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
