use std::ffi::OsStr;
use std::path::PathBuf;

/// A type that can be read from an argument. For an enum without fields it can be derived, and then
/// the values are the names of the variants in small letters.
pub trait Value: Sized {
    /// The values there are, with what they mean, if there are only a few.
    const CHOICES: &'static [(&'static str, &'static str)] = &[];

    fn read(value: &OsStr) -> Result<Self, String>;
}

/// A value as text.
pub fn text(value: &OsStr) -> Result<&str, String> {
    value
        .to_str()
        .ok_or_else(|| "this is not valid Unicode".to_owned())
}

impl Value for PathBuf {
    fn read(value: &OsStr) -> Result<Self, String> {
        Ok(value.into())
    }
}

macro_rules! values {
    ($($t:ty)*) => {$(
        impl Value for $t {
            fn read(value: &OsStr) -> Result<Self, String> {
                text(value)?.parse().map_err(|error| format!("{error}"))
            }
        }
    )*};
}

values!(String u32 u64 usize f32 f64);
