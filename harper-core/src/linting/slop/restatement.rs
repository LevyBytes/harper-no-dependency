use crate::char_ext::CharExt;
use crate::linting::{Lint, LintKind, Linter};
use crate::{Document, Punctuation, Span, Token, TokenStringExt};

/// The most words of each half.
const MAX_WORDS: usize = 14;

/// The most words from the repeated word to the word that denies.
const MAX_WORDS_TO_DENIAL: usize = 3;

/// The most words from the start of the clause to the repeated word, as in "where the".
const MAX_WORDS_TO_SUBJECT: usize = 3;

/// Words that deny what follows them.
const DENIALS: &[&str] = &["not", "never", "no", "cannot", "neither", "nor"];

/// Words that start the clause which says the first half again.
const CLAUSE_STARTS: &[&str] = &[
    "where", "wherever", "what", "whatever", "that", "which", "when", "whenever", "while",
];

/// Verbs of saying, seeing and knowing. After one of them, "that" brings in what was said or
/// seen, which is a new fact: "saw that the door was not damaged".
const REPORTING_VERBS: &[&str] = &[
    "add",
    "added",
    "adding",
    "adds",
    "admit",
    "admits",
    "admitted",
    "admitting",
    "agree",
    "agreed",
    "agreeing",
    "agrees",
    "announce",
    "announced",
    "announces",
    "announcing",
    "argue",
    "argued",
    "argues",
    "arguing",
    "assume",
    "assumed",
    "assumes",
    "assuming",
    "believe",
    "believed",
    "believes",
    "believing",
    "check",
    "checked",
    "checking",
    "checks",
    "claim",
    "claimed",
    "claiming",
    "claims",
    "conclude",
    "concluded",
    "concludes",
    "concluding",
    "confirm",
    "confirmed",
    "confirming",
    "confirms",
    "decide",
    "decided",
    "decides",
    "deciding",
    "discover",
    "discovered",
    "discovering",
    "discovers",
    "ensure",
    "ensured",
    "ensures",
    "ensuring",
    "explain",
    "explained",
    "explaining",
    "explains",
    "feel",
    "feeling",
    "feels",
    "felt",
    "find",
    "finding",
    "finds",
    "found",
    "hear",
    "heard",
    "hearing",
    "hears",
    "hope",
    "hoped",
    "hopes",
    "hoping",
    "indicate",
    "indicated",
    "indicates",
    "indicating",
    "knew",
    "know",
    "knowing",
    "knows",
    "learn",
    "learned",
    "learning",
    "learns",
    "mean",
    "meaning",
    "means",
    "meant",
    "mention",
    "mentioned",
    "mentioning",
    "mentions",
    "note",
    "noted",
    "notes",
    "notice",
    "noticed",
    "notices",
    "noticing",
    "noting",
    "observe",
    "observed",
    "observes",
    "observing",
    "prove",
    "proved",
    "proves",
    "proving",
    "realize",
    "realized",
    "realizes",
    "realizing",
    "remark",
    "remarked",
    "remarking",
    "remarks",
    "report",
    "reported",
    "reporting",
    "reports",
    "reveal",
    "revealed",
    "revealing",
    "reveals",
    "said",
    "saw",
    "say",
    "saying",
    "says",
    "see",
    "seeing",
    "sees",
    "show",
    "showed",
    "showing",
    "shows",
    "state",
    "stated",
    "states",
    "stating",
    "suggest",
    "suggested",
    "suggesting",
    "suggests",
    "tell",
    "telling",
    "tells",
    "think",
    "thinking",
    "thinks",
    "thought",
    "told",
    "understand",
    "understanding",
    "understands",
    "understood",
    "verified",
    "verifies",
    "verify",
    "verifying",
    "warn",
    "warned",
    "warning",
    "warns",
    "write",
    "writes",
    "writing",
    "wrote",
];

/// Flags a statement that is said twice in one sentence, first as what happens and then as what
/// does not: "The edits keep away from the fixes and fall where the fixes do not reach."
pub(super) struct SlopRestatement;

fn is_denial(word: &str) -> bool {
    DENIALS.contains(&word) || word.ends_with("n\x27t")
}

/// Whether the word can be the thing that both halves are about.
fn is_subject_matter(token: &Token, text: &str) -> bool {
    text.chars().count() >= 3
        && token.kind.is_noun()
        && !token.kind.is_pronoun()
        && !token.kind.is_determiner()
        && !token.kind.is_preposition()
        && !token.kind.is_conjunction()
        && !token.kind.is_auxiliary_verb()
        && !CLAUSE_STARTS.contains(&text)
        && !is_denial(text)
}

impl Linter for SlopRestatement {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let source = document.get_source();
        let mut lints = Vec::new();

        for sentence in document.iter_sentences() {
            // Each word, and whether a mark such as a comma parts it from the word before.
            let mut words: Vec<(&Token, String, bool)> = Vec::new();
            let mut after_mark = false;
            for token in sentence {
                if token.kind.is_word() {
                    let text = token
                        .get_ch(source)
                        .iter()
                        .map(|c| c.normalized().to_ascii_lowercase())
                        .collect();
                    words.push((token, text, after_mark));
                    after_mark = false;
                } else if let Some(mark) = token.kind.as_punctuation() {
                    after_mark |= matches!(
                        mark,
                        Punctuation::Comma
                            | Punctuation::Semicolon
                            | Punctuation::Colon
                            | Punctuation::EmDash
                            | Punctuation::EnDash
                            | Punctuation::OpenRound
                            | Punctuation::CloseRound
                    );
                }
            }

            for and in 1usize..words.len() {
                if words[and].1 != "and" {
                    continue;
                }
                // Each half is one stretch without such a mark.
                let start = (and.saturating_sub(MAX_WORDS)..and)
                    .rev()
                    .find(|at| words[*at].2)
                    .unwrap_or(and.saturating_sub(MAX_WORDS));
                let end = (and + 1..words.len().min(and + 1 + MAX_WORDS))
                    .find(|at| words[*at].2)
                    .unwrap_or(words.len().min(and + 1 + MAX_WORDS));
                let first = &words[start..and];
                let second = &words[and + 1..end];

                // The first half says what happens.
                if first.iter().any(|(_, text, _)| is_denial(text)) {
                    continue;
                }

                // The second half has a clause that starts with a thing of the first half, and
                // denies: "where the fixes do not".
                let restated = second
                    .iter()
                    .enumerate()
                    .find_map(|(at, (token, text, _))| {
                        let in_clause =
                            (at.saturating_sub(MAX_WORDS_TO_SUBJECT)..at).any(|start| {
                                let (_, word, _) = &second[start];
                                // The word before the second half is "and".
                                // One word can stand between the verb and "that": "told us that".
                                let reported = word == "that"
                                    && second[start.saturating_sub(2)..start].iter().any(
                                        |(_, verb, _)| REPORTING_VERBS.contains(&verb.as_str()),
                                    );
                                CLAUSE_STARTS.contains(&word.as_str()) && !reported
                            });
                        let denial = second[at + 1..]
                            .iter()
                            .take(MAX_WORDS_TO_DENIAL)
                            .position(|(_, after, _)| is_denial(after))?;

                        (in_clause
                            && is_subject_matter(token, text)
                            && first.iter().any(|(_, earlier, _)| earlier == text))
                        .then_some(at + 1 + denial)
                    });
                let Some(denial) = restated else {
                    continue;
                };

                // The lint ends with the word after the denial, or with the denial.
                let end = second.get(denial + 1).unwrap_or(&second[denial]).0;
                lints.push(Lint {
                    span: Span::new(words[and].0.span.start, end.span.end),
                    lint_kind: LintKind::Style,
                    suggestions: vec![],
                    message: "This says the same thing twice, first as what happens and then as what does not. Say it once.".to_owned(),
                    priority: 127,
                });
                break;
            }
        }

        lints
    }

    fn description(&self) -> &str {
        "Flags a statement that is said again as its own negative, such as `The edits keep away from the fixes and fall where the fixes do not reach.`"
    }
}

#[cfg(test)]
mod tests {
    use super::SlopRestatement;
    use crate::linting::tests::{assert_lint_count, assert_no_lints};

    #[test]
    fn flags_a_statement_said_again_as_its_negative() {
        for text in [
            "With --fix, the edits keep away from the fixes and fall where the fixes do not reach.",
            "The edits keep away from the fixes and fall where the fixes don\x27t reach.",
            "The cache holds the hot rows and skips what the hot rows never touch.",
            "The tool reads the settings\n    and stays out of places that the settings cannot name.",
        ] {
            assert_lint_count(text, SlopRestatement, 1);
        }
    }

    #[test]
    fn allows_a_clause_after_a_verb_of_seeing() {
        for text in [
            "She opened the door and saw that the door was not damaged.",
            "We ran the tests and found that the tests did not cover the parser.",
            "He checked the logs and told us that the logs did not show errors.",
            "She opened the door and saw clearly that the door was not damaged.",
            "The tool read the logs and observed that the logs did not contain errors.",
            "He read the logs twice, noticing that the logs did not show errors and that they were short.",
        ] {
            assert_no_lints(text, SlopRestatement);
        }
        assert_lint_count(
            "The edits avoid the fixes and land in places that the fixes do not touch.",
            SlopRestatement,
            1,
        );
    }

    #[test]
    fn allows_two_statements() {
        for text in [
            "The edits avoid the fixes.",
            "With --fix, the edits go where the fixes do not reach.",
            "It reads the file and does not change the file.",
            "We fixed the parser and the parser no longer crashes.",
            "The file is not there and we looked where the file was.",
            "She opened the door and saw that the room was not empty.",
            "The fixes come first and the edits follow.",
            "She found the key, and when she went back to the table for it, she found she could not reach it.",
            "There are things between Daisy and me that you will never know, things that neither of us can forget.",
        ] {
            assert_no_lints(text, SlopRestatement);
        }
    }
}
