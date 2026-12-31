use harper_brill::UPOS;
use harper_collections::{HashMap, IterExt};
use harper_derive::Is;

use crate::expr::{Expr, Filter, LongestMatchOf, SequenceExpr, UnlessStep};
use crate::patterns::{AnyPattern, DerivedFrom, Pattern, UPOSSet, WhitespacePattern, Word};
use crate::{CharString, CharStringExt, Lrc, Punctuation, Token};

use super::Error;

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Ast {
    pub stmts: Vec<AstStmtNode>,
}

impl Ast {
    /// Construct a new abstract syntax tree from individual statements.
    pub fn new(stmts: Vec<AstStmtNode>) -> Self {
        Self { stmts }
    }

    /// Get the value of a variable from the last time it was set.
    pub fn get_variable_value(&self, var_name: &str) -> Option<&'_ AstVariable> {
        for stmt in self.stmts.iter().rev() {
            if let AstStmtNode::DeclareVariable { name, value } = stmt
                && name == var_name
            {
                return Some(value);
            }
        }
        None
    }

    /// Get the value of an expression from the last time it was set.
    pub fn get_expr(&self, expr_name: &str) -> Option<&'_ AstExprNode> {
        for stmt in self.stmts.iter().rev() {
            if let AstStmtNode::SetExpr { name, value } = stmt
                && name == expr_name
            {
                return Some(value);
            }
        }
        None
    }

    /// Iterate through all unique variable values, from the last time they were set.
    pub fn iter_variable_values(&self) -> impl Iterator<Item = (&str, &AstVariable)> {
        self.stmts
            .iter()
            .rev()
            .filter_map(|n| match n {
                AstStmtNode::DeclareVariable { name, value } => Some((name.as_str(), value)),
                _ => None,
            })
            .unique_by(|(n, _)| *n)
    }

    /// Iterate through all the tests in the tree, starting with the one first declared in the
    /// tree.
    pub fn iter_tests(&self) -> impl Iterator<Item = (&str, &str)> {
        self.stmts.iter().filter_map(|stmt| match stmt {
            AstStmtNode::Test { expect, to_be } => Some((expect.as_str(), to_be.as_str())),
            AstStmtNode::Allows { value } => Some((value.as_str(), value.as_str())),
            _ => None,
        })
    }

    /// Iterate through all the expressions in the tree, starting with the one first declared in the
    /// tree.
    pub fn iter_exprs(&self) -> impl Iterator<Item = (&str, &AstExprNode)> {
        self.stmts.iter().filter_map(|stmt| {
            if let AstStmtNode::SetExpr { name, value } = stmt {
                Some((name.as_str(), value))
            } else {
                None
            }
        })
    }
}

/// A node that represents an expression that can be used to search through natural language.
#[derive(Debug, Clone, Is, Eq, PartialEq)]
pub enum AstExprNode {
    Whitespace,
    /// The first word-like token of the unit.
    AnchorStart,
    /// A progressive verb.
    Progressive,
    /// A noun whose dictionary metadata marks it as plural.
    PluralNoun,
    /// A noun whose dictionary metadata marks it as possessive.
    PossessiveNoun,
    /// A numeric token, matched using [`crate::TokenKind::is_number`] rather than a UPOS tag.
    Number,
    UPOSSet(Vec<UPOS>),
    Word(CharString),
    DerivativeOf(CharString),
    Punctuation(Punctuation),
    Not(Box<AstExprNode>),
    NotAhead(Box<AstExprNode>),
    Seq(Vec<AstExprNode>),
    Arr(Vec<AstExprNode>),
    Filter(Vec<AstExprNode>),
    ExprRef(CharString),
    Anything,
}

/// The most tokens of whitespace that one space in an expression matches. There is more than a space
/// and a line break in a row only where blank lines hold spaces.
const MAX_WHITESPACE: usize = 20;

/// A piece of whitespace with a limit, so that there is one for the work of an expression.
struct Whitespace;

impl Pattern for Whitespace {
    fn matches(&self, tokens: &[Token], source: &[char]) -> Option<usize> {
        let tokens = &tokens[..tokens.len().min(MAX_WHITESPACE)];
        WhitespacePattern.matches(tokens, source)
    }
}

/// How large an expression is, with the expressions it refers to.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Extent {
    /// The number of expressions inside each other, the outermost included.
    pub depth: usize,
    /// The largest number of steps to match it once. An expression counts each time it is referred
    /// to, and each time that a filter tries it.
    pub steps: usize,
    /// The largest number of tokens it matches.
    pub width: usize,
}

impl Extent {
    /// The same expression with one more inside it, which is matched up to `times` times.
    fn with(self, inner: Extent, times: usize) -> Self {
        Self {
            depth: self.depth.max(inner.depth + 1),
            steps: (self.steps).saturating_add(inner.steps.saturating_mul(times)),
            ..self
        }
    }
}

impl AstExprNode {
    /// Requires the extents of all expressions currently in the context.
    pub fn extent(&self, ctx_extents: &HashMap<String, Extent>) -> Extent {
        // One that matches a single token, as most do that hold no other expression.
        let mut all = Extent {
            depth: 1,
            steps: 1,
            width: 1,
        };

        match self {
            AstExprNode::Whitespace => all.width = MAX_WHITESPACE,
            AstExprNode::AnchorStart => all.width = 0,
            // It matches any token at which the inner one does not match.
            AstExprNode::Not(child) => all = all.with(child.extent(ctx_extents), 1),
            // It only looks at what comes next.
            AstExprNode::NotAhead(child) => {
                all = all.with(child.extent(ctx_extents), 1);
                all.width = 0;
            }
            AstExprNode::Seq(children) => {
                all.width = 0;
                for child in children {
                    let child = child.extent(ctx_extents);
                    all = all.with(child, 1);
                    all.width = all.width.saturating_add(child.width);
                }
            }
            AstExprNode::Arr(children) => {
                all.width = 0;
                for child in children {
                    let child = child.extent(ctx_extents);
                    all = all.with(child, 1);
                    all.width = all.width.max(child.width);
                }
            }
            AstExprNode::Filter(children) => {
                // Each one but the first is tried at every token that the one before it matched.
                let mut matched = None;
                for child in children {
                    let child = child.extent(ctx_extents);
                    all = all.with(child, matched.unwrap_or(1));
                    matched = Some(matched.map_or(child.width, |width| child.width.min(width)));
                }
                all.width = matched.unwrap_or(0);
            }
            AstExprNode::ExprRef(name) => {
                if let Some(extent) = ctx_extents.get(&name.to_string()) {
                    return *extent;
                }
            }
            _ => {}
        }

        all
    }

    /// Create an actual expression that fulfills the pattern matching contract defined by this tree.
    ///
    /// Requires a map of all expressions currently in the context.
    pub fn to_expr(
        &self,
        ctx_exprs: &HashMap<String, Lrc<Box<dyn Expr>>>,
    ) -> Result<Box<dyn Expr>, Error> {
        match self {
            AstExprNode::AnchorStart => Ok(Box::new(crate::expr::AnchorStart)),
            AstExprNode::Anything => Ok(Box::new(AnyPattern)),
            AstExprNode::Progressive => Ok(Box::new(|tok: &Token, _: &[char]| {
                tok.kind.is_verb_progressive_form()
            })),
            AstExprNode::PluralNoun => Ok(Box::new(|tok: &Token, _: &[char]| {
                tok.kind.is_plural_noun()
            })),
            AstExprNode::PossessiveNoun => Ok(Box::new(|tok: &Token, _: &[char]| {
                tok.kind.is_possessive_noun()
            })),
            AstExprNode::Number => Ok(Box::new(|tok: &Token, _: &[char]| tok.kind.is_number())),
            AstExprNode::UPOSSet(upos) => Ok(Box::new(UPOSSet::new(upos))),
            AstExprNode::Whitespace => Ok(Box::new(Whitespace)),
            AstExprNode::Word(word) => Ok(Box::new(Word::from_chars(word))),
            AstExprNode::DerivativeOf(word) => Ok(Box::new(DerivedFrom::new_from_chars(word))),
            AstExprNode::Not(ast_node) => Ok(Box::new(UnlessStep::new(
                ast_node.to_expr(ctx_exprs)?,
                |_tok: &Token, _: &[char]| true,
            )) as Box<dyn Expr>),
            AstExprNode::Seq(children) => {
                let mut expr = SequenceExpr::default();

                for node in children {
                    expr = expr.then_boxed(node.to_expr(ctx_exprs)?);
                }

                Ok(Box::new(expr))
            }
            AstExprNode::Arr(children) => {
                let mut expr = LongestMatchOf::default();

                for node in children {
                    expr.add_boxed(node.to_expr(ctx_exprs)?);
                }

                Ok(Box::new(expr))
            }
            AstExprNode::Filter(children) => {
                let steps: Vec<Box<dyn Expr>> = children
                    .iter()
                    .map(|n| n.to_expr(ctx_exprs))
                    .collect::<Result<_, _>>()?;

                Ok(Box::new(Filter::new(steps)))
            }
            AstExprNode::Punctuation(punct) => {
                let punct = *punct;

                Ok(Box::new(move |tok: &Token, _: &[char]| {
                    tok.kind.as_punctuation().is_some_and(|p| *p == punct)
                }))
            }
            AstExprNode::ExprRef(name) => ctx_exprs
                .get(&name.to_string())
                .map(|e| Box::new(e.clone()) as Box<dyn Expr>)
                .ok_or_else(|| Error::UnableToResolveExpr(name.to_string())),
            AstExprNode::NotAhead(ast_node) => {
                Ok(Box::new(NegativeLookahead(ast_node.to_expr(ctx_exprs)?)) as Box<dyn Expr>)
            }
        }
    }
}

/// A variable defined by the `let` keyword.
#[derive(Debug, Clone, Is, Eq, PartialEq)]
pub enum AstVariable {
    String(String),
    Array(Vec<AstVariable>),
}

impl AstVariable {
    pub fn create_string(val: impl ToString) -> Self {
        Self::String(val.to_string())
    }
}

/// An AST node that represents a top-level statement.
#[derive(Debug, Clone, Is, Eq, PartialEq)]
pub enum AstStmtNode {
    DeclareVariable { name: String, value: AstVariable },
    SetExpr { name: String, value: AstExprNode },
    Comment(String),
    Test { expect: String, to_be: String },
    Allows { value: String },
}

impl AstStmtNode {
    pub fn create_declare_variable(name: impl ToString, value: AstVariable) -> Self {
        Self::DeclareVariable {
            name: name.to_string(),
            value,
        }
    }

    pub fn create_set_expr(name: impl ToString, value: AstExprNode) -> Self {
        Self::SetExpr {
            name: name.to_string(),
            value,
        }
    }

    pub fn create_test(expect: impl ToString, to_be: impl ToString) -> Self {
        Self::Test {
            expect: expect.to_string(),
            to_be: to_be.to_string(),
        }
    }

    pub fn create_allow_test(value: impl ToString) -> Self {
        Self::Allows {
            value: value.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_WHITESPACE, Whitespace};
    use crate::patterns::Pattern;
    use crate::{Span, Token, TokenKind};

    #[test]
    fn a_space_matches_a_limited_number_of_tokens() {
        let spaces = vec![Token::new(Span::empty(0), TokenKind::Space(1)); 2 * MAX_WHITESPACE];
        for (count, matched) in [(1, 1), (5, 5), (spaces.len(), MAX_WHITESPACE)] {
            assert_eq!(Whitespace.matches(&spaces[..count], &[]), Some(matched));
        }
        assert_eq!(Whitespace.matches(&[], &[]), None);
    }
}

struct NegativeLookahead(Box<dyn Expr>);

impl Expr for NegativeLookahead {
    fn run(&self, cursor: usize, tokens: &[Token], source: &[char]) -> Option<crate::Span<Token>> {
        match self.0.run(cursor, tokens, source) {
            Some(_) => None,
            None => Some(crate::Span::new(cursor, cursor)),
        }
    }
}
