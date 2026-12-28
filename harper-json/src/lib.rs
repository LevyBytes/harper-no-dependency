//! JSON (RFC 8259) reading and writing, without a dependency from outside Harper.
//!
//! A type is written with [`Serialize`] and read with [`Deserialize`], and both can be derived:
//!
//! ```
//! use harper_json::{Deserialize, Serialize};
//!
//! #[derive(Debug, Deserialize, PartialEq, Serialize)]
//! #[json(rename_all = "camelCase")]
//! struct Page {
//!     line_count: usize,
//!     #[json(default)]
//!     words: Vec<String>,
//!     title: Option<String>,
//! }
//!
//! let page: Page = harper_json::from_str(r#"{"lineCount": 3, "words": ["a", "b"]}"#).unwrap();
//! assert_eq!(page.line_count, 3);
//! assert_eq!(page.title, None);
//! assert_eq!(
//!     harper_json::to_string(&page),
//!     r#"{"lineCount":3,"words":["a","b"],"title":null}"#
//! );
//! ```
//!
//! A struct is an object, and one with a single unnamed field is only that field. The members that
//! a struct does not know are ignored, and `None` stands for null and for a member that is not
//! there. A variant of an enum is its name, or an object of its name and its content:
//! `"Dot"`, `{"Circle": 1.5}` or `{"Box": {"width": 1}}`. This can be changed with `#[json(..)]`:
//!
//! - On a struct or an enum, `rename_all = "camelCase"` or `"snake_case"` changes the names of all
//!   fields of the struct, or of all variants of the enum.
//! - On a field or a variant, `rename = "type"` gives it another name.
//! - On a field, `default` reads a missing member as the default value, and `skip` leaves the field
//!   out and reads it as the default value.
//! - On a field or a struct, `skip_none` leaves out members that are `None`.
//! - On an enum, `tag = "kind"` writes the name of the variant as the member `kind` of its content,
//!   `tag = "kind", content = "value"` writes the name and the content as two members, and
//!   `untagged` writes only the content.
//!
//! Strings without escapes are borrowed from the input when the type borrows, nesting stops at 128
//! levels, and floats are written with the shortest digits that read back as the same value.

// The derives name this crate, also in its own tests.
extern crate self as harper_json;

mod error;
mod macros;
mod read;
mod types;
mod value;
mod write;

use std::io;

pub use error::{Error, Result};
pub use harper_derive::{Deserialize, Serialize};
pub use read::{Deserialize, DeserializeOwned, Kind, Reader};
pub use types::Key;
pub use value::{Map, Number, Value, ValueIndex};
pub use write::{ObjectWriter, Serialize, Writer};

/// Reads a value from JSON bytes.
pub fn from_slice<'de, T: Deserialize<'de>>(bytes: &'de [u8]) -> Result<T> {
    let mut reader = Reader::from_slice(bytes);
    let value = T::deserialize(&mut reader).map_err(|error| reader.locate(error))?;
    reader.end()?;
    Ok(value)
}

/// Reads a value from JSON text.
pub fn from_str<'de, T: Deserialize<'de>>(text: &'de str) -> Result<T> {
    from_slice(text.as_bytes())
}

/// Reads a value from JSON read to the end of a reader.
pub fn from_reader<R: io::Read, T: DeserializeOwned>(mut reader: R) -> Result<T> {
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| Error::io(&error))?;
    from_slice(&bytes)
}

/// Reads a typed value out of a [`Value`].
pub fn from_value<T: DeserializeOwned>(value: Value) -> Result<T> {
    T::deserialize(&mut Reader::from_value(value))
}

/// Turns a value into a [`Value`].
pub fn to_value<T: Serialize + ?Sized>(value: &T) -> Value {
    let mut writer = Writer::tree();
    value.serialize(&mut writer);
    writer.into_value()
}

/// Writes compact JSON.
pub fn to_string<T: Serialize + ?Sized>(value: &T) -> String {
    let mut writer = Writer::compact();
    value.serialize(&mut writer);
    writer.into_text()
}

/// Writes JSON indented by two spaces.
pub fn to_string_pretty<T: Serialize + ?Sized>(value: &T) -> String {
    let mut writer = Writer::pretty();
    value.serialize(&mut writer);
    writer.into_text()
}

#[cfg(test)]
mod tests;
