use crate::{
    Lint, Token, TokenStringExt,
    char_string::CharStringExt,
    expr::{Expr, FixedPhrase},
    linting::{
        ExprLinter, LintKind, Suggestion,
        expr_linter::{Chunk, followed_by_word, preceded_by_word},
    },
};

/// Words before "the cats out of the bag" that make it about several cats, as in "let the cats out of the bag".
const BEFORE_PLURAL: &[&str] = &[
    "all", "both", "bring", "bringing", "brings", "brought", "get", "gets", "getting", "got",
    "gotten", "had", "has", "have", "having", "keep", "keeping", "keeps", "kept", "let", "lets",
    "letting", "pull", "pulled", "pulling", "pulls", "take", "taken", "takes", "taking", "took",
    "want", "wanted", "wants", "with",
];

/// Verbs after "the cats out of the bag" that have it as their subject.
const AFTER_PLURAL: &[&str] = &["are", "have", "were"];

pub struct CatsOutOfTheBag {
    expr: FixedPhrase,
}

impl Default for CatsOutOfTheBag {
    fn default() -> Self {
        Self {
            expr: FixedPhrase::from_phrase("the cats out of the bag"),
        }
    }
}

impl ExprLinter for CatsOutOfTheBag {
    type Unit = Chunk;

    fn expr(&self) -> &dyn Expr {
        &self.expr
    }

    fn match_to_lint_with_context(
        &self,
        toks: &[Token],
        src: &[char],
        ctx: Option<(&[Token], &[Token])>,
    ) -> Option<Lint> {
        let is_any = |t: &Token, words| t.get_ch(src).eq_any_ignore_ascii_case_str(words);

        if preceded_by_word(ctx, |t| is_any(t, BEFORE_PLURAL))
            || followed_by_word(ctx, |t| is_any(t, AFTER_PLURAL))
        {
            return None;
        }

        let cats = toks.iter_words().nth(1)?;

        Some(Lint {
            span: cats.span,
            lint_kind: LintKind::Punctuation,
            suggestions: vec![Suggestion::replace_with_match_case_str(
                "cat's",
                cats.get_ch(src),
            )],
            message: "Did you mean the contraction `cat's` instead of the plural `cats`?"
                .to_owned(),
            priority: 31,
        })
    }

    fn description(&self) -> &str {
        "Corrects plural `cats` to the contraction `cat's` in the idiom `the cat's out of the bag`."
    }
}

#[cfg(test)]
mod tests {
    use crate::linting::tests::{assert_no_lints, assert_suggestion_result};

    use super::CatsOutOfTheBag;

    #[test]
    fn fix_cats_out_of_the_bag() {
        for (bad, good) in [
            (
                "at this point the cats out of the bag and we need to figure out how to live in this reality",
                "at this point the cat's out of the bag and we need to figure out how to live in this reality",
            ),
            (
                "The cats out of the bag now.",
                "The cat's out of the bag now.",
            ),
            (
                "Everyone knows the cats\n    out of the bag.",
                "Everyone knows the cat's\n    out of the bag.",
            ),
            ("THE CATS OUT OF THE BAG!", "THE CAT'S OUT OF THE BAG!"),
        ] {
            assert_suggestion_result(bad, CatsOutOfTheBag::default(), good);
        }
    }

    #[test]
    fn dont_flag_several_cats() {
        for text in [
            "We let the cats out of the bag.",
            "We let\n    the cats out of the bag.",
            "Letting the cats out of the bag was a mistake.",
            "Getting the cats out of the bag took hours.",
            "With the cats out of the bag, we can go home.",
            "The cats out of the bag are mine.",
        ] {
            assert_no_lints(text, CatsOutOfTheBag::default());
        }
    }
}
