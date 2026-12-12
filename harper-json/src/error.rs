use std::fmt;

/// An error from reading or writing JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    message: String,
    /// The line and column (both counting from 1) where reading failed, when known.
    position: Option<(usize, usize)>,
    io: bool,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            position: None,
            io: false,
        }
    }

    pub fn at(message: impl Into<String>, line: usize, column: usize) -> Self {
        Self {
            message: message.into(),
            position: Some((line, column)),
            io: false,
        }
    }

    pub fn io(error: &std::io::Error) -> Self {
        Self {
            message: error.to_string(),
            position: None,
            io: true,
        }
    }

    /// Adds a position to an error that has none.
    pub fn with_position(mut self, line: usize, column: usize) -> Self {
        if self.position.is_none() {
            self.position = Some((line, column));
        }
        self
    }

    /// The line the error happened on, counting from 1, or 0 when unknown.
    pub fn line(&self) -> usize {
        self.position.map_or(0, |(line, _)| line)
    }

    /// The column the error happened at, counting from 1, or 0 when unknown.
    pub fn column(&self) -> usize {
        self.position.map_or(0, |(_, column)| column)
    }

    pub fn is_io(&self) -> bool {
        self.io
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.position {
            Some((line, column)) => {
                write!(f, "{} at line {line} column {column}", self.message)
            }
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for Error {}

impl serde::de::Error for Error {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Self::new(message.to_string())
    }
}

impl serde::ser::Error for Error {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Self::new(message.to_string())
    }
}

impl From<Error> for std::io::Error {
    fn from(error: Error) -> Self {
        let kind = if error.io {
            std::io::ErrorKind::Other
        } else {
            std::io::ErrorKind::InvalidData
        };
        std::io::Error::new(kind, error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
