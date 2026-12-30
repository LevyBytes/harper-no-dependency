use crate::char_ext::CharExt;
use crate::linting::{Lint, LintKind, Linter};
use crate::{Document, Punctuation, Span, Token, TokenStringExt};

/// Forms of "be" with "not" attached.
const NEGATED_BE: &[&str] = &["isn't", "wasn't", "aren't", "weren't"];

/// Words that "not" follows to deny a statement, as in "it's not".
const BE: &[&str] = &[
    "is", "was", "are", "were", "it's", "that's", "they're", "he's", "she's", "there's",
];

/// Words that start the second half, as in "it's Y".
const PIVOTS: &[&str] = &["it's", "that's", "they're", "he's", "she's", "we're"];

/// Subjects that start the second half together with a form of "be", as in "it is Y".
const PIVOT_SUBJECTS: &[&str] = &["it", "that", "this", "they", "these", "those"];

/// The most words from the denial to the second half.
const MAX_WORDS: usize = 14;

/// The most words from the denial to a second half that is a sentence of its own, and the most
/// words of that sentence. Two longer sentences are seldom one figure of speech.
const MAX_WORDS_ACROSS_SENTENCES: usize = 5;

/// Flags a statement that first says what something is not: "It's not X, it's Y", "not just X but Y"
/// and "Not X. Not Y."
pub(super) struct SlopContrast;

struct Word<'a> {
    token: &'a Token,
    /// The index among the tokens of the paragraph.
    index: usize,
    text: String,
}

impl Word<'_> {
    fn is_any(&self, words: &[&str]) -> bool {
        words.contains(&self.text.as_str())
    }
}

/// Adverbs that can stand between "it's" and "not".
const ADVERBS: &[&str] = &[
    "actually",
    "also",
    "certainly",
    "clearly",
    "definitely",
    "even",
    "just",
    "now",
    "obviously",
    "probably",
    "really",
    "simply",
    "still",
    "surely",
    "then",
];

/// The most adverbs between "it's" and "not".
const MAX_ADVERBS: usize = 2;

fn lint(start: &Token, end: &Token, message: &str) -> Lint {
    Lint {
        span: Span::new(start.span.start, end.span.end),
        lint_kind: LintKind::Style,
        suggestions: vec![],
        message: message.to_owned(),
        priority: 127,
    }
}

impl Linter for SlopContrast {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let source = document.get_source();
        let mut lints = Vec::new();

        for paragraph in document.iter_paragraphs() {
            let words: Vec<Word> = paragraph
                .iter()
                .enumerate()
                .filter(|(_, token)| token.kind.is_word())
                .map(|(index, token)| Word {
                    token,
                    index,
                    text: token
                        .get_ch(source)
                        .iter()
                        .map(|c| c.normalized().to_ascii_lowercase())
                        .collect(),
                })
                .collect();

            // The marks between a word and the one before it.
            let marks_before = |word: usize| {
                paragraph[words[word - 1].index + 1..words[word].index]
                    .iter()
                    .filter_map(|token| token.kind.as_punctuation())
            };
            let is_break = |mark: &Punctuation| {
                matches!(
                    mark,
                    Punctuation::Comma
                        | Punctuation::Period
                        | Punctuation::Semicolon
                        | Punctuation::EmDash
                        | Punctuation::EnDash
                )
            };

            let mut next = 0;
            for at in 0..words.len() {
                if at < next {
                    continue;
                }

                // "isn't", or "not" after "is" or "it's"
                let denial = if words[at].is_any(NEGATED_BE) {
                    Some(at)
                } else if words[at].text == "not" && at > 0 && words[at - 1].is_any(BE) {
                    Some(at - 1)
                } else {
                    None
                };
                let Some(start) = denial else {
                    continue;
                };

                let is_additive = words
                    .get(at + 1)
                    .is_some_and(|word| word.is_any(&["just", "merely", "simply"]));

                let mut periods = 0;
                for to in at + 1..words.len().min(at + 1 + MAX_WORDS) {
                    let mut has_break = false;
                    let mut is_question = false;
                    for mark in marks_before(to) {
                        has_break |= is_break(mark);
                        periods += usize::from(*mark == Punctuation::Period);
                        is_question |= matches!(mark, Punctuation::Question | Punctuation::Bang);
                    }
                    if is_question || periods > 1 {
                        break;
                    }

                    // A second half that denies as well is no contrast: "It isn't there. It's
                    // not in the archive."
                    // An adverb can come first: "It's still not tested."
                    let denies = |word: usize| {
                        words[words.len().min(word)..]
                            .iter()
                            .take(MAX_ADVERBS + 1)
                            .find(|word| !word.is_any(ADVERBS))
                            .is_some_and(|word| word.is_any(&["not", "never"]))
                    };
                    let is_pivot = has_break
                        && ((words[to].is_any(PIVOTS) && !denies(to + 1))
                            || (words[to].is_any(PIVOT_SUBJECTS)
                                && words
                                    .get(to + 1)
                                    .is_some_and(|be| be.is_any(&["is", "was", "are", "were"]))
                                && !denies(to + 2)));
                    let is_but = is_additive && periods == 0 && words[to].text == "but";

                    // "The question isn't the model. It's the eval."
                    let is_close = periods == 0 || {
                        let rest = (to + 1..words.len())
                            .take_while(|&word| {
                                !marks_before(word).any(|mark| {
                                    matches!(
                                        mark,
                                        Punctuation::Period
                                            | Punctuation::Question
                                            | Punctuation::Bang
                                    )
                                })
                            })
                            .count();
                        to - at <= MAX_WORDS_ACROSS_SENTENCES && rest < MAX_WORDS_ACROSS_SENTENCES
                    };

                    if (is_pivot && is_close) || is_but {
                        lints.push(lint(
                            words[start].token,
                            words[to].token,
                            "This says what something is not before saying what it is. State the point directly.",
                        ));
                        next = to + 1;
                        break;
                    }
                }
            }
        }

        // "Not X. Not Y."
        let mut after_not = false;
        for sentence in document.iter_sentences() {
            let mut words = sentence.iter().filter(|token| token.kind.is_word());
            let first = words.next();
            let starts_with_not = first.is_some_and(|word| {
                word.get_ch(source)
                    .iter()
                    .map(char::to_ascii_lowercase)
                    .eq("not".chars())
            }) && words.count() < 6;

            if starts_with_not
                && after_not
                && let Some(first) = first
            {
                lints.push(lint(
                    first,
                    first,
                    "A list of what something is not delays the point. Say what it is.",
                ));
            }
            after_not = starts_with_not;
        }

        lints
    }

    fn description(&self) -> &str {
        "Flags statements that first say what something is not, such as `It's not X, it's Y` and `not just X but Y`."
    }
}

#[cfg(test)]
mod tests {
    use super::SlopContrast;
    use crate::linting::tests::{assert_lint_count, assert_no_lints};

    #[test]
    fn flags_contrasts() {
        for text in [
            "It's not a bug, it's a feature.",
            "It\u{2019}s not a bug \u{2014} it\u{2019}s a feature.",
            "The question isn't the model. It's the eval.",
            "This isn't about speed; it is about trust.",
            "The problem is not the cache.\n    It's the lock.",
            "It is not just a cache but a way of working.",
            "The tool isn't merely fast, it's correct.",
        ] {
            assert_lint_count(text, SlopContrast, 1);
        }
    }

    #[test]
    fn flags_negative_lists() {
        assert_lint_count("Not a framework. Not a library. A habit.", SlopContrast, 1);
    }

    #[test]
    fn allows_plain_denials() {
        for text in [
            "The cache isn't ready.",
            "It is not ready, and we will ship it next week.",
            "The file isn't there. We looked twice. Then we asked the owner, and it turned out that it was moved.",
            "Is it not ready? It's late.",
            "It was not only fast but also small.",
            "Not yet. We ship on Tuesday.",
            "The file is not in the folder that we looked at. It's in the archive.",
            "It isn't ready. It's going to take the team another week to finish all of it.",
            "I'm not sure, it's late.",
        ] {
            assert_no_lints(text, SlopContrast);
        }
    }

    #[test]
    fn allows_a_denial_after_an_adverb() {
        for text in [
            "The file isn't ready. It's still not tested.",
            "The file isn't ready. It is probably still not tested.",
            "The files aren't ready. They are also not tested.",
        ] {
            assert_no_lints(text, SlopContrast);
        }
        assert_lint_count("The file isn't lost. It's still here.", SlopContrast, 1);
    }

    #[test]
    fn a_later_sentence_does_not_change_the_lint() {
        let later = " We found it after searching for a very long time.";
        for contrast in [
            "The file isn't there. It's here!",
            "The file isn't there. It's here.",
            "The file isn't there. It's here?",
        ] {
            assert_lint_count(contrast, SlopContrast, 1);
            assert_lint_count(&format!("{contrast}{later}"), SlopContrast, 1);
        }
    }

    #[test]
    fn allows_two_denials_in_a_row() {
        for text in [
            "The file isn't there. It's not in the archive.",
            "The file isn't there. It is not in the archive.",
            "The file isn't there, it's never in the archive.",
            "The files aren't there. They are not in the archive.",
        ] {
            assert_no_lints(text, SlopContrast);
        }
    }
}
