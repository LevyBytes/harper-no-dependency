//! The error type of Harper's programs. It holds any other error or a message, and what the program
//! was doing when the error came up.
//!
//! ```
//! use harper_error::{Context, Result, bail};
//!
//! fn read_number(text: &str) -> Result<u8> {
//!     let number = text
//!         .parse()
//!         .with_context(|| format!("Unable to read {text:?}"))?;
//!     if number == 0 {
//!         bail!("{number} is not allowed");
//!     }
//!     Ok(number)
//! }
//!
//! assert_eq!(read_number("7").unwrap(), 7);
//! assert_eq!(read_number("0").unwrap_err().to_string(), "0 is not allowed");
//!
//! let error = read_number("x").unwrap_err();
//! assert_eq!(error.to_string(), "Unable to read \"x\"");
//! assert_eq!(
//!     format!("{error:#}"),
//!     "Unable to read \"x\": invalid digit found in string"
//! );
//! ```

use std::error::Error as StdError;
use std::fmt::{self, Display};

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Any error, or a message. Displayed it is the outermost message only, and with `{:#}` the errors
/// that caused it follow. The debug format, which a program shows when its `main` returns the error,
/// has them on lines of their own.
///
/// It is not an [`std::error::Error`] itself, since then it could not be made from all of them.
pub struct Error(Box<dyn StdError + Send + Sync>);

impl Error {
    pub fn msg(message: impl Display) -> Self {
        Self(Box::new(Message {
            message: message.to_string(),
            cause: None,
        }))
    }

    /// The errors that led to this one, the last cause at the end.
    fn causes(&self) -> impl Iterator<Item = &(dyn StdError + 'static)> {
        std::iter::successors(self.0.source(), |&cause| cause.source())
    }
}

impl<E: StdError + Send + Sync + 'static> From<E> for Error {
    fn from(error: E) -> Self {
        Self(Box::new(error))
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)?;

        if f.alternate() {
            for cause in self.causes() {
                write!(f, ": {cause}")?;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)?;

        let several = self.causes().nth(1).is_some();
        for (number, cause) in self.causes().enumerate() {
            if number == 0 {
                write!(f, "\n\nCaused by:")?;
            }
            // A cause of several lines stays indented.
            let cause = cause.to_string();
            if several {
                write!(f, "\n{number:>5}: {}", cause.replace('\n', "\n       "))?;
            } else {
                write!(f, "\n    {}", cause.replace('\n', "\n    "))?;
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
struct Message {
    message: String,
    cause: Option<Box<dyn StdError + Send + Sync>>,
}

impl Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl StdError for Message {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.cause.as_ref().map(|cause| &**cause as _)
    }
}

/// Says what the program was doing when an error came up.
pub trait Context<T> {
    fn context(self, message: impl Display) -> Result<T>;

    /// For a message that takes work to make.
    fn with_context<C: Display>(self, message: impl FnOnce() -> C) -> Result<T>;
}

impl<T, E: Into<Error>> Context<T> for Result<T, E> {
    fn context(self, message: impl Display) -> Result<T> {
        self.with_context(|| message)
    }

    fn with_context<C: Display>(self, message: impl FnOnce() -> C) -> Result<T> {
        self.map_err(|error| {
            Error(Box::new(Message {
                message: message().to_string(),
                cause: Some(error.into().0),
            }))
        })
    }
}

/// Make an [`Error`] from a message, which is written as for [`format!`].
#[macro_export]
macro_rules! message {
    ($($message:tt)+) => {
        $crate::Error::msg(::std::format_args!($($message)+))
    };
}

/// Return an [`Error`] with a message, which is written as for [`format!`].
#[macro_export]
macro_rules! bail {
    ($($message:tt)+) => {
        return ::std::result::Result::Err($crate::message!($($message)+))
    };
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{Context, Error, Result};

    fn failure() -> Result<(), io::Error> {
        Err(io::Error::other("the disk\nis full"))
    }

    #[test]
    fn a_message_has_no_cause() {
        let value = 5;
        let error = message!("{value} and {}", "6");

        for text in [
            format!("{error}"),
            format!("{error:#}"),
            format!("{error:?}"),
        ] {
            assert_eq!(text, "5 and 6");
        }
    }

    #[test]
    fn an_error_can_be_any_error() {
        let read = || -> Result<()> { Ok(failure()?) };
        let error = read().unwrap_err();

        assert_eq!(error.to_string(), "the disk\nis full");
        assert_eq!(format!("{error:?}"), "the disk\nis full");
    }

    #[test]
    fn context_goes_before_its_cause() {
        let error = failure().context("Unable to save").unwrap_err();

        assert_eq!(error.to_string(), "Unable to save");
        assert_eq!(format!("{error:#}"), "Unable to save: the disk\nis full");
        assert_eq!(
            format!("{error:?}"),
            "Unable to save\n\nCaused by:\n    the disk\n    is full"
        );

        let error = Err::<(), Error>(error)
            .with_context(|| format!("Unable to {}", "stop"))
            .unwrap_err();

        assert_eq!(error.to_string(), "Unable to stop");
        assert_eq!(
            format!("{error:#}"),
            "Unable to stop: Unable to save: the disk\nis full"
        );
        assert_eq!(
            format!("{error:?}"),
            "Unable to stop\n\nCaused by:\n    0: Unable to save\n    1: the disk\n       is full"
        );
    }

    #[test]
    fn context_leaves_a_value_alone() {
        let made = Ok::<_, io::Error>(1).with_context(|| -> String { unreachable!() });
        assert_eq!(made.unwrap(), 1);
    }

    #[test]
    fn bail_returns() {
        fn bail(name: &str) -> Result<()> {
            bail!("no {name}");
        }
        assert_eq!(bail("way").unwrap_err().to_string(), "no way");
    }

    #[test]
    fn errors_go_between_threads() {
        fn check<T: Send + Sync + 'static>() {}
        check::<Error>();
    }
}
