use super::{Lint, LintKind, Linter, Suggestion};
use crate::TokenStringExt;
use crate::{Document, Span, Token, TokenKind};

/// The spaces and tabs at the start of a line break token, which are the ones before the line
/// break: how many characters they are, and how many spaces they count as. A tab counts as two
/// spaces, as it does for the lexer.
pub(super) fn spaces_before_line_break(line_break: &Token, source: &[char]) -> (usize, usize) {
    line_break
        .span
        .get_content(source)
        .iter()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .fold((0, 0), |(length, count), c| {
            (length + 1, count + if *c == '\t' { 2 } else { 1 })
        })
}

/// Each run of spaces and tabs before a line break inside a line break token: where it starts,
/// how many characters it is, and how many spaces it counts as. A token for an empty line holds
/// two line breaks, and that line can hold spaces. What comes after the last line break is the
/// indentation of the next line, which is no run.
fn spaces_before_line_breaks(line_break: &Token, source: &[char]) -> Vec<(usize, usize, usize)> {
    let mut runs = Vec::new();
    let mut run = (line_break.span.start, 0, 0);

    for (at, c) in line_break.span.get_content(source).iter().enumerate() {
        match c {
            ' ' => run = (run.0, run.1 + 1, run.2 + 1),
            '\t' => run = (run.0, run.1 + 1, run.2 + 2),
            _ => {
                if *c == '\n' && run.1 > 0 {
                    runs.push(run);
                }
                run = (line_break.span.start + at + 1, 0, 0);
            }
        }
    }

    runs
}

#[derive(Debug, Default)]
pub struct Spaces;

impl Linter for Spaces {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let mut output = Vec::new();

        for sentence in document.iter_sentences() {
            for space_idx in sentence.iter_space_indices() {
                if space_idx == 0 {
                    continue;
                }

                let space = &sentence[space_idx];

                let TokenKind::Space(count) = space.kind else {
                    panic!("The space iterator should only return spaces.")
                };

                if count > 1 {
                    output.push(Lint {
                        span: space.span,
                        lint_kind: LintKind::Formatting,
                        suggestions: vec![Suggestion::ReplaceWith(vec![' '])],
                        message: format!(
                            "There are {count} spaces where there should be only one."
                        ),
                        priority: 15,
                    })
                }
            }

            // The spaces before a line break are part of its token.
            for (index, line_break) in sentence.iter().enumerate().filter(|(_, token)| {
                matches!(
                    token.kind,
                    TokenKind::Newline(_) | TokenKind::ParagraphBreak
                )
            }) {
                for (start, length, count) in
                    spaces_before_line_breaks(line_break, document.get_source())
                {
                    // The spaces right after the end of a sentence are for `NoFrenchSpaces`.
                    let after_sentence = index == 0 && start == line_break.span.start;
                    if count <= 1 || after_sentence {
                        continue;
                    }
                    output.push(Lint {
                        span: Span::new(start, start + length),
                        lint_kind: LintKind::Formatting,
                        suggestions: vec![Suggestion::ReplaceWith(vec![' '])],
                        message: format!(
                            "There are {count} spaces where there should be only one."
                        ),
                        priority: 15,
                    });
                }
            }

            if matches!(
                sentence,
                [
                    ..,
                    Token {
                        kind: TokenKind::Word(_),
                        ..
                    },
                    Token {
                        kind: TokenKind::Space(_),
                        ..
                    },
                    Token {
                        kind: TokenKind::Punctuation(_),
                        ..
                    }
                ]
            ) && let Some(space) = sentence.get_rel(-2)
            {
                output.push(Lint {
                    span: space.span,
                    lint_kind: LintKind::Formatting,
                    suggestions: vec![Suggestion::Remove],
                    message: "Unnecessary space at the end of the sentence.".to_owned(),
                    priority: 63,
                })
            }
        }

        output
    }

    fn description(&self) -> &'static str {
        "Words should be separated by at most one space."
    }
}

#[cfg(test)]
mod tests {
    use super::Spaces;
    use crate::linting::tests::{assert_lint_count, assert_no_lints, assert_suggestion_result};

    #[test]
    fn detects_space_before_period() {
        let source = "There is a space at the end of this sentence .";

        assert_lint_count(source, Spaces, 1)
    }

    #[test]
    fn allows_period_without_space() {
        let source = "There isn't a space at the end of this sentence.";

        assert_lint_count(source, Spaces, 0)
    }

    #[test]
    fn detects_spaces_before_a_line_break() {
        assert_suggestion_result(
            "We saw the foo   \nbar today.",
            Spaces,
            "We saw the foo \nbar today.",
        );
        assert_lint_count("We saw the foo   \n\nBar came today.", Spaces, 1);
    }

    #[test]
    fn detects_spaces_after_a_tab_before_a_line_break() {
        assert_suggestion_result(
            "We saw the foo\t  \nbar today.",
            Spaces,
            "We saw the foo \nbar today.",
        );
        assert_lint_count("We saw the foo \t\n\nBar came today.", Spaces, 1);
        assert_no_lints("We saw the foo\n\tbar today.", Spaces);
    }

    #[test]
    fn detects_spaces_on_an_empty_line() {
        assert_suggestion_result(
            "We saw the foo\n   \nbar today.",
            Spaces,
            "We saw the foo\n \nbar today.",
        );
        assert_lint_count("We saw the foo  \n\t\n    bar today.", Spaces, 2);
        assert_no_lints("We saw the foo\n \n    bar today.", Spaces);
    }

    #[test]
    fn detects_spaces_on_an_empty_line_after_a_sentence() {
        assert_suggestion_result(
            "It is here.\n   \nBar is there.",
            Spaces,
            "It is here.\n \nBar is there.",
        );
        assert_lint_count("It is here.   \n   \nBar is there.", Spaces, 1);
        assert_no_lints("It is here.   \n\nBar is there.", Spaces);
    }

    #[test]
    fn allows_indentation_after_a_line_break() {
        assert_no_lints("We saw the foo\n    bar today.", Spaces);
        assert_no_lints("We saw the foo \n    bar today.", Spaces);
    }

    #[test]
    fn ignores_french_spacing() {
        assert_no_lints(
            "This is a short sentence.  This is another short sentence.",
            Spaces,
        );
    }
}
