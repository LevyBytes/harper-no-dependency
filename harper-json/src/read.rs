//! Reading JSON text into any type that implements [`serde::Deserialize`].

use serde::de::{self, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor};
use serde::forward_to_deserialize_any;

use crate::error::{Error, Result};

/// How deeply arrays and objects may nest before reading stops, which guards the stack.
const MAX_DEPTH: usize = 128;

/// Reads JSON from a byte slice. Strings without escapes are borrowed from the input.
pub struct Deserializer<'de> {
    input: &'de [u8],
    position: usize,
    depth: usize,
}

/// A string read from the input: borrowed when it held no escapes.
enum Text<'de> {
    Borrowed(&'de str),
    Owned(String),
}

impl<'de> Deserializer<'de> {
    pub fn from_slice(input: &'de [u8]) -> Self {
        Self {
            input,
            position: 0,
            depth: 0,
        }
    }

    /// Fails unless only whitespace is left.
    pub fn end(&mut self) -> Result<()> {
        self.skip_whitespace();
        if self.position < self.input.len() {
            return Err(self.error("trailing characters"));
        }
        Ok(())
    }

    /// The line and column of the current position, both counting from 1.
    pub fn line_column(&self) -> (usize, usize) {
        self.line_column_at(self.position)
    }

    fn line_column_at(&self, position: usize) -> (usize, usize) {
        let position = position.min(self.input.len());
        let before = &self.input[..position];
        let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
        let line_start = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        (line, position - line_start + 1)
    }

    fn error(&self, message: &str) -> Error {
        self.error_at(self.position, message)
    }

    /// An error at an earlier position; finding its line and column scans the input, so it is
    /// made only once something has failed.
    fn error_at(&self, position: usize, message: &str) -> Error {
        let (line, column) = self.line_column_at(position);
        Error::at(message, line, column)
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.position).copied()
    }

    fn skip_whitespace(&mut self) {
        while let Some(b' ' | b'\n' | b'\r' | b'\t') = self.peek() {
            self.position += 1;
        }
    }

    /// Skips whitespace and returns the next byte without consuming it.
    fn next_significant(&mut self) -> Result<u8> {
        self.skip_whitespace();
        self.peek()
            .ok_or_else(|| self.error("EOF while parsing a value"))
    }

    fn expect_byte(&mut self, expected: u8, what: &str) -> Result<()> {
        if self.next_significant()? == expected {
            self.position += 1;
            Ok(())
        } else {
            Err(self.error(what))
        }
    }

    fn expect_word(&mut self, word: &[u8]) -> Result<()> {
        if self.input[self.position..].starts_with(word) {
            self.position += word.len();
            Ok(())
        } else {
            Err(self.error("expected value"))
        }
    }

    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error("recursion limit exceeded"));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn parse_hex4(&mut self) -> Result<u16> {
        let digits = self
            .input
            .get(self.position..self.position + 4)
            .ok_or_else(|| self.error("EOF while parsing a string"))?;
        let mut value = 0u16;
        for &digit in digits {
            let nibble = (digit as char)
                .to_digit(16)
                .ok_or_else(|| self.error("invalid escape"))?;
            value = value * 16 + nibble as u16;
        }
        self.position += 4;
        Ok(value)
    }

    /// Reads a string whose opening quote is the current byte.
    fn parse_string(&mut self) -> Result<Text<'de>> {
        self.position += 1;
        let start = self.position;
        let mut owned: Option<Vec<u8>> = None;
        let mut run_start = start;

        loop {
            let byte = self
                .peek()
                .ok_or_else(|| self.error("EOF while parsing a string"))?;
            match byte {
                b'"' => {
                    let run = &self.input[run_start..self.position];
                    self.position += 1;
                    return match owned {
                        None => std::str::from_utf8(run)
                            .map(Text::Borrowed)
                            .map_err(|_| self.error("invalid unicode in string")),
                        Some(mut buffer) => {
                            buffer.extend_from_slice(run);
                            String::from_utf8(buffer)
                                .map(Text::Owned)
                                .map_err(|_| self.error("invalid unicode in string"))
                        }
                    };
                }
                b'\\' => {
                    let buffer = owned.get_or_insert_with(Vec::new);
                    buffer.extend_from_slice(&self.input[run_start..self.position]);
                    self.position += 1;
                    let escape = self
                        .peek()
                        .ok_or_else(|| self.error("EOF while parsing a string"))?;
                    self.position += 1;
                    let ch = match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.parse_unicode_escape()?,
                        _ => return Err(self.error("invalid escape")),
                    };
                    let mut utf8 = [0u8; 4];
                    owned
                        .as_mut()
                        .expect("buffer exists")
                        .extend_from_slice(ch.encode_utf8(&mut utf8).as_bytes());
                    run_start = self.position;
                }
                0..=0x1f => {
                    return Err(self.error("control character found while parsing a string"));
                }
                _ => self.position += 1,
            }
        }
    }

    /// Reads the four hex digits after `\u`, and a second escape for a surrogate pair.
    fn parse_unicode_escape(&mut self) -> Result<char> {
        let first = self.parse_hex4()?;
        let code = match first {
            0xD800..=0xDBFF => {
                if self.input.get(self.position..self.position + 2) != Some(b"\\u") {
                    return Err(self.error("lone leading surrogate in hex escape"));
                }
                self.position += 2;
                let second = self.parse_hex4()?;
                if !(0xDC00..=0xDFFF).contains(&second) {
                    return Err(self.error("lone leading surrogate in hex escape"));
                }
                0x10000 + ((u32::from(first) - 0xD800) << 10) + (u32::from(second) - 0xDC00)
            }
            0xDC00..=0xDFFF => return Err(self.error("lone trailing surrogate in hex escape")),
            other => u32::from(other),
        };
        char::from_u32(code).ok_or_else(|| self.error("invalid unicode code point"))
    }

    /// Reads a number and hands it to the visitor as `u64`, `i64` or `f64`.
    fn parse_number<V: Visitor<'de>>(&mut self, visitor: V) -> Result<V::Value> {
        let (text, is_float) = self.scan_number()?;
        let negative = text.starts_with('-');
        if !is_float {
            if negative {
                if let Ok(value) = text.parse::<i64>() {
                    return visitor.visit_i64(value);
                }
            } else if let Ok(value) = text.parse::<u64>() {
                return visitor.visit_u64(value);
            }
        }
        let value: f64 = text.parse().map_err(|_| self.error("invalid number"))?;
        if !value.is_finite() {
            return Err(self.error("number out of range"));
        }
        visitor.visit_f64(value)
    }

    /// Reads a number as a float, so `-0` keeps its sign; anything else is read as usual.
    fn parse_float<V: Visitor<'de>>(&mut self, visitor: V) -> Result<V::Value> {
        if !matches!(self.next_significant()?, b'-' | b'0'..=b'9') {
            return de::Deserializer::deserialize_any(self, visitor);
        }
        let (text, _) = self.scan_number()?;
        let value: f64 = text.parse().map_err(|_| self.error("invalid number"))?;
        if !value.is_finite() {
            return Err(self.error("number out of range"));
        }
        visitor.visit_f64(value)
    }

    /// Reads an integer exactly into a 128-bit type, refusing fractions and exponents.
    fn parse_integer<T: std::str::FromStr>(&mut self) -> Result<T> {
        if !matches!(self.next_significant()?, b'-' | b'0'..=b'9') {
            return Err(self.error("expected an integer"));
        }
        let (text, is_float) = self.scan_number()?;
        if is_float {
            return Err(self.error("expected an integer"));
        }
        text.parse().map_err(|_| self.error("number out of range"))
    }

    /// Reads the text of a number, and whether it has a fraction or an exponent.
    fn scan_number(&mut self) -> Result<(&'de str, bool)> {
        let start = self.position;
        let negative = self.peek() == Some(b'-');
        if negative {
            self.position += 1;
        }

        let digits = |de: &mut Self| {
            let from = de.position;
            while de.peek().is_some_and(|b| b.is_ascii_digit()) {
                de.position += 1;
            }
            de.position - from
        };

        match self.peek() {
            Some(b'0') => {
                self.position += 1;
                if self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    return Err(self.error("invalid number"));
                }
            }
            Some(b'1'..=b'9') => {
                digits(self);
            }
            _ => return Err(self.error("invalid number")),
        }

        let mut is_float = false;
        if self.peek() == Some(b'.') {
            self.position += 1;
            if digits(self) == 0 {
                return Err(self.error("invalid number"));
            }
            is_float = true;
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.position += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.position += 1;
            }
            if digits(self) == 0 {
                return Err(self.error("invalid number"));
            }
            is_float = true;
        }

        let input: &'de [u8] = self.input;
        let text = std::str::from_utf8(&input[start..self.position]).expect("number text is ASCII");
        Ok((text, is_float))
    }

    fn visit_text<V: Visitor<'de>>(text: Text<'de>, visitor: V) -> Result<V::Value> {
        match text {
            Text::Borrowed(s) => visitor.visit_borrowed_str(s),
            Text::Owned(s) => visitor.visit_string(s),
        }
    }
}

impl<'de> de::Deserializer<'de> for &mut Deserializer<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        match self.next_significant()? {
            b'n' => {
                self.expect_word(b"null")?;
                visitor.visit_unit()
            }
            b't' => {
                self.expect_word(b"true")?;
                visitor.visit_bool(true)
            }
            b'f' => {
                self.expect_word(b"false")?;
                visitor.visit_bool(false)
            }
            b'"' => {
                let text = self.parse_string()?;
                Deserializer::visit_text(text, visitor)
            }
            b'-' | b'0'..=b'9' => self.parse_number(visitor),
            b'[' => {
                self.position += 1;
                self.enter()?;
                let value = visitor.visit_seq(Sequence {
                    de: self,
                    first: true,
                })?;
                self.leave();
                self.expect_byte(b']', "trailing characters in array")?;
                Ok(value)
            }
            b'{' => {
                self.position += 1;
                self.enter()?;
                let value = visitor.visit_map(Members {
                    de: self,
                    first: true,
                })?;
                self.leave();
                self.expect_byte(b'}', "trailing characters in object")?;
                Ok(value)
            }
            _ => Err(self.error("expected value")),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        if self.next_significant()? == b'n' {
            self.expect_word(b"null")?;
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        if self.next_significant()? == b'n' {
            self.expect_word(b"null")?;
            visitor.visit_unit()
        } else {
            Err(self.error("invalid type: expected null"))
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        match self.next_significant()? {
            b'"' => {
                let text = self.parse_string()?;
                let name = match text {
                    Text::Borrowed(s) => s.to_owned(),
                    Text::Owned(s) => s,
                };
                visitor.visit_enum(UnitOnly(name))
            }
            b'{' => {
                self.position += 1;
                self.enter()?;
                let value = visitor.visit_enum(Variant { de: self })?;
                self.leave();
                self.expect_byte(b'}', "expected `}` after an enum variant")?;
                Ok(value)
            }
            _ => Err(self.error("expected an enum: a string or an object")),
        }
    }

    fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_i128(self.parse_integer()?)
    }

    fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_u128(self.parse_integer()?)
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        // Parsed straight to f32, since rounding to f64 first can round the result twice.
        if !matches!(self.next_significant()?, b'-' | b'0'..=b'9') {
            return de::Deserializer::deserialize_any(self, visitor);
        }
        let (text, _) = self.scan_number()?;
        let value: f32 = text.parse().map_err(|_| self.error("invalid number"))?;
        if !value.is_finite() {
            return Err(self.error("number out of range"));
        }
        visitor.visit_f32(value)
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.parse_float(visitor)
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u16 u32 u64 char str string bytes byte_buf
        seq tuple tuple_struct map struct identifier ignored_any
    }
}

struct Sequence<'a, 'de> {
    de: &'a mut Deserializer<'de>,
    first: bool,
}

impl<'de> SeqAccess<'de> for Sequence<'_, 'de> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>> {
        let next = self.de.next_significant()?;
        if next == b']' {
            return Ok(None);
        }
        if !self.first {
            if next != b',' {
                return Err(self.de.error("expected `,` or `]`"));
            }
            self.de.position += 1;
            if self.de.next_significant()? == b']' {
                return Err(self.de.error("trailing comma"));
            }
        }
        self.first = false;
        seed.deserialize(&mut *self.de).map(Some)
    }
}

struct Members<'a, 'de> {
    de: &'a mut Deserializer<'de>,
    first: bool,
}

impl<'de> MapAccess<'de> for Members<'_, 'de> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>> {
        let next = self.de.next_significant()?;
        if next == b'}' {
            return Ok(None);
        }
        if !self.first {
            if next != b',' {
                return Err(self.de.error("expected `,` or `}`"));
            }
            self.de.position += 1;
            if self.de.next_significant()? == b'}' {
                return Err(self.de.error("trailing comma"));
            }
        }
        self.first = false;
        if self.de.next_significant()? != b'"' {
            return Err(self.de.error("key must be a string"));
        }
        seed.deserialize(Key { de: &mut *self.de }).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value> {
        self.de.expect_byte(b':', "expected `:`")?;
        seed.deserialize(&mut *self.de)
    }
}

/// Reads an object key, which may stand for a number or a boolean of the key type.
struct Key<'a, 'de> {
    de: &'a mut Deserializer<'de>,
}

impl<'de> Key<'_, 'de> {
    /// The key's text and where it starts.
    fn text(&mut self) -> Result<(Text<'de>, usize)> {
        self.de.skip_whitespace();
        let start = self.de.position;
        Ok((self.de.parse_string()?, start))
    }
}

fn text_str<'a>(text: &'a Text<'_>) -> &'a str {
    match text {
        Text::Borrowed(s) => s,
        Text::Owned(s) => s,
    }
}

macro_rules! key_number {
    ($($method:ident => $visit:ident : $t:ty),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
            let mut key = self;
            let (text, start) = key.text()?;
            let value: $t = text_str(&text)
                .parse()
                .map_err(|_| key.de.error_at(start, "invalid key"))?;
            visitor.$visit(value)
        }
    )*};
}

impl<'de> de::Deserializer<'de> for Key<'_, 'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let text = self.de.parse_string()?;
        Deserializer::visit_text(text, visitor)
    }

    key_number! {
        deserialize_i8 => visit_i8: i8,
        deserialize_i16 => visit_i16: i16,
        deserialize_i32 => visit_i32: i32,
        deserialize_i64 => visit_i64: i64,
        deserialize_i128 => visit_i128: i128,
        deserialize_u8 => visit_u8: u8,
        deserialize_u16 => visit_u16: u16,
        deserialize_u32 => visit_u32: u32,
        deserialize_u64 => visit_u64: u64,
        deserialize_u128 => visit_u128: u128,
        deserialize_f32 => visit_f32: f32,
        deserialize_f64 => visit_f64: f64,
        deserialize_bool => visit_bool: bool,
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        let text = self.de.parse_string()?;
        visitor.visit_enum(UnitOnly(text_str(&text).to_owned()))
    }

    forward_to_deserialize_any! {
        char str string bytes byte_buf unit unit_struct seq tuple tuple_struct map struct
        identifier ignored_any
    }
}

/// An enum written as a bare string: a unit variant.
struct UnitOnly(String);

impl<'de> EnumAccess<'de> for UnitOnly {
    type Error = Error;
    type Variant = UnitOnly;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self)> {
        let name = de::value::StringDeserializer::<Error>::new(self.0.clone());
        Ok((seed.deserialize(name)?, self))
    }
}

impl<'de> VariantAccess<'de> for UnitOnly {
    type Error = Error;

    fn unit_variant(self) -> Result<()> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, _seed: T) -> Result<T::Value> {
        Err(Error::new(format!(
            "invalid type: unit variant `{}`, expected newtype variant",
            self.0
        )))
    }

    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, _visitor: V) -> Result<V::Value> {
        Err(Error::new(format!(
            "invalid type: unit variant `{}`, expected tuple variant",
            self.0
        )))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        _visitor: V,
    ) -> Result<V::Value> {
        Err(Error::new(format!(
            "invalid type: unit variant `{}`, expected struct variant",
            self.0
        )))
    }
}

/// An enum written as an object with one member: the variant and its content.
struct Variant<'a, 'de> {
    de: &'a mut Deserializer<'de>,
}

impl<'de> EnumAccess<'de> for Variant<'_, 'de> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self)> {
        if self.de.next_significant()? != b'"' {
            return Err(self.de.error("key must be a string"));
        }
        let value = seed.deserialize(Key { de: &mut *self.de })?;
        self.de.expect_byte(b':', "expected `:`")?;
        Ok((value, self))
    }
}

impl<'de> VariantAccess<'de> for Variant<'_, 'de> {
    type Error = Error;

    fn unit_variant(self) -> Result<()> {
        de::Deserialize::deserialize(&mut *self.de)
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value> {
        seed.deserialize(&mut *self.de)
    }

    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value> {
        de::Deserializer::deserialize_seq(&mut *self.de, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        de::Deserializer::deserialize_map(&mut *self.de, visitor)
    }
}
