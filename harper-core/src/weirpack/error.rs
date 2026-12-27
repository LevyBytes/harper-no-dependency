use std::fmt;

use super::archive::ArchiveError;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Archive(ArchiveError),
    Json(harper_json::Error),
    Weir(crate::weir::Error),
    MissingManifest(&'static str),
    MissingManifestField(&'static str),
    InvalidManifestFieldType(&'static str),
    DuplicateManifest(&'static str),
    InvalidRuleFileName(String),
    InvalidDictionaryFormat,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "IO error: {error}"),
            Self::Archive(error) => write!(f, "Archive error: {error}"),
            Self::Json(error) => write!(f, "JSON error: {error}"),
            Self::Weir(error) => write!(f, "Weir error: {error}"),
            Self::MissingManifest(name) => write!(f, "Missing manifest file '{name}'."),
            Self::MissingManifestField(name) => write!(f, "Manifest field '{name}' is missing."),
            Self::InvalidManifestFieldType(name) => {
                write!(f, "Manifest field '{name}' must be a string.")
            }
            Self::DuplicateManifest(name) => write!(f, "Duplicate manifest file '{name}'."),
            Self::InvalidRuleFileName(name) => write!(f, "Invalid rule filename '{name}'."),
            Self::InvalidDictionaryFormat => f.write_str("The Rune dictionary is not valid."),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Archive(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::Weir(error) => Some(error),
            Self::MissingManifest(_)
            | Self::MissingManifestField(_)
            | Self::InvalidManifestFieldType(_)
            | Self::DuplicateManifest(_)
            | Self::InvalidRuleFileName(_)
            | Self::InvalidDictionaryFormat => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<ArchiveError> for Error {
    fn from(error: ArchiveError) -> Self {
        Self::Archive(error)
    }
}

impl From<harper_json::Error> for Error {
    fn from(error: harper_json::Error) -> Self {
        Self::Json(error)
    }
}

impl From<crate::weir::Error> for Error {
    fn from(error: crate::weir::Error) -> Self {
        Self::Weir(error)
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::{ArchiveError, Error};

    #[test]
    fn messages_of_wrapped_errors() {
        let cases = [
            (
                Error::from(std::io::Error::other("disk full")),
                "IO error: disk full",
                "disk full",
            ),
            (
                Error::from(ArchiveError::NotAnArchive),
                "Archive error: the data is not a ZIP archive",
                "the data is not a ZIP archive",
            ),
            (
                Error::from(harper_json::Error::at("expected a value", 2, 5)),
                "JSON error: expected a value at line 2 column 5",
                "expected a value at line 2 column 5",
            ),
            (
                Error::from(crate::weir::Error::InvalidScope),
                "Weir error: Invalid Scope",
                "Invalid Scope",
            ),
        ];

        for (error, message, source) in cases {
            assert_eq!(error.to_string(), message);
            assert_eq!(error.source().unwrap().to_string(), source);
        }
    }

    #[test]
    fn messages_of_other_errors() {
        let cases = [
            (
                Error::MissingManifest("manifest.json"),
                "Missing manifest file 'manifest.json'.",
            ),
            (
                Error::MissingManifestField("author"),
                "Manifest field 'author' is missing.",
            ),
            (
                Error::InvalidManifestFieldType("author"),
                "Manifest field 'author' must be a string.",
            ),
            (
                Error::DuplicateManifest("manifest.json"),
                "Duplicate manifest file 'manifest.json'.",
            ),
            (
                Error::InvalidRuleFileName("a/b.weir".to_string()),
                "Invalid rule filename 'a/b.weir'.",
            ),
            (
                Error::InvalidDictionaryFormat,
                "The Rune dictionary is not valid.",
            ),
        ];

        for (error, message) in cases {
            assert_eq!(error.to_string(), message);
            assert!(error.source().is_none());
        }
    }
}
