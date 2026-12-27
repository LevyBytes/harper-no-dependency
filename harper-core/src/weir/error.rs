use std::fmt;

#[derive(Debug, Eq, PartialEq)]
pub enum Error {
    UnsupportedToken(String),
    EndOfInput,
    UnmatchedBrace,
    NestedTooDeeply,
    TooLarge,
    ExpectedComma,
    UnexpectedToken(String),
    ExpectedVariableUndefined,
    InvalidLintKind,
    InvalidReplacementStrategy,
    InvalidScope,
    ExpectedDifferentVariableType,
    UnableToResolveExpr(String),
    Located {
        line: usize,
        column: usize,
        error: Box<Error>,
    },
}

impl Error {
    /// Attach the line and column of the character at `offset` in `source`.
    /// Errors that already carry a location are returned unchanged.
    pub fn located(self, offset: usize, source: &[char]) -> Self {
        if matches!(self, Self::Located { .. }) {
            return self;
        }

        let before = &source[..offset.min(source.len())];
        let line_start = before.iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);

        Self::Located {
            line: before.iter().filter(|c| **c == '\n').count() + 1,
            column: before.len() - line_start + 1,
            error: Box::new(self),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedToken(_) => {
                f.write_str("Encountered a token that is unsupported by the parser.")
            }
            Self::EndOfInput => {
                f.write_str("Reached the end of the input token stream prematurely.")
            }
            Self::UnmatchedBrace => f.write_str("Unmatched brace"),
            Self::NestedTooDeeply => f.write_str("Expressions are nested too deeply."),
            Self::TooLarge => {
                f.write_str("An expression is too large, with the expressions it refers to.")
            }
            Self::ExpectedComma => f.write_str("Expected a comma here."),
            Self::UnexpectedToken(token) => {
                write!(f, "Expected a valid keyword. Got: {token}")
            }
            Self::ExpectedVariableUndefined => f.write_str("Expected a value to be defined."),
            Self::InvalidLintKind => f.write_str("Invalid LintKind"),
            Self::InvalidReplacementStrategy => f.write_str("Invalid Replacement Strategy"),
            Self::InvalidScope => f.write_str("Invalid Scope"),
            Self::ExpectedDifferentVariableType => {
                f.write_str("Expected a variable type other than the one provided.")
            }
            Self::UnableToResolveExpr(name) => {
                write!(f, "Unable to resolve expression reference {name}")
            }
            Self::Located {
                line,
                column,
                error,
            } => write!(f, "Line {line}, column {column}: {error}"),
        }
    }
}

// The message of a located error already holds the inner one, so `source` reports nothing.
impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::Error;

    #[test]
    fn messages() {
        let cases = [
            (
                Error::UnsupportedToken("@".to_string()),
                "Encountered a token that is unsupported by the parser.",
            ),
            (
                Error::EndOfInput,
                "Reached the end of the input token stream prematurely.",
            ),
            (Error::UnmatchedBrace, "Unmatched brace"),
            (Error::NestedTooDeeply, "Expressions are nested too deeply."),
            (
                Error::TooLarge,
                "An expression is too large, with the expressions it refers to.",
            ),
            (Error::ExpectedComma, "Expected a comma here."),
            (
                Error::UnexpectedToken("lett".to_string()),
                "Expected a valid keyword. Got: lett",
            ),
            (
                Error::ExpectedVariableUndefined,
                "Expected a value to be defined.",
            ),
            (Error::InvalidLintKind, "Invalid LintKind"),
            (
                Error::InvalidReplacementStrategy,
                "Invalid Replacement Strategy",
            ),
            (Error::InvalidScope, "Invalid Scope"),
            (
                Error::ExpectedDifferentVariableType,
                "Expected a variable type other than the one provided.",
            ),
            (
                Error::UnableToResolveExpr("noun".to_string()),
                "Unable to resolve expression reference noun",
            ),
            (
                Error::Located {
                    line: 3,
                    column: 14,
                    error: Box::new(Error::ExpectedComma),
                },
                "Line 3, column 14: Expected a comma here.",
            ),
        ];

        for (error, message) in cases {
            assert_eq!(error.to_string(), message);
            assert!(error.source().is_none());
        }
    }
}
