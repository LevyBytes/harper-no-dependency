//! Weir is a programming language for finding errors in natural language.
//! See the [Weir page](https://github.com/LevyBytes/harper-no-dependency/blob/master/docs/weir.md) for more details.

mod ast;
mod error;
mod optimize;
mod parsing;

use std::collections::VecDeque;
use std::str::FromStr;
use std::sync::Arc;

pub use error::Error;
use harper_collections::{HashMap, HashSet};
use harper_derive::{FromName, Is};
use parsing::{MAX_NESTING, parse_expr_str, parse_str};

use crate::expr::{Expr, ExprExt};
use crate::linting::{
    Chunk, ExprLinter, Lint, LintKind, Linter, MAX_SUGGESTION_TRANSFORMATION_DEPTH, Sentence,
    Suggestion,
};
use crate::parsers::Markdown;
use crate::spell::FstDictionary;
use crate::{CharStringExt, Document, Lrc, Token, TokenStringExt};

use self::ast::{Ast, AstExprNode, AstVariable};

/// The largest number of steps to match an expression once, with the expressions it refers to. Those
/// that refer twice to the one before them double it each time, and filters inside each other
/// multiply it by the tokens they match.
const MAX_EXPR_STEPS: usize = 1_000_000;

pub(crate) fn weir_expr_to_expr(weir_code: &str) -> Result<Box<dyn Expr>, Error> {
    let ast = parse_expr_str(weir_code, true)?;
    ast.to_expr(&HashMap::default())
}

#[derive(Debug, Is, FromName)]
enum ReplacementStrategy {
    MatchCase,
    Exact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, FromName)]
enum WeirScope {
    Chunk,
    Sentence,
}

/// Match whole preceding words without assuming Unicode lowercasing preserves
/// the number of source characters or that spaces have a fixed width.
fn immediately_preceded_by(source: &[char], at: usize, phrase: &str) -> bool {
    let mut cursor = at;
    let mut matched_word = false;
    for word in phrase.split_whitespace().rev() {
        matched_word = true;
        while cursor > 0 && source[cursor - 1].is_whitespace() {
            cursor -= 1;
        }
        let end = cursor;
        let expected = word.to_lowercase();
        let min_start = end.saturating_sub(expected.chars().count());
        let Some(start) = (min_start..end).find(|start| {
            (*start == 0 || !source[*start - 1].is_alphanumeric())
                && source[*start..end]
                    .iter()
                    .collect::<String>()
                    .to_lowercase()
                    == expected
        }) else {
            return false;
        };
        cursor = start;
    }
    matched_word && (cursor == 0 || !source[cursor - 1].is_alphanumeric())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub expected: String,
    pub got: String,
}

pub struct WeirLinter {
    expr: Lrc<Box<dyn Expr>>,
    description: String,
    message: String,
    strategy: ReplacementStrategy,
    replacements: Vec<String>,
    lint_kind: LintKind,
    scope: WeirScope,
    unless_before: Vec<String>,
    ast: Arc<Ast>,
}

struct ChunkWeirLinter(WeirLinter);

struct SentenceWeirLinter(WeirLinter);

impl WeirLinter {
    pub fn new(weir_code: &str) -> Result<WeirLinter, Error> {
        let ast = parse_str(weir_code, true)?;

        let main_expr_name = "main";
        let description_name = "description";
        let message_name = "message";
        let lint_kind_name = "kind";
        let replacement_name = "becomes";
        let replacement_strat_name = "strategy";
        let scope_name = "scope";

        let resolved = resolve_exprs(&ast)?;

        let expr = resolved
            .get(main_expr_name)
            .ok_or(Error::ExpectedVariableUndefined)?;

        let description = ast
            .get_variable_value(description_name)
            .ok_or(Error::ExpectedVariableUndefined)?
            .as_string()
            .ok_or(Error::ExpectedDifferentVariableType)?
            .to_owned();

        let message = ast
            .get_variable_value(message_name)
            .ok_or(Error::ExpectedVariableUndefined)?
            .as_string()
            .ok_or(Error::ExpectedDifferentVariableType)?
            .to_owned();

        let replacement_val = ast
            .get_variable_value(replacement_name)
            .ok_or(Error::ExpectedVariableUndefined)?;

        let replacements = match replacement_val {
            AstVariable::String(s) => vec![s.to_owned()],
            AstVariable::Array(arr) => {
                let mut out = Vec::with_capacity(arr.len());
                for item in arr.iter().map(|v| {
                    v.as_string()
                        .cloned()
                        .ok_or(Error::ExpectedDifferentVariableType)
                }) {
                    let item = item?;
                    out.push(item);
                }
                out
            }
        };

        let replacement_strat_var = ast.get_variable_value(replacement_strat_name);
        let replacement_strat = if let Some(replacement_strat) = replacement_strat_var {
            let str = replacement_strat
                .as_string()
                .ok_or(Error::ExpectedDifferentVariableType)?;
            ReplacementStrategy::from_str(str)
                .ok()
                .ok_or(Error::InvalidReplacementStrategy)?
        } else {
            ReplacementStrategy::MatchCase
        };

        let lint_kind_var = ast.get_variable_value(lint_kind_name);
        let lint_kind = if let Some(lint_kind) = lint_kind_var {
            let str = lint_kind
                .as_string()
                .ok_or(Error::ExpectedDifferentVariableType)?;
            LintKind::from_string_key(str).ok_or(Error::InvalidLintKind)?
        } else {
            LintKind::Miscellaneous
        };

        let scope_var = ast.get_variable_value(scope_name);
        let scope = if let Some(scope) = scope_var {
            let str = scope
                .as_string()
                .ok_or(Error::ExpectedDifferentVariableType)?;
            WeirScope::from_str(str).ok().ok_or(Error::InvalidScope)?
        } else {
            WeirScope::Chunk
        };
        let unless_before: Vec<String> = match ast.get_variable_value("unlessbefore") {
            None => Vec::new(),
            Some(AstVariable::String(phrase)) => vec![phrase.clone()],
            Some(AstVariable::Array(phrases)) => phrases
                .iter()
                .map(|phrase| {
                    phrase
                        .as_string()
                        .cloned()
                        .ok_or(Error::ExpectedDifferentVariableType)
                })
                .collect::<Result<_, _>>()?,
        }
        .into_iter()
        .filter(|phrase| !phrase.trim().is_empty())
        .collect();

        let linter = WeirLinter {
            strategy: replacement_strat,
            ast,
            expr: expr.clone(),
            lint_kind,
            scope,
            unless_before,
            description,
            message,
            replacements,
        };

        Ok(linter)
    }

    pub fn into_chunk_linter(self) -> Result<impl ExprLinter<Unit = Chunk>, Self> {
        if self.scope == WeirScope::Chunk {
            Ok(ChunkWeirLinter(self))
        } else {
            Err(self)
        }
    }

    /// A rule that reads outside its matched unit cannot use the unit cache.
    pub fn uses_external_context(&self) -> bool {
        !self.unless_before.is_empty()
    }

    pub fn into_sentence_linter(self) -> Result<impl ExprLinter<Unit = Sentence>, Self> {
        if self.scope == WeirScope::Sentence {
            Ok(SentenceWeirLinter(self))
        } else {
            Err(self)
        }
    }

    fn match_to_lint(&self, matched_tokens: &[Token], source: &[char]) -> Option<Lint> {
        let span = matched_tokens.span()?;
        if self
            .unless_before
            .iter()
            .any(|phrase| immediately_preceded_by(source, span.start, phrase))
        {
            return None;
        }
        let orig = span.get_content(source);

        let suggestions: Vec<Suggestion> = match self.strategy {
            ReplacementStrategy::MatchCase => self
                .replacements
                .iter()
                .map(|s| Suggestion::replace_phrase_with_match_case(s.chars().collect(), orig))
                .collect(),
            ReplacementStrategy::Exact => self
                .replacements
                .iter()
                .map(|r| Suggestion::ReplaceWith(r.chars().collect()))
                .collect(),
        };

        // A replacement identical to the matched text means the text is already correct.
        if suggestions
            .iter()
            .any(|s| matches!(s, Suggestion::ReplaceWith(chars) if chars == orig))
        {
            return None;
        }

        Some(Lint {
            span,
            lint_kind: self.lint_kind,
            suggestions,
            message: self.message.to_owned(),
            priority: 31,
        })
    }

    /// Counts the total number of tests defined.
    pub fn count_tests(&self) -> usize {
        self.ast.iter_tests().count()
    }

    /// Runs the tests defined in the source code, returning any failing results.
    pub fn run_tests(&mut self) -> Vec<TestResult> {
        fn apply_nth_suggestion(text: &str, lint: &Lint, n: usize) -> Option<String> {
            let suggestion = lint.suggestions.get(n)?;
            let mut text_chars: Vec<char> = text.chars().collect();
            suggestion.apply(lint.span, &mut text_chars);
            Some(text_chars.iter().collect())
        }

        fn transform_to_expected(
            text: &str,
            expected: &str,
            linter: &mut impl Linter,
        ) -> Option<String> {
            let mut queue: VecDeque<(String, usize)> = VecDeque::new();
            let mut seen: HashSet<String> = HashSet::default();

            queue.push_back((text.to_string(), 0));
            seen.insert(text.to_string());

            while let Some((current, depth)) = queue.pop_front() {
                if current == expected {
                    return Some(current);
                }

                if depth >= MAX_SUGGESTION_TRANSFORMATION_DEPTH {
                    continue;
                }

                let doc = Document::new_from_chars(
                    current.chars().collect::<Vec<_>>().into(),
                    &Markdown::default(),
                    &FstDictionary::curated(),
                );
                let lints = linter.lint(&doc);

                if let Some(lint) = lints.first() {
                    for i in 0..lint.suggestions.len() {
                        if let Some(next) = apply_nth_suggestion(&current, lint, i)
                            && seen.insert(next.clone())
                        {
                            queue.push_back((next, depth + 1));
                        }
                    }
                }
            }

            None
        }

        fn transform_nth_str(text: &str, linter: &mut impl Linter, n: usize) -> String {
            let mut text_chars: Vec<char> = text.chars().collect();
            let mut iter_count = 0;

            loop {
                let test = Document::new_from_chars(
                    text_chars.clone().into(),
                    &Markdown::default(),
                    &FstDictionary::curated(),
                );
                let lints = linter.lint(&test);

                if let Some(lint) = lints.first() {
                    if let Some(suggestion) = lint.suggestions.get(n) {
                        suggestion.apply(lint.span, &mut text_chars);
                    } else {
                        break;
                    }
                } else {
                    break;
                }

                iter_count += 1;
                if iter_count == MAX_SUGGESTION_TRANSFORMATION_DEPTH {
                    break;
                }
            }

            text_chars.iter().collect()
        }

        fn lint_count(text: &str, linter: &mut impl Linter) -> usize {
            let document = Document::new_from_chars(
                text.chars().collect::<Vec<_>>().into(),
                &Markdown::default(),
                &FstDictionary::curated(),
            );

            linter.lint(&document).len()
        }

        let mut results = Vec::new();
        let tests: Vec<(String, String)> = self
            .ast
            .iter_tests()
            .map(|(text, expected)| (text.to_string(), expected.to_string()))
            .collect();

        for (text, expected) in tests {
            let matched = transform_to_expected(&text, &expected, self);

            match matched {
                Some(result) => {
                    let remaining_lints = lint_count(&result, self);

                    if remaining_lints != 0 {
                        results.push(TestResult {
                            expected: expected.to_string(),
                            got: result,
                        });
                    }
                }
                None => results.push(TestResult {
                    expected: expected.to_string(),
                    got: transform_nth_str(&text, self, 0),
                }),
            }
        }

        results
    }
}

impl Linter for WeirLinter {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let source = document.get_source();
        let mut lints = Vec::new();
        let units: Box<dyn Iterator<Item = &[Token]> + '_> = match self.scope {
            WeirScope::Chunk => Box::new(document.iter_chunks()),
            WeirScope::Sentence => Box::new(document.iter_sentences()),
        };

        for unit in units {
            lints.extend(
                self.expr
                    .iter_matches(unit, source)
                    .filter_map(|match_span| {
                        self.match_to_lint(&unit[match_span.start..match_span.end], source)
                    }),
            );
        }

        lints
    }

    fn description(&self) -> &str {
        &self.description
    }
}

impl ExprLinter for ChunkWeirLinter {
    type Unit = Chunk;

    fn expr(&self) -> &dyn Expr {
        &self.0.expr
    }

    fn match_to_lint(&self, matched_tokens: &[Token], source: &[char]) -> Option<Lint> {
        self.0.match_to_lint(matched_tokens, source)
    }

    fn description(&self) -> &str {
        &self.0.description
    }
}

impl ExprLinter for SentenceWeirLinter {
    type Unit = Sentence;

    fn expr(&self) -> &dyn Expr {
        &self.0.expr
    }

    fn match_to_lint(&self, matched_tokens: &[Token], source: &[char]) -> Option<Lint> {
        self.0.match_to_lint(matched_tokens, source)
    }

    fn description(&self) -> &str {
        &self.0.description
    }
}

fn resolve_exprs(ast: &Ast) -> Result<HashMap<String, Lrc<Box<dyn Expr>>>, Error> {
    let mut resolved_exprs = HashMap::default();
    let mut extents = HashMap::default();

    for (name, val) in ast.iter_exprs() {
        // The parser limits each expression, but not those that refer to each other.
        let extent = val.extent(&extents);
        // Words are the innermost level, and the parser does not count them.
        if extent.depth > MAX_NESTING + 1 {
            return Err(Error::NestedTooDeeply);
        }
        if extent.steps > MAX_EXPR_STEPS {
            return Err(Error::TooLarge);
        }
        extents.insert(name.to_owned(), extent);

        let expr = match val {
            // Another name for the same expression, which it does not wrap: names of names could go
            // on until they exhaust the stack, and they are no levels.
            AstExprNode::ExprRef(target) => {
                let target = target.to_string();
                match resolved_exprs.get(&target) {
                    Some(expr) => Lrc::clone(expr),
                    None => return Err(Error::UnableToResolveExpr(target)),
                }
            }
            _ => Lrc::new(val.to_expr(&resolved_exprs)?),
        };
        resolved_exprs.insert(name.to_owned(), expr);
    }

    Ok(resolved_exprs)
}

#[cfg(test)]
pub mod tests {
    use crate::Document;
    use crate::linting::{Linter, Suggestion};
    use crate::property::{Random, check};
    use crate::weir::Error;

    use super::{TestResult, WeirLinter, immediately_preceded_by};

    #[test]
    fn preceding_phrases_handle_unicode_case_and_whitespace() {
        for (text, phrase, expected) in [
            ("\u{0130} foo", "\u{0130}", true),
            ("i\u{0307} foo", "\u{0130}", true),
            ("more  or less", "more or", true),
            ("(more or less", "more or", true),
            ("acquaintances—much less", "much", true),
            ("xmore  or less", "more or", false),
            ("much less", "much", true),
        ] {
            let source: Vec<char> = text.chars().collect();
            let last = text.split_whitespace().last().unwrap().chars().count();
            assert_eq!(
                immediately_preceded_by(&source, source.len() - last, phrase),
                expected,
                "{text}"
            );
        }
    }

    #[track_caller]
    pub fn assert_passes_all(linter: &mut WeirLinter) {
        assert_eq!(Vec::<TestResult>::new(), linter.run_tests());
    }

    /// A rule whose expression `main` is the last of `count`, each made from the one before it.
    fn chain_of_exprs(count: usize, next: impl Fn(&str) -> String) -> String {
        let mut source = "expr e0 word\n".to_string();
        for i in 1..count {
            source += &format!("expr e{i} {}\n", next(&format!("@e{}", i - 1)));
        }

        source
            + &format!("expr main @e{}\n", count - 1)
            + "let message \"m\"\nlet description \"d\"\nlet becomes \"term\"\n\
               test \"a word\" \"a term\"\n"
    }

    #[test]
    fn exprs_that_refer_to_each_other_have_a_limit() {
        // Without a limit, many exhaust the stack.
        let nested = |count| WeirLinter::new(&chain_of_exprs(count, |last| format!("[{last}, b]")));
        assert_passes_all(&mut nested(100).unwrap());
        for count in [102, 20_000] {
            assert_eq!(nested(count).err(), Some(Error::NestedTooDeeply), "{count}");
        }

        // Without a limit, matching takes twice the time for every line.
        let doubled =
            |count| WeirLinter::new(&chain_of_exprs(count, |last| format!("[{last}, {last}]")));
        assert_passes_all(&mut doubled(10).unwrap());
        for count in [30, 90] {
            assert_eq!(doubled(count).err(), Some(Error::TooLarge), "{count}");
        }
        let ahead =
            |count| WeirLinter::new(&chain_of_exprs(count, |last| format!("(~{last} ~{last})")));
        assert_eq!(ahead(30).err(), Some(Error::TooLarge));

        // An expression that only names another is not a level, and does not wrap it: this many
        // would exhaust the stack.
        let renamed = |count| WeirLinter::new(&chain_of_exprs(count, str::to_owned));
        assert_passes_all(&mut renamed(50_000).unwrap());
        assert_eq!(
            WeirLinter::new("expr main @missing").err(),
            Some(Error::UnableToResolveExpr("missing".to_owned()))
        );
    }

    #[test]
    fn filters_inside_each_other_have_a_limit() {
        // Each filter tries the one before it at up to 20 tokens. Without a limit, twenty of them
        // take billions of tries for a text of eleven words.
        let nested = |count| {
            let widths: Vec<_> = (1..=20).map(|n| format!("({})", "*".repeat(n))).collect();
            let filters = chain_of_exprs(count, |last| format!("<@prefix, {last}>"));
            WeirLinter::new(&format!("expr prefix [{}]\n{filters}", widths.join(", ")))
        };
        assert_passes_all(&mut nested(4).unwrap());
        for count in [5, 21] {
            assert_eq!(nested(count).err(), Some(Error::TooLarge), "{count}");
        }

        // One space can match as many tokens as such a list.
        let spaced = |count| {
            let filters = chain_of_exprs(count, |last| format!("<(* *), {last}>"));
            WeirLinter::new(&filters)
        };
        assert_passes_all(&mut spaced(4).unwrap());
        assert_eq!(spaced(6).err(), Some(Error::TooLarge));
    }

    #[test]
    fn simple_right_click_linter() {
        let source = r#"
            expr main <([right, middle, left] $click), ( )>
            let message "Hyphenate this mouse command"
            let description "Hyphenates right-click style mouse commands."
            let kind "Punctuation"
            let becomes "-"

            test "Right click the icon." "Right-click the icon."
            test "Please right click on the link." "Please right-click on the link."
            test "They right clicked the submit button." "They right-clicked the submit button."
            test "Right clicking the item highlights it." "Right-clicking the item highlights it."
            test "Right clicks are tracked in the log." "Right-clicks are tracked in the log."
            test "He RIGHT CLICKED the file." "He RIGHT-CLICKED the file."
            test "Left click the checkbox." "Left-click the checkbox."
            test "Middle click to open in a new tab." "Middle-click to open in a new tab."

            allows "This test contains the correct version of right-click and therefore shouldn't error."
            "#;

        let mut linter = WeirLinter::new(source).unwrap();
        assert_passes_all(&mut linter);
        assert_eq!(9, linter.count_tests());
    }

    #[test]
    fn g_suite() {
        let source = r#"
            expr main [(G [Suite, Suit]), (Google Apps for Work)]
            let message "Use the updated brand."
            let description "`G Suite` or `Google Apps for Work` is now called `Google Workspace`"
            let kind "Miscellaneous"
            let becomes "Google Workspace"
            let strategy "Exact"

            test "We migrated from G Suite last year." "We migrated from Google Workspace last year."
            test "This account is still labeled as Google Apps for Work." "This account is still labeled as Google Workspace."
            test "The pricing page mentions G Suit for legacy plans." "The pricing page mentions Google Workspace for legacy plans."
            test "New customers sign up for Google Workspace." "New customers sign up for Google Workspace."

            allows "This test contains the correct version of Google Workspace and therefore shouldn't error."
            "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_passes_all(&mut linter);
        assert_eq!(5, linter.count_tests());
    }

    #[test]
    fn array_prefers_longest_match_over_first_match() {
        for main in [
            "[(capitalized off of), (capitalized off)]",
            "[(capitalized off), (capitalized off of)]",
        ] {
            let source = format!(
                r#"
            expr main {main}
            let message "Use the replacement."
            let description "Regression test for overlapping Weir array options."
            let kind "Miscellaneous"
            let becomes "replacement"
            let strategy "Exact"

            test "capitalized off of" "replacement"
            "#
            );

            let mut linter = WeirLinter::new(&source).unwrap();
            assert_passes_all(&mut linter);
        }
    }

    #[test]
    fn g_suite_with_refs() {
        let source = r#"
            expr a (G [Suite, Suit])
            expr b (Google Apps For Work)
            expr incorrect [@a, @b]

            expr main @incorrect
            let message "Use the updated brand."
            let description "`G Suite` or `Google Apps for Work` is now called `Google Workspace`"
            let kind "Miscellaneous"
            let becomes "Google Workspace"
            let strategy "Exact"

            test "We migrated from G Suite last year." "We migrated from Google Workspace last year."
            test "This account is still labeled as Google Apps for Work." "This account is still labeled as Google Workspace."
            test "The pricing page mentions G Suit for legacy plans." "The pricing page mentions Google Workspace for legacy plans."
            test "New customers sign up for Google Workspace." "New customers sign up for Google Workspace."
            "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_passes_all(&mut linter);
        assert_eq!(4, linter.count_tests());
    }

    #[test]
    fn scope_defaults_to_chunk() {
        let source = r#"
            expr main one**two
            let message "Use three."
            let description "Test chunk-scoped Weir."
            let kind "Miscellaneous"
            let becomes "three"
            let strategy "Exact"

            allows "one, two."
        "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_passes_all(&mut linter);

        let linter = WeirLinter::new(source).unwrap();
        let linter = match linter.into_sentence_linter() {
            Ok(_) => panic!("default-scoped Weir rule should not convert to sentence linter"),
            Err(linter) => linter,
        };
        assert!(linter.into_chunk_linter().is_ok());
    }

    #[test]
    fn sentence_scope_can_match_across_chunks() {
        let source = r#"
            expr main one**two
            let message "Use three."
            let description "Test sentence-scoped Weir."
            let kind "Miscellaneous"
            let becomes "three"
            let strategy "Exact"
            let scope "Sentence"

            test "one, two." "three."
        "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_passes_all(&mut linter);

        assert!(
            WeirLinter::new(source)
                .unwrap()
                .into_sentence_linter()
                .is_ok()
        );
    }

    #[test]
    fn a_filtered_anchor_uses_the_declared_sentence_scope() {
        let source = r#"
            expr main <(foo bar), (^foo)>
            let message "Use baz."
            let description "Test filtered sentence anchors."
            let kind "WordChoice"
            let becomes "baz"
            let strategy "MatchCase"
            let scope "Sentence"

            test "foo bar." "baz bar."
            test "Earlier foo bar." "Earlier foo bar."
        "#;
        assert_passes_all(&mut WeirLinter::new(source).unwrap());
    }

    #[test]
    fn a_filter_uses_the_shorter_alternative_that_fits_its_span() {
        let source = r#"
            expr main <(foo bar), [bar, (bar baz)]>
            let message "Use qux."
            let description "Test bounded filter alternatives."
            let kind "WordChoice"
            let becomes "qux"
            let strategy "MatchCase"

            test "foo bar baz" "foo qux baz"
        "#;
        assert_passes_all(&mut WeirLinter::new(source).unwrap());
    }

    #[test]
    fn invalid_scope_errors() {
        let source = r#"
            expr main one
            let message ""
            let description ""
            let kind "Miscellaneous"
            let becomes ""
            let scope "Paragraph"
        "#;

        let res = WeirLinter::new(source);

        assert_eq!(res.err(), Some(Error::InvalidScope));
    }

    #[test]
    fn fails_on_unresolved_expr() {
        let source = r#"
            expr main @missing
            let message ""
            let description ""
            let kind "Miscellaneous"
            let becomes ""
            let strategy "Exact"
        "#;

        let res = WeirLinter::new(source);

        assert_eq!(
            res.err().unwrap(),
            Error::UnableToResolveExpr("missing".to_string())
        )
    }

    #[test]
    fn number_tokens() {
        let source = r#"
            expr main NUMBER
            let message ""
            let description "Match numeric tokens, not numeral words."
            let kind "Miscellaneous"
            let becomes "value"
            let strategy "Exact"

            test "0" "value"
            test "42" "value"
            test "123456" "value"
            test "3.14" "value"
            test "0.5" "value"
            test "1st" "value"
            test "2nd" "value"
            test "3rd" "value"
            test "4th" "value"
            test "There are 42 items." "There are value items."
            test "(42)" "(value)"
            test "12 34" "value value"

            allows ""
            allows " "
            allows "!"
            allows "number"
            allows "NUMBER"
            allows "one"
            allows "two"
            allows "first"
            allows "I have two apples."
        "#;

        let mut linter = WeirLinter::new(source).unwrap();
        assert_passes_all(&mut linter);
    }

    #[test]
    fn number_composes_with_other_expressions() {
        for (main, input, expected) in [
            ("NUMBER items", "42 items", "replacement"),
            ("[NUMBER, several] items", "42 items", "replacement"),
            ("[NUMBER, several] items", "several items", "replacement"),
            ("<(NUMBER items), NUMBER>", "42 items", "replacement items"),
            ("!NUMBER items", "several items", "replacement"),
            ("!NUMBER items", "42 items", "42 items"),
            ("@numeric items", "42 items", "replacement"),
            ("NUM apples", "I have two apples.", "I have replacement."),
            ("NUMBER apples", "I have two apples.", "I have two apples."),
            ("number", "NUMBER", "replacement"),
        ] {
            let source = format!(
                r#"
                expr numeric NUMBER
                expr main {main}
                let message ""
                let description "Test number expression composition."
                let kind "Miscellaneous"
                let becomes "replacement"
                let strategy "Exact"

                test "{input}" "{expected}"
                "#
            );

            let mut linter = WeirLinter::new(&source).unwrap();
            assert_passes_all(&mut linter);
        }
    }

    #[test]
    fn wildcard() {
        let source = r#"
            expr main <(NOUN * NOUN), (* NOUN), *>
            let message ""
            let description ""
            let kind "Miscellaneous"
            let becomes ""
            let strategy "Exact"

            test "I like trees and plants of all kinds" "I like trees  plants of all kinds"
            test "homework tempts teachers" "homework  teachers"
            "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_passes_all(&mut linter);
        assert_eq!(2, linter.count_tests());
    }

    #[test]
    fn dashes() {
        let source = r#"
            expr main --
            let message ""
            let description ""
            let kind "Miscellaneous"
            let becomes "-"
            let strategy "Exact"

            test "This--and--that" "This-and-that"

            allows "this-and-that"
            "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_passes_all(&mut linter);
        assert_eq!(2, linter.count_tests());
    }

    #[test]
    fn fails_on_ignore_test() {
        let source = r#"
            expr main test
            let message ""
            let description ""
            let kind "Miscellaneous"
            let becomes "-"
            let strategy "Exact"

            allows "test"
            "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_eq!(linter.run_tests().len(), 1)
    }

    #[test]
    fn errors_properly_with_missing_expr() {
        let source = "expr main";
        let res = WeirLinter::new(source);
        assert_eq!(res.err(), Some(Error::ExpectedVariableUndefined))
    }

    #[test]
    fn becomes_array_with_many_alternatives() {
        let source = r#"
 expr main (the fact)
 let message "Consider alternative phrasing"
 let description "Test that all 'becomes' alternatives can be reached"
 let kind "Miscellaneous"
 let becomes ["the allegation", "the idea", "the claim", "the story", "the rumor"]
 let strategy "Exact"

 test "There is truth to the fact that people like images." "There is truth to the allegation that people like images."
 test "There is truth to the fact that people like images." "There is truth to the idea that people like images."
 test "There is truth to the fact that people like images." "There is truth to the claim that people like images."
 test "There is truth to the fact that people like images." "There is truth to the story that people like images."
 test "There is truth to the fact that people like images." "There is truth to the rumor that people like images."

 allows "There is truth to the story that people like images."
 "#;

        let mut linter = WeirLinter::new(source).unwrap();
        assert_passes_all(&mut linter);
        assert_eq!(6, linter.count_tests());
    }

    fn lint_suggestions(linter: &mut WeirLinter, text: &str) -> Vec<Vec<String>> {
        let document = Document::new_markdown_default_curated(text);

        linter
            .lint(&document)
            .into_iter()
            .map(|lint| {
                lint.suggestions
                    .iter()
                    .map(|suggestion| match suggestion {
                        Suggestion::ReplaceWith(chars) => chars.iter().collect(),
                        other => panic!("unexpected suggestion: {other:?}"),
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn exact_case_only_rule_allows_correct_case() {
        let source = r#"
            expr main (west egg)
            let message "Capitalize the place name."
            let description "`West Egg` is a proper noun."
            let kind "Capitalization"
            let becomes "West Egg"
            let strategy "Exact"

            test "I drove to west egg today." "I drove to West Egg today."
            test "I drove to WEST EGG today." "I drove to West Egg today."
            test "West egg is across the bay." "West Egg is across the bay."
            test "From west egg to West Egg and back to west Egg." "From West Egg to West Egg and back to West Egg."

            allows "I drove to West Egg today."
            allows "West Egg is across the bay."
            "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_passes_all(&mut linter);
        assert_eq!(6, linter.count_tests());

        assert_eq!(
            lint_suggestions(&mut linter, "I drove to west egg today."),
            vec![vec!["West Egg".to_string()]]
        );
        assert!(lint_suggestions(&mut linter, "I drove to West Egg today.").is_empty());
    }

    #[test]
    fn exact_case_only_single_word_rule() {
        let source = r#"
            expr main ok
            let message "Write `OK` in capitals."
            let description "Normalizes the capitalization of `OK`."
            let kind "Capitalization"
            let becomes "OK"
            let strategy "Exact"

            test "That sounds ok to me." "That sounds OK to me."
            test "Ok, let's go." "OK, let's go."

            allows "That sounds OK to me."
            allows "OK, let's go."
            "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_passes_all(&mut linter);
        assert_eq!(4, linter.count_tests());
    }

    #[test]
    fn match_case_rule_skips_unchanged_text() {
        let source = r#"
            expr main [(per se), (per say)]
            let message "Use the Latin spelling."
            let description "Corrects `per say` to `per se`."
            let kind "Spelling"
            let becomes "per se"

            test "It isn't wrong, per say." "It isn't wrong, per se."
            test "Per say, it works." "Per se, it works."

            allows "It isn't wrong, per se."
            allows "Per se, it works."
            "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_passes_all(&mut linter);
        assert_eq!(4, linter.count_tests());
    }

    #[test]
    fn text_matching_one_of_several_replacements_is_allowed() {
        let source = r#"
            expr main [(west egg), (east egg)]
            let message "Capitalize the place name."
            let description "The Eggs are proper nouns."
            let kind "Capitalization"
            let becomes ["West Egg", "East Egg"]
            let strategy "Exact"

            test "We sailed past west egg." "We sailed past West Egg."
            test "We sailed past west egg." "We sailed past East Egg."

            allows "We sailed past West Egg."
            allows "We sailed past East Egg."
            "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_passes_all(&mut linter);

        assert_eq!(
            lint_suggestions(&mut linter, "We sailed past west egg."),
            vec![vec!["West Egg".to_string(), "East Egg".to_string()]]
        );
        assert!(lint_suggestions(&mut linter, "We sailed past West Egg.").is_empty());
    }

    #[test]
    fn rule_without_replacements_still_lints() {
        let source = r#"
            expr main (west egg)
            let message "Avoid mentioning this place."
            let description "Flags a phrase without offering a replacement."
            let kind "Miscellaneous"
            let becomes []
            "#;

        let mut linter = WeirLinter::new(source).unwrap();

        assert_eq!(
            lint_suggestions(&mut linter, "I drove to West Egg today."),
            vec![Vec::<String>::new()]
        );
    }

    #[test]
    fn does_not_panic() {
        check(Random::text, |text| {
            let _ = WeirLinter::new(text);
        });
    }

    #[test]
    fn negative_lookahead_succeeds_at_boundaries_where_bang_requires_tokens() {
        let with_tilde = r#"
            expr main foo~( bar)
            let message "Replace `foo`."
            let description "Matches `foo` when not followed by ` bar`, including at boundaries."
            let kind "Miscellaneous"
            let becomes "qux"
            let strategy "Exact"

            test "foo" "qux"
            test "foo." "qux."
            test "foo baz" "qux baz"

            allows "foo bar"
        "#;

        let mut linter = WeirLinter::new(with_tilde).unwrap();
        assert_passes_all(&mut linter);

        let with_bang = r#"
            expr main foo !bar
            let message "Replace `foo`."
            let description "Consuming negation requires a following token."
            let kind "Miscellaneous"
            let becomes "qux"
            let strategy "Exact"

            allows "foo"
            allows "foo."
            allows "foo bar"
            test "foo baz" "qux"
        "#;

        let mut bang_linter = WeirLinter::new(with_bang).unwrap();
        assert_passes_all(&mut bang_linter);
    }

    #[test]
    fn negative_lookahead_does_not_consume_tokens() {
        let source = r#"
            expr main foo~bar baz
            let message "Replace phrase."
            let description "Verifies `~` leaves the cursor at the same token."
            let kind "Miscellaneous"
            let becomes "qux"
            let strategy "Exact"

            test "foo baz" "qux"
        "#;

        let mut linter = WeirLinter::new(source).unwrap();
        assert_passes_all(&mut linter);
    }
}
