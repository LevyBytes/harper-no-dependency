//! JSON (RFC 8259) reading and writing for any type that implements serde's traits, written for
//! Harper with serde as its only dependency.
//!
//! Strings without escapes are borrowed from the input, object keys may stand for numbers or
//! booleans, nesting stops at 128 levels, and floats are written with the shortest digits that
//! read back as the same value.

mod error;
mod macros;
mod read;
mod ser;
mod value;
mod value_de;
mod value_ser;

use std::io::{Read, Write};

use serde::Serialize;
use serde::de::{Deserialize, DeserializeOwned};

pub use error::{Error, Result};
pub use read::Deserializer;
pub use ser::Serializer;
pub use value::{Map, Number, Value, ValueIndex};

/// Reads a value from JSON bytes.
pub fn from_slice<'de, T: Deserialize<'de>>(bytes: &'de [u8]) -> Result<T> {
    let mut deserializer = Deserializer::from_slice(bytes);
    let value = T::deserialize(&mut deserializer).and_then(|value| {
        deserializer.end()?;
        Ok(value)
    });
    value.map_err(|error| {
        let (line, column) = deserializer.line_column();
        error.with_position(line, column)
    })
}

/// Reads a value from JSON text.
pub fn from_str<'de, T: Deserialize<'de>>(text: &'de str) -> Result<T> {
    from_slice(text.as_bytes())
}

/// Reads a value from JSON read to the end of a reader.
pub fn from_reader<R: Read, T: DeserializeOwned>(mut reader: R) -> Result<T> {
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| Error::io(&error))?;
    from_slice(&bytes)
}

/// Reads a typed value out of a [`Value`].
pub fn from_value<T: DeserializeOwned>(value: Value) -> Result<T> {
    T::deserialize(value)
}

/// Turns a serializable value into a [`Value`].
pub fn to_value<T: ?Sized + Serialize>(value: &T) -> Result<Value> {
    value.serialize(value_ser::ValueSerializer)
}

/// Writes compact JSON to a writer.
pub fn to_writer<W: Write, T: ?Sized + Serialize>(writer: W, value: &T) -> Result<()> {
    value.serialize(&mut Serializer::new(writer))
}

/// Writes JSON indented by two spaces to a writer.
pub fn to_writer_pretty<W: Write, T: ?Sized + Serialize>(writer: W, value: &T) -> Result<()> {
    value.serialize(&mut Serializer::pretty(writer))
}

/// Writes compact JSON to bytes.
pub fn to_vec<T: ?Sized + Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(128);
    to_writer(&mut out, value)?;
    Ok(out)
}

/// Writes JSON indented by two spaces to bytes.
pub fn to_vec_pretty<T: ?Sized + Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(128);
    to_writer_pretty(&mut out, value)?;
    Ok(out)
}

/// Writes compact JSON to a string.
pub fn to_string<T: ?Sized + Serialize>(value: &T) -> Result<String> {
    Ok(String::from_utf8(to_vec(value)?).expect("JSON output is UTF-8"))
}

/// Writes JSON indented by two spaces to a string.
pub fn to_string_pretty<T: ?Sized + Serialize>(value: &T) -> Result<String> {
    Ok(String::from_utf8(to_vec_pretty(value)?).expect("JSON output is UTF-8"))
}

#[cfg(test)]
mod tests;
