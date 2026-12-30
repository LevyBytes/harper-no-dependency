use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::Path;

use harper_args::{Value, text};

pub mod single_input;
use single_input::{FileInput, SingleInput};

pub mod multi_input;
use multi_input::MultiInput;

/// The general trait implemented by all input types.
pub(crate) trait InputTrait {
    /// Gets a human-readable identifier for the input. For example, this can be a filename, or
    /// simply the string `"<input>"`.
    fn get_identifier(&self) -> Cow<'_, str>;
}

/// Represents an input/source passed via the command line. For example, this can be a file,
/// a directory, or text passed via the command line directly.
#[derive(Clone)]
pub(crate) enum AnyInput {
    /// An input of a single source. For instance, a specific file, or input from standard input.
    Single(SingleInput),
    /// An input of multiple sources. For instance, a path to a directory.
    Multi(MultiInput),
}
impl AnyInput {
    pub(crate) fn as_single(&self) -> Option<&SingleInput> {
        match self {
            Self::Single(input) => Some(input),
            Self::Multi(_) => None,
        }
    }

    pub(crate) fn as_multi(&self) -> Option<&MultiInput> {
        match self {
            Self::Multi(input) => Some(input),
            Self::Single(_) => None,
        }
    }
}
impl InputTrait for AnyInput {
    fn get_identifier(&self) -> Cow<'_, str> {
        match self {
            Self::Single(input) => input.get_identifier(),
            Self::Multi(input) => input.get_identifier(),
        }
    }
}
impl From<SingleInput> for AnyInput {
    fn from(input: SingleInput) -> Self {
        Self::Single(input)
    }
}

impl Value for AnyInput {
    /// Converts the given text into an input by trying to detect its type.
    fn read(value: &OsStr) -> Result<Self, String> {
        let value = text(value)?;
        Ok(match MultiInput::try_parse_string(value) {
            Ok(input) => Self::Multi(input),
            Err(_) => {
                let input = SingleInput::parse_string(value);
                if matches!(input, SingleInput::Text(_)) && looks_like_file(value) {
                    Self::Single(FileInput::from_path_unchecked(Path::new(value)).into())
                } else {
                    Self::Single(input)
                }
            }
        })
    }
}

/// A bare word can be text or a missing file. Keep that ambiguity as text, but do not
/// silently lint a path with a recognizable file suffix or an explicit path prefix.
fn looks_like_file(value: &str) -> bool {
    let path = Path::new(value);
    if path.is_absolute()
        || value.starts_with("./")
        || value.starts_with("../")
        || value.starts_with(".\\")
        || value.starts_with("..\\")
        || (cfg!(windows) && value.starts_with('\\'))
    {
        return true;
    }
    if value.chars().any(char::is_whitespace) {
        return false;
    }
    let extension = path.extension().and_then(OsStr::to_str);
    matches!(
        extension,
        Some(
            "md" | "markdown"
                | "txt"
                | "html"
                | "htm"
                | "qmd"
                | "rmd"
                | "Rmd"
                | "rs"
                | "py"
                | "tex"
                | "typ"
                | "adoc"
                | "org"
                | "ink"
        )
    )
}

/// For a command that only accepts one source, such as a file, and not a directory.
impl Value for SingleInput {
    fn read(value: &OsStr) -> Result<Self, String> {
        text(value).map(Self::parse_string)
    }
}
