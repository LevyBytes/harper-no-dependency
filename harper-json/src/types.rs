//! How the types of the standard library are written and read.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasher, Hash};

use crate::error::Result;
use crate::read::{Deserialize, Kind, Reader};
use crate::write::{Serialize, Writer};

macro_rules! integers {
    ($($t:ty)*) => {$(
        impl Serialize for $t {
            fn serialize(&self, writer: &mut Writer) {
                writer.number(*self);
            }
        }

        impl<'de> Deserialize<'de> for $t {
            fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
                reader.integer()
            }
        }
    )*};
}

integers!(u8 u16 u32 u64 usize i8 i16 i32 i64 isize);

impl Serialize for f64 {
    fn serialize(&self, writer: &mut Writer) {
        writer.float(*self);
    }
}

impl<'de> Deserialize<'de> for f64 {
    fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
        reader.float()
    }
}

impl Serialize for f32 {
    fn serialize(&self, writer: &mut Writer) {
        writer.float32(*self);
    }
}

impl<'de> Deserialize<'de> for f32 {
    fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
        reader.float32()
    }
}

impl Serialize for bool {
    fn serialize(&self, writer: &mut Writer) {
        writer.boolean(*self);
    }
}

impl<'de> Deserialize<'de> for bool {
    fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
        reader.boolean()
    }
}

impl Serialize for str {
    fn serialize(&self, writer: &mut Writer) {
        writer.string(self);
    }
}

impl Serialize for String {
    fn serialize(&self, writer: &mut Writer) {
        writer.string(self);
    }
}

impl<'de> Deserialize<'de> for String {
    fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
        reader.string().map(Cow::into_owned)
    }
}

impl<T: Serialize + ToOwned + ?Sized> Serialize for Cow<'_, T> {
    fn serialize(&self, writer: &mut Writer) {
        (**self).serialize(writer);
    }
}

/// Borrows from the text when it can.
impl<'de: 'a, 'a> Deserialize<'de> for Cow<'a, str> {
    fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
        reader.string()
    }
}

impl Serialize for char {
    fn serialize(&self, writer: &mut Writer) {
        writer.string(self.encode_utf8(&mut [0; 4]));
    }
}

impl<'de> Deserialize<'de> for char {
    fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
        reader
            .string()?
            .parse()
            .map_err(|_| reader.error("expected a string of one character"))
    }
}

impl<T: Serialize + ?Sized> Serialize for &T {
    fn serialize(&self, writer: &mut Writer) {
        (**self).serialize(writer);
    }
}

impl<T: Serialize + ?Sized> Serialize for Box<T> {
    fn serialize(&self, writer: &mut Writer) {
        (**self).serialize(writer);
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Box<T> {
    fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
        T::deserialize(reader).map(Self::new)
    }
}

/// `None` is null, or a member that is not there.
impl<T: Serialize> Serialize for Option<T> {
    fn serialize(&self, writer: &mut Writer) {
        match self {
            Some(value) => value.serialize(writer),
            None => writer.null(),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Option<T> {
    fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
        if reader.kind()? == Kind::Null {
            reader.null()?;
            Ok(None)
        } else {
            T::deserialize(reader).map(Some)
        }
    }

    fn missing() -> Option<Self> {
        Some(None)
    }
}

impl<T: Serialize> Serialize for [T] {
    fn serialize(&self, writer: &mut Writer) {
        writer.array(self);
    }
}

impl<T: Serialize, const N: usize> Serialize for [T; N] {
    fn serialize(&self, writer: &mut Writer) {
        writer.array(self);
    }
}

macro_rules! lists {
    ($($t:ident<T $(: $bound:ident $(+ $more:ident)*)? $(, $s:ident)?>, $add:ident;)*) => {$(
        impl<T: Serialize $(, $s)?> Serialize for $t<T $(, $s)?> {
            fn serialize(&self, writer: &mut Writer) {
                writer.array(self);
            }
        }

        impl<'de, T: Deserialize<'de> $(+ $bound $(+ $more)*)? $(, $s: BuildHasher + Default)?>
            Deserialize<'de> for $t<T $(, $s)?>
        {
            fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
                let mut list = Self::default();
                reader.array(|reader| {
                    list.$add(T::deserialize(reader)?);
                    Ok(())
                })?;
                Ok(list)
            }
        }
    )*};
}

lists! {
    Vec<T>, push;
    BTreeSet<T: Ord>, insert;
    HashSet<T: Eq + Hash, S>, insert;
}

/// A type whose values can be the keys of a map, which is written as an object.
pub trait Key: Sized {
    fn to_key(&self) -> Cow<'_, str>;

    /// The value that a key stands for, if there is one.
    fn from_key(key: &str) -> Option<Self>;
}

impl Key for String {
    fn to_key(&self) -> Cow<'_, str> {
        self.as_str().into()
    }

    fn from_key(key: &str) -> Option<Self> {
        Some(key.to_owned())
    }
}

impl Key for char {
    fn to_key(&self) -> Cow<'_, str> {
        self.to_string().into()
    }

    fn from_key(key: &str) -> Option<Self> {
        key.parse().ok()
    }
}

macro_rules! maps {
    ($($t:ident<K: $bound:ident $(+ $more:ident)*, V $(, $s:ident)?>;)*) => {$(
        impl<K: Key, V: Serialize $(, $s)?> Serialize for $t<K, V $(, $s)?> {
            fn serialize(&self, writer: &mut Writer) {
                let mut object = writer.object();
                for (key, value) in self {
                    object.field(&key.to_key(), value);
                }
                object.end();
            }
        }

        impl<'de, K, V $(, $s)?> Deserialize<'de> for $t<K, V $(, $s)?>
        where
            K: $bound $(+ $more)* + Key,
            V: Deserialize<'de>,
            $($s: BuildHasher + Default,)?
        {
            fn deserialize(reader: &mut Reader<'de>) -> Result<Self> {
                let mut map = Self::default();
                reader.object(|key, reader| {
                    let key = K::from_key(&key)
                        .ok_or_else(|| reader.error_at_key(format!("invalid key {key:?}")))?;
                    map.insert(key, V::deserialize(reader)?);
                    Ok(())
                })?;
                Ok(map)
            }
        }
    )*};
}

maps! {
    BTreeMap<K: Ord, V>;
    HashMap<K: Eq + Hash, V, S>;
}
