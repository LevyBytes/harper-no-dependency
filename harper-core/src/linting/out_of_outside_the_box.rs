use crate::{
    CharStringExt, Lint, Span, Token, TokenStringExt,
    expr::{Expr, SequenceExpr},
    linting::{
        ExprLinter, LintKind, Suggestion,
        expr_linter::{Chunk, preceded_by_word},
    },
};

pub struct OutOfOutsideTheBox {
    expr: SequenceExpr,
}

impl Default for OutOfOutsideTheBox {
    fn default() -> Self {
        Self {
            expr: SequenceExpr::any_of([
                Box::new(
                    SequenceExpr::any_of([
                        Box::new(SequenceExpr::aco("out").t_ws().t_aco("side")),
                        Box::new(SequenceExpr::aco("outside")),
                    ])
                    .then_optional(SequenceExpr::whitespace().t_aco("of")),
                ),
                Box::new(SequenceExpr::aco("out").t_ws().t_aco("of")),
            ])
            .t_ws()
            .then_word_seq(&["the", "box"]),
        }
    }
}

impl ExprLinter for OutOfOutsideTheBox {
    type Unit = Chunk;

    fn match_to_lint_with_context(
        &self,
        toks: &[Token],
        src: &[char],
        ctx: Option<(&[Token], &[Token])>,
    ) -> Option<Lint> {
        let words: Vec<_> = toks.iter_words().collect();
        // One of these, without "the box":
        // 0:outside
        // 0:outside        1:of
        // 0:out     1:side
        // 0:out     1:side 2:of
        // 0:out            1:of
        let phrase = words.get(..words.len().checked_sub(2)?)?;
        let span = Span::new(phrase.first()?.span.start, phrase.last()?.span.end);
        let is_word = |i: usize, word| phrase.get(i).is_some_and(|t| t.get_ch(src).eq_str(word));

        if is_word(1, "of")
            && preceded_by_word(ctx, |t| {
                t.get_ch(src)
                    .eq_any_ignore_ascii_case_str(&["think", "thinking", "thinks", "thought"])
            })
        {
            return Some(Lint {
                span,
                lint_kind: LintKind::Usage,
                suggestions: vec![Suggestion::replace_with_match_case_str(
                    "outside",
                    span.get_content(src),
                )],
                message: "Use `outside the box` when referring to creative or original thinking."
                    .to_owned(),
                ..Default::default()
            });
        }

        let is_out_of = is_word(0, "out") && is_word(1, "of");

        if !is_out_of
            && preceded_by_word(ctx, |t| {
                t.get_ch(src).eq_any_ignore_ascii_case_str(&[
                    "right", "straight", "work", "worked", "working", "works",
                ])
            })
        {
            return Some(Lint {
                span,
                lint_kind: LintKind::Usage,
                suggestions: vec![Suggestion::replace_with_match_case_str(
                    "out of",
                    span.get_content(src),
                )],
                message: "Use `out of the box` when referring to something that works immediately without setup or customization.".to_owned(),
                ..Default::default()
            });
        }
        None
    }

    fn expr(&self) -> &dyn Expr {
        &self.expr
    }

    fn description(&self) -> &str {
        "Checks for incorrect mixing of the idioms `think outside the box` and `out of the box`."
    }
}

#[cfg(test)]
mod tests {
    use crate::linting::tests::{assert_no_lints, assert_suggestion_result};

    use super::OutOfOutsideTheBox;

    #[test]
    fn think_out_of_the_box() {
        assert_suggestion_result(
            "think out of the box",
            OutOfOutsideTheBox::default(),
            "think outside the box",
        );
    }

    #[test]
    fn dont_flag_right_out_of_the_box() {
        assert_no_lints(
            "it works right out of the box",
            OutOfOutsideTheBox::default(),
        );
        assert_no_lints(
            "it works right\n    out\n    of the box",
            OutOfOutsideTheBox::default(),
        );
    }

    #[test]
    fn across_line_breaks() {
        assert_suggestion_result(
            "it works right\n    outside\n    the\n    box",
            OutOfOutsideTheBox::default(),
            "it works right\n    out of\n    the\n    box",
        );
        assert_suggestion_result(
            "think\n    out of\n    the box",
            OutOfOutsideTheBox::default(),
            "think\n    outside\n    the box",
        );
    }

    #[test]
    fn right_outside_the_box() {
        assert_suggestion_result(
            "it works right outside the box",
            OutOfOutsideTheBox::default(),
            "it works right out of the box",
        );
    }

    #[test]
    fn right_out_side_the_box() {
        assert_suggestion_result(
            "it works right out side the box",
            OutOfOutsideTheBox::default(),
            "it works right out of the box",
        );
    }

    #[test]
    fn right_outside_of_the_box() {
        assert_suggestion_result(
            "it works right outside of the box",
            OutOfOutsideTheBox::default(),
            "it works right out of the box",
        );
    }

    #[test]
    fn right_out_side_of_the_box() {
        assert_suggestion_result(
            "it works right out side of the box",
            OutOfOutsideTheBox::default(),
            "it works right out of the box",
        );
    }
}
