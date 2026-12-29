use crate::linting::{Lint, LintKind, Linter};
use crate::{CharStringExt, Document, Punctuation, Span, Token, TokenStringExt};

/// The most words of the question, as in "The best part?"
const MAX_QUESTION_WORDS: usize = 4;

/// The most words of the answer.
const MAX_ANSWER_WORDS: usize = 8;

/// Flags a short question that the writer answers at once: "The result? Chaos."
pub(super) struct SlopSelfAnsweredQuestion;

fn words(sentence: &[Token]) -> impl Iterator<Item = &Token> {
    sentence.iter().filter(|token| token.kind.is_word())
}

impl Linter for SlopSelfAnsweredQuestion {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let source = document.get_source();
        let mut lints = Vec::new();

        for paragraph in document.iter_paragraphs() {
            let sentences: Vec<&[Token]> = paragraph.iter_sentences().collect();

            for pair in sentences.windows(2) {
                let [question, answer] = pair else {
                    continue;
                };
                let (Some(first), Some(mark)) = (words(question).next(), question.last()) else {
                    continue;
                };

                if mark.kind.as_punctuation() == Some(&Punctuation::Question)
                    && first.get_ch(source).eq_str("the")
                    && words(question).count() <= MAX_QUESTION_WORDS
                    && (1..=MAX_ANSWER_WORDS).contains(&words(answer).count())
                    // Another question is no answer.
                    && answer.last().and_then(|token| token.kind.as_punctuation())
                        != Some(&Punctuation::Question)
                {
                    lints.push(Lint {
                        span: Span::new(first.span.start, mark.span.end),
                        lint_kind: LintKind::Style,
                        suggestions: vec![],
                        message: "A question that the next sentence answers at once is a setup. State the answer.".to_owned(),
                        priority: 127,
                    });
                }
            }
        }

        lints
    }

    fn description(&self) -> &str {
        "Flags a short question that the writer answers at once, such as `The result? Chaos.`"
    }
}

#[cfg(test)]
mod tests {
    use super::SlopSelfAnsweredQuestion;
    use crate::linting::tests::{assert_lint_count, assert_no_lints};

    #[test]
    fn flags_setups() {
        for text in [
            "The result? Chaos.",
            "We shipped it on Friday. The best part? It learns.",
        ] {
            assert_lint_count(text, SlopSelfAnsweredQuestion, 1);
        }
    }

    #[test]
    fn allows_two_questions_in_a_row() {
        assert_no_lints("The date? The time?", SlopSelfAnsweredQuestion);
        assert_lint_count("The date? The time? Unknown.", SlopSelfAnsweredQuestion, 1);
    }

    #[test]
    fn allows_real_questions() {
        for text in [
            "What is the result? Nobody knows yet.",
            "The result of the long test run on Friday? Nobody knows yet.",
            "The result?",
            "The result?\n\nWe will see on Friday.",
        ] {
            assert_no_lints(text, SlopSelfAnsweredQuestion);
        }
    }
}
