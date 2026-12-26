use std::fmt;

use super::matcher;

use harper_json::Error as SerdeJsonError;

#[derive(Debug, Clone)]
pub enum Error {
    MalformedItemCount,
    MultiCharacterFlag,
    ExpectedBoolean,
    ExpectedUnsignedInteger,
    UnexpectedEndOfLine,
    MalformedJSON {
        message: String,
        line: usize,
        column: usize,
    },
    Matcher(matcher::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedItemCount => {
                f.write_str("The provided file's item count was malformed.")
            }
            Self::MultiCharacterFlag => {
                f.write_str("Expected affix flag to be exactly one character.")
            }
            Self::ExpectedBoolean => f.write_str("Expected affix option to be a boolean."),
            Self::ExpectedUnsignedInteger => {
                f.write_str("Expected affix option to be an unsigned integer.")
            }
            Self::UnexpectedEndOfLine => {
                f.write_str("Could not parse because we encountered the end of the line.")
            }
            Self::MalformedJSON {
                message,
                line,
                column,
            } => write!(
                f,
                "Received malformed JSON at line {line}, column {column}: {message}"
            ),
            Self::Matcher(error) => write!(f, "An error occurred with a condition: {error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Matcher(error) => Some(error),
            Self::MalformedItemCount
            | Self::MultiCharacterFlag
            | Self::ExpectedBoolean
            | Self::ExpectedUnsignedInteger
            | Self::UnexpectedEndOfLine
            | Self::MalformedJSON { .. } => None,
        }
    }
}

impl From<matcher::Error> for Error {
    fn from(error: matcher::Error) -> Self {
        Self::Matcher(error)
    }
}

impl From<SerdeJsonError> for Error {
    fn from(e: SerdeJsonError) -> Self {
        Error::MalformedJSON {
            message: e.to_string(),
            line: e.line(),
            column: e.column(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::{Error, matcher};

    #[test]
    fn messages() {
        let cases = [
            (
                Error::MalformedItemCount,
                "The provided file's item count was malformed.",
            ),
            (
                Error::MultiCharacterFlag,
                "Expected affix flag to be exactly one character.",
            ),
            (
                Error::ExpectedBoolean,
                "Expected affix option to be a boolean.",
            ),
            (
                Error::ExpectedUnsignedInteger,
                "Expected affix option to be an unsigned integer.",
            ),
            (
                Error::UnexpectedEndOfLine,
                "Could not parse because we encountered the end of the line.",
            ),
            (
                Error::from(harper_json::Error::at("expected a value", 2, 5)),
                "Received malformed JSON at line 2, column 5: expected a value at line 2 column 5",
            ),
        ];

        for (error, message) in cases {
            assert_eq!(error.to_string(), message);
            assert!(error.source().is_none());
        }
    }

    #[test]
    fn condition_error() {
        let error = Error::from(matcher::Matcher::parse("ab[c").unwrap_err());

        assert_eq!(
            error.to_string(),
            "An error occurred with a condition: Unmatched bracket at index: 2"
        );
        assert_eq!(
            error.source().unwrap().to_string(),
            "Unmatched bracket at index: 2"
        );
    }
}
