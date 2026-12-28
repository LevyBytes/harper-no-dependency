//! Reading values, from JSON text or from a [`Value`].

use std::borrow::Cow;
use std::str::FromStr;

use crate::error::{Error, Result};
use crate::value::{Map, Number, Value};

/// How deeply arrays and objects may nest before reading stops, which guards the stack.
const MAX_DEPTH: usize = 128;

/// A type that can be read from JSON. One that borrows from the text has the lifetime `'de`.
pub trait Deserialize<'de>: Sized {
    /// Read exactly one value.
    fn deserialize(reader: &mut Reader<'de>) -> Result<Self>;

    /// The value of a member that an object does not have, if it may be left out.
    fn missing() -> Option<Self> {
        None
    }
}

/// A type that can be read from JSON without borrowing from it.
pub trait DeserializeOwned: for<'de> Deserialize<'de> {}

impl<T: for<'de> Deserialize<'de>> DeserializeOwned for T {}

/// The kinds of JSON values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Null,
    Boolean,
    Number,
    String,
    Array,
    Object,
}

impl Kind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Boolean => "a boolean",
            Self::Number => "a number",
            Self::String => "a string",
            Self::Array => "an array",
            Self::Object => "an object",
        }
    }
}

/// Gives JSON values to [`Deserialize`] types, one after the other.
pub struct Reader<'de> {
    source: Source<'de>,
    depth: usize,
}

enum Source<'de> {
    Text(Text<'de>),
    /// The next value, until it is read.
    Tree(Option<Value>),
}

/// A place in JSON text.
struct Text<'de> {
    input: &'de [u8],
    position: usize,
    /// Where the last key of an object starts.
    key: usize,
}

/// A number as it is written, or from a [`Value`].
enum Digits<'de> {
    Text { digits: &'de str, is_float: bool },
    Number(Number),
}

impl<'de> Reader<'de> {
    pub(crate) fn from_slice(input: &'de [u8]) -> Self {
        Self {
            source: Source::Text(Text {
                input,
                position: 0,
                key: 0,
            }),
            depth: 0,
        }
    }

    /// Read a value that was read before.
    pub fn from_value(value: Value) -> Self {
        Self {
            source: Source::Tree(Some(value)),
            depth: 0,
        }
    }

    /// Fail unless only whitespace is left.
    pub(crate) fn end(&mut self) -> Result<()> {
        if let Source::Text(text) = &mut self.source {
            text.skip_whitespace();
            if text.position < text.input.len() {
                return Err(self.error("trailing characters"));
            }
        }
        Ok(())
    }

    /// An error at the current place.
    pub fn error(&self, message: impl Into<String>) -> Error {
        match &self.source {
            Source::Text(text) => text.error_at(text.position, message),
            Source::Tree(_) => Error::new(message),
        }
    }

    /// An error at the key of the current member.
    pub fn error_at_key(&self, message: impl Into<String>) -> Error {
        match &self.source {
            Source::Text(text) => text.error_at(text.key, message),
            Source::Tree(_) => Error::new(message),
        }
    }

    /// Give an error from elsewhere the current place, if it has none.
    pub(crate) fn locate(&self, error: Error) -> Error {
        match &self.source {
            Source::Text(text) => {
                let (line, column) = text.line_column_at(text.position);
                error.with_position(line, column)
            }
            Source::Tree(_) => error,
        }
    }

    /// The kind of the next value, which is not read yet.
    pub fn kind(&mut self) -> Result<Kind> {
        match &mut self.source {
            Source::Text(text) => match text.next_significant()? {
                b'n' => Ok(Kind::Null),
                b't' | b'f' => Ok(Kind::Boolean),
                b'"' => Ok(Kind::String),
                b'-' | b'0'..=b'9' => Ok(Kind::Number),
                b'[' => Ok(Kind::Array),
                b'{' => Ok(Kind::Object),
                _ => Err(self.error("expected value")),
            },
            Source::Tree(value) => match value {
                Some(value) => Ok(value.kind()),
                None => Err(Error::new("expected value")),
            },
        }
    }

    fn check(&mut self, wanted: Kind) -> Result<()> {
        let found = self.kind()?;
        if found == wanted {
            return Ok(());
        }
        let message = format!("expected {}, found {}", wanted.name(), found.name());
        Err(self.error(message))
    }

    /// Check the kind of the next value, and take it if it comes from a tree.
    fn expect(&mut self, wanted: Kind) -> Result<Option<Value>> {
        self.check(wanted)?;
        Ok(match &mut self.source {
            Source::Text(_) => None,
            Source::Tree(value) => value.take(),
        })
    }

    fn text(&mut self) -> &mut Text<'de> {
        match &mut self.source {
            Source::Text(text) => text,
            Source::Tree(_) => unreachable!("a tree gives its values as they are"),
        }
    }

    pub fn null(&mut self) -> Result<()> {
        if self.expect(Kind::Null)?.is_none() {
            self.text().word(b"null")?;
        }
        Ok(())
    }

    pub fn boolean(&mut self) -> Result<bool> {
        match self.expect(Kind::Boolean)? {
            Some(value) => Ok(matches!(value, Value::Bool(true))),
            None => {
                let text = self.text();
                let value = text.input[text.position] == b't';
                text.word(if value { b"true" } else { b"false" })?;
                Ok(value)
            }
        }
    }

    fn digits(&mut self) -> Result<Digits<'de>> {
        match self.expect(Kind::Number)? {
            Some(Value::Number(number)) => Ok(Digits::Number(number)),
            _ => {
                let (digits, is_float) = self.text().number()?;
                Ok(Digits::Text { digits, is_float })
            }
        }
    }

    pub fn number(&mut self) -> Result<Number> {
        let digits = match self.digits()? {
            Digits::Number(number) => return Ok(number),
            Digits::Text { digits, is_float } => {
                if !is_float {
                    if let Ok(value) = digits.parse::<u64>() {
                        return Ok(value.into());
                    }
                    if let Ok(value) = digits.parse::<i64>() {
                        return Ok(value.into());
                    }
                }
                digits
            }
        };
        let float = digits.parse().map_err(|_| self.error("invalid number"))?;
        Number::from_f64(float).ok_or_else(|| self.error("number out of range"))
    }

    /// Read a number without a fraction or an exponent.
    pub fn integer<T: FromStr + TryFrom<i128>>(&mut self) -> Result<T> {
        let value = match self.digits()? {
            Digits::Text { is_float: true, .. } => None,
            Digits::Text { digits, .. } => Some(digits.parse().ok()),
            Digits::Number(number) => number.as_i128().map(|value| T::try_from(value).ok()),
        };
        match value {
            Some(Some(value)) => Ok(value),
            Some(None) => Err(self.error("number out of range")),
            None => Err(self.error("expected an integer, found a float")),
        }
    }

    pub fn float(&mut self) -> Result<f64> {
        let value = match self.digits()? {
            // Straight from the text, so that `-0` keeps its sign.
            Digits::Text { digits, .. } => digits.parse().unwrap_or(f64::NAN),
            Digits::Number(number) => number.as_f64(),
        };
        if value.is_finite() {
            Ok(value)
        } else {
            Err(self.error("number out of range"))
        }
    }

    pub fn float32(&mut self) -> Result<f32> {
        let value = match self.digits()? {
            // Straight from the text, since rounding to an `f64` first can round twice.
            Digits::Text { digits, .. } => digits.parse().unwrap_or(f32::NAN),
            Digits::Number(number) => number.as_f64() as f32,
        };
        if value.is_finite() {
            Ok(value)
        } else {
            Err(self.error("number out of range"))
        }
    }

    /// Read a string. It is borrowed from the text when it holds no escapes.
    pub fn string(&mut self) -> Result<Cow<'de, str>> {
        match self.expect(Kind::String)? {
            Some(Value::String(value)) => Ok(Cow::Owned(value)),
            _ => self.text().string(),
        }
    }

    /// Read an array. The function is called at every item, and has to read it.
    pub fn array(&mut self, mut item: impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        let tree = self.expect(Kind::Array)?;
        self.enter()?;

        if let Some(Value::Array(items)) = tree {
            for value in items {
                self.source = Source::Tree(Some(value));
                item(self)?;
                self.item_was_read()?;
            }
        } else {
            self.text().position += 1;
            let mut is_first = true;
            while self.text().next_item(b']', is_first)? {
                item(self)?;
                is_first = false;
            }
        }

        self.depth -= 1;
        Ok(())
    }

    /// Read an object. The function is called with every key, and has to read its value.
    pub fn object(
        &mut self,
        mut member: impl FnMut(Cow<'de, str>, &mut Self) -> Result<()>,
    ) -> Result<()> {
        let tree = self.expect(Kind::Object)?;
        self.enter()?;

        if let Some(Value::Object(members)) = tree {
            for (key, value) in members {
                self.source = Source::Tree(Some(value));
                member(Cow::Owned(key), self)?;
                self.item_was_read()?;
            }
        } else {
            self.text().position += 1;
            let mut is_first = true;
            while self.text().next_item(b'}', is_first)? {
                let key = self.text().key()?;
                member(key, self)?;
                is_first = false;
            }
        }

        self.depth -= 1;
        Ok(())
    }

    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error("recursion limit exceeded"));
        }
        Ok(())
    }

    /// Text that was not read is an error on its own.
    fn item_was_read(&self) -> Result<()> {
        match self.source {
            Source::Tree(Some(_)) => Err(Error::new("a value was not read")),
            _ => Ok(()),
        }
    }

    /// Read a member into its place, which is empty unless the key was there before.
    pub fn member<T: Deserialize<'de>>(&mut self, place: &mut Option<T>, key: &str) -> Result<()> {
        if place.is_some() {
            return Err(self.error_at_key(format!("duplicate field `{key}`")));
        }
        *place = Some(T::deserialize(self)?);
        Ok(())
    }

    /// Read any value and drop it.
    pub fn skip(&mut self) -> Result<()> {
        if let Source::Tree(value) = &mut self.source {
            value.take();
            return Ok(());
        }
        match self.kind()? {
            Kind::Null => self.null(),
            Kind::Boolean => self.boolean().map(drop),
            Kind::Number => self.number().map(drop),
            Kind::String => self.string().map(drop),
            Kind::Array => self.array(Self::skip),
            Kind::Object => self.object(|_, reader| reader.skip()),
        }
    }

    /// Read any value.
    pub fn value(&mut self) -> Result<Value> {
        if let Source::Tree(value) = &mut self.source {
            return value.take().ok_or_else(|| Error::new("expected value"));
        }
        Ok(match self.kind()? {
            Kind::Null => {
                self.null()?;
                Value::Null
            }
            Kind::Boolean => Value::Bool(self.boolean()?),
            Kind::Number => Value::Number(self.number()?),
            Kind::String => Value::String(self.string()?.into_owned()),
            Kind::Array => {
                let mut items = Vec::new();
                self.array(|reader| {
                    items.push(reader.value()?);
                    Ok(())
                })?;
                Value::Array(items)
            }
            Kind::Object => {
                let mut members = Map::new();
                self.object(|key, reader| {
                    members.insert(key.into_owned(), reader.value()?);
                    Ok(())
                })?;
                Value::Object(members)
            }
        })
    }

    /// The value of a member that the object did not have.
    pub fn missing<T: Deserialize<'de>>(&self, key: &str) -> Result<T> {
        T::missing().ok_or_else(|| self.error(format!("missing field `{key}`")))
    }

    /// Read an enum that is the name of a variant, or an object of the name and the content. The
    /// function gets the name, and has to read the content, which is null when there is only a name.
    pub fn variant<T>(
        &mut self,
        mut read: impl FnMut(&str, &mut Reader<'de>) -> Result<T>,
    ) -> Result<T> {
        match self.kind()? {
            Kind::String => {
                let name = self.string()?;
                read(&name, &mut Reader::from_value(Value::Null))
                    .map_err(|error| self.locate(error))
            }
            Kind::Object => {
                let mut result = None;
                self.object(|name, reader| {
                    if result.is_some() {
                        return Err(reader.error_at_key("expected one variant, found another"));
                    }
                    result = Some(read(&name, reader)?);
                    Ok(())
                })?;
                result.ok_or_else(|| self.error("expected a variant, found an empty object"))
            }
            other => Err(self.error(format!(
                "expected a variant, which is a string or an object, found {}",
                other.name()
            ))),
        }
    }

    /// Read an enum that is an object, with the name of the variant in the member `tag`. The
    /// function gets the name, and has to read an object of the other members.
    pub fn tagged<T>(
        &mut self,
        tag: &str,
        read: impl FnOnce(&str, &mut Reader<'de>) -> Result<T>,
    ) -> Result<T> {
        let (name, members) = self.name_and_members(tag)?;
        read(&name, &mut Reader::from_value(Value::Object(members)))
            .map_err(|error| self.locate(error))
    }

    /// Read an enum that is an object, with the name of the variant in the member `tag` and its
    /// content in the member `content`. The function gets the name, and has to read the content,
    /// which is null when there is none.
    pub fn tagged_content<T>(
        &mut self,
        tag: &str,
        content: &str,
        read: impl FnOnce(&str, &mut Reader<'de>) -> Result<T>,
    ) -> Result<T> {
        let (name, mut members) = self.name_and_members(tag)?;
        let content = members.remove(content).unwrap_or_default();
        read(&name, &mut Reader::from_value(content)).map_err(|error| self.locate(error))
    }

    fn name_and_members(&mut self, tag: &str) -> Result<(String, Map<String, Value>)> {
        self.check(Kind::Object)?;
        let Value::Object(mut members) = self.value()? else {
            unreachable!("the kind was checked");
        };
        match members.remove(tag) {
            Some(Value::String(name)) => Ok((name, members)),
            Some(other) => Err(self.error(format!(
                "expected a string in `{tag}`, found {}",
                other.kind().name()
            ))),
            None => Err(self.error(format!("missing field `{tag}`"))),
        }
    }
}

impl<'de> Text<'de> {
    fn error(&self, message: &str) -> Error {
        self.error_at(self.position, message)
    }

    /// An error at an earlier place. Finding its line and column goes through the text, so it is
    /// made only once something has failed.
    fn error_at(&self, position: usize, message: impl Into<String>) -> Error {
        let (line, column) = self.line_column_at(position);
        Error::at(message, line, column)
    }

    fn line_column_at(&self, position: usize) -> (usize, usize) {
        let before = &self.input[..position.min(self.input.len())];
        let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
        let line_start = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        (line, before.len() - line_start + 1)
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.position).copied()
    }

    fn skip_whitespace(&mut self) {
        while let Some(b' ' | b'\n' | b'\r' | b'\t') = self.peek() {
            self.position += 1;
        }
    }

    /// Skip whitespace and return the next byte, which is not read yet.
    fn next_significant(&mut self) -> Result<u8> {
        self.skip_whitespace();
        self.peek()
            .ok_or_else(|| self.error("EOF while parsing a value"))
    }

    /// Go to the next item of an array or object, or past its closing bracket if there is none.
    fn next_item(&mut self, closing: u8, is_first: bool) -> Result<bool> {
        let next = self.next_significant()?;
        if next == closing {
            self.position += 1;
            return Ok(false);
        }
        if !is_first {
            if next != b',' {
                return Err(self.error(if closing == b']' {
                    "expected `,` or `]`"
                } else {
                    "expected `,` or `}`"
                }));
            }
            self.position += 1;
            if self.next_significant()? == closing {
                return Err(self.error("trailing comma"));
            }
        }
        Ok(true)
    }

    /// Read a key and the colon after it.
    fn key(&mut self) -> Result<Cow<'de, str>> {
        if self.next_significant()? != b'"' {
            return Err(self.error("key must be a string"));
        }
        self.key = self.position;
        let key = self.string()?;
        if self.next_significant()? != b':' {
            return Err(self.error("expected `:`"));
        }
        self.position += 1;
        Ok(key)
    }

    fn word(&mut self, word: &[u8]) -> Result<()> {
        if self.input[self.position..].starts_with(word) {
            self.position += word.len();
            Ok(())
        } else {
            Err(self.error("expected value"))
        }
    }

    /// Read a string whose opening quote is the current byte.
    fn string(&mut self) -> Result<Cow<'de, str>> {
        self.position += 1;
        let mut unescaped = String::new();
        let mut start = self.position;

        loop {
            let byte = self
                .peek()
                .ok_or_else(|| self.error("EOF while parsing a string"))?;
            if !matches!(byte, b'"' | b'\\' | 0..=0x1f) {
                self.position += 1;
                continue;
            }

            let input: &'de [u8] = self.input;
            let run = std::str::from_utf8(&input[start..self.position])
                .map_err(|_| self.error("invalid unicode in string"))?;
            match byte {
                b'"' => {
                    self.position += 1;
                    return Ok(if unescaped.is_empty() {
                        Cow::Borrowed(run)
                    } else {
                        unescaped.push_str(run);
                        Cow::Owned(unescaped)
                    });
                }
                b'\\' => {
                    self.position += 1;
                    unescaped.push_str(run);
                    unescaped.push(self.escape()?);
                    start = self.position;
                }
                _ => return Err(self.error("control character found while parsing a string")),
            }
        }
    }

    /// Read what comes after a backslash.
    fn escape(&mut self) -> Result<char> {
        let escape = self
            .peek()
            .ok_or_else(|| self.error("EOF while parsing a string"))?;
        self.position += 1;
        Ok(match escape {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => self.unicode_escape()?,
            _ => return Err(self.error("invalid escape")),
        })
    }

    /// Read the four hexadecimal digits after `\u`, and a second escape for a surrogate pair.
    fn unicode_escape(&mut self) -> Result<char> {
        let first = self.four_digits()?;
        let code = match first {
            0xD800..=0xDBFF => {
                if self.input.get(self.position..self.position + 2) != Some(b"\\u") {
                    return Err(self.error("lone leading surrogate in hex escape"));
                }
                self.position += 2;
                let second = self.four_digits()?;
                if !(0xDC00..=0xDFFF).contains(&second) {
                    return Err(self.error("lone leading surrogate in hex escape"));
                }
                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
            }
            0xDC00..=0xDFFF => return Err(self.error("lone trailing surrogate in hex escape")),
            other => other,
        };
        char::from_u32(code).ok_or_else(|| self.error("invalid unicode code point"))
    }

    fn four_digits(&mut self) -> Result<u32> {
        let digits = self
            .input
            .get(self.position..self.position + 4)
            .ok_or_else(|| self.error("EOF while parsing a string"))?;
        let mut value = 0;
        for &digit in digits {
            let digit = char::from(digit)
                .to_digit(16)
                .ok_or_else(|| self.error("invalid escape"))?;
            value = value * 16 + digit;
        }
        self.position += 4;
        Ok(value)
    }

    /// Read a number as it is written, and whether it has a fraction or an exponent.
    fn number(&mut self) -> Result<(&'de str, bool)> {
        let start = self.position;
        if self.peek() == Some(b'-') {
            self.position += 1;
        }

        let first = self.peek();
        let whole = self.skip_digits();
        if whole == 0 || (whole > 1 && first == Some(b'0')) {
            return Err(self.error("invalid number"));
        }

        let mut is_float = false;
        if self.peek() == Some(b'.') {
            self.position += 1;
            if self.skip_digits() == 0 {
                return Err(self.error("invalid number"));
            }
            is_float = true;
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.position += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.position += 1;
            }
            if self.skip_digits() == 0 {
                return Err(self.error("invalid number"));
            }
            is_float = true;
        }

        let input: &'de [u8] = self.input;
        let digits = std::str::from_utf8(&input[start..self.position])
            .map_err(|_| self.error("invalid number"))?;
        Ok((digits, is_float))
    }

    fn skip_digits(&mut self) -> usize {
        let start = self.position;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.position += 1;
        }
        self.position - start
    }
}
