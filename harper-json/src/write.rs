//! Writing values, as JSON text or as a [`Value`].

use std::fmt::{Display, Write};

use crate::value::{Map, Number, Value};

/// A type that can be written as JSON.
pub trait Serialize {
    /// Write exactly one value.
    fn serialize(&self, writer: &mut Writer);
}

/// Takes one JSON value from a [`Serialize`] type.
pub struct Writer {
    sink: Sink,
    /// Members that the next object gets before its own.
    tags: Vec<(&'static str, &'static str)>,
}

enum Sink {
    Text {
        text: String,
        /// The number of arrays and objects around the current place, when each item goes on a
        /// line of its own.
        indent: Option<usize>,
    },
    Tree(Vec<Open>),
}

/// An array or object that is not finished, or the finished value.
enum Open {
    Array(Vec<Value>),
    Object(Map<String, Value>, Option<String>),
    Done(Value),
}

impl Writer {
    pub(crate) fn compact() -> Self {
        Self::new(Sink::Text {
            text: String::with_capacity(128),
            indent: None,
        })
    }

    pub(crate) fn pretty() -> Self {
        Self::new(Sink::Text {
            text: String::with_capacity(128),
            indent: Some(0),
        })
    }

    pub(crate) fn tree() -> Self {
        Self::new(Sink::Tree(Vec::new()))
    }

    fn new(sink: Sink) -> Self {
        Self {
            sink,
            tags: Vec::new(),
        }
    }

    pub(crate) fn into_text(self) -> String {
        match self.sink {
            Sink::Text { text, .. } => text,
            Sink::Tree(_) => unreachable!("this writer makes a value"),
        }
    }

    pub(crate) fn into_value(self) -> Value {
        match self.sink {
            Sink::Tree(mut open) => match open.pop() {
                Some(Open::Done(value)) => value,
                _ => Value::Null,
            },
            Sink::Text { .. } => unreachable!("this writer makes text"),
        }
    }

    /// Write a value that is one piece of text, and has this form in a tree.
    fn scalar(&mut self, written: impl Display, value: impl FnOnce() -> Value) {
        match &mut self.sink {
            Sink::Text { text, .. } => {
                write!(text, "{written}").expect("a string takes any text");
            }
            Sink::Tree(_) => self.place(value()),
        }
    }

    /// Put a finished value where it belongs in the tree.
    fn place(&mut self, value: Value) {
        let Sink::Tree(open) = &mut self.sink else {
            return;
        };
        match open.last_mut() {
            Some(Open::Array(items)) => items.push(value),
            Some(Open::Object(members, key)) => {
                members.insert(key.take().unwrap_or_default(), value);
            }
            _ => open.push(Open::Done(value)),
        }
    }

    pub fn null(&mut self) {
        self.scalar("null", || Value::Null);
    }

    pub fn boolean(&mut self, value: bool) {
        self.scalar(value, || Value::Bool(value));
    }

    pub fn number(&mut self, value: impl Into<Number>) {
        let value = value.into();
        self.scalar(value, || Value::Number(value));
    }

    /// Write a float with the fewest digits that read back as the same value, or null for one that
    /// is not finite.
    pub fn float(&mut self, value: f64) {
        match Number::from_f64(value) {
            Some(number) => self.number(number),
            None => self.null(),
        }
    }

    /// The same as [`Self::float`]. The fewest digits are fewer for an `f32`.
    pub fn float32(&mut self, value: f32) {
        if value.is_finite() {
            self.scalar(format_args!("{value:?}"), || Value::from(value));
        } else {
            self.null();
        }
    }

    pub fn string(&mut self, value: &str) {
        match &mut self.sink {
            Sink::Text { text, .. } => escape_into(text, value),
            Sink::Tree(_) => self.place(Value::String(value.to_owned())),
        }
    }

    pub fn array<T: Serialize>(&mut self, items: impl IntoIterator<Item = T>) {
        self.open('[', || Open::Array(Vec::new()));
        let mut is_first = true;
        for item in items {
            self.next_item(is_first);
            item.serialize(self);
            is_first = false;
        }
        self.close(']', !is_first);
    }

    /// Start an object.
    pub fn object(&mut self) -> ObjectWriter<'_> {
        self.open('{', || Open::Object(Map::new(), None));
        let tags = std::mem::take(&mut self.tags);
        let mut object = ObjectWriter {
            writer: self,
            is_empty: true,
        };
        for (key, name) in tags {
            object.field(key, name);
        }
        object
    }

    /// Write a variant of an enum that has no content: its name.
    pub fn variant(&mut self, name: &str) {
        if self.tags.is_empty() {
            self.string(name);
        } else {
            // The members that wait for an object need one here.
            self.variant_with(name, Self::null);
        }
    }

    /// Write a variant of an enum as an object of its name and its content.
    pub fn variant_with(&mut self, name: &str, content: impl FnOnce(&mut Self)) {
        let mut object = self.object();
        object.field_with(name, content);
        object.end();
    }

    /// Write a variant of an enum as its content, which has to be an object and gets the member
    /// `tag: name` before its own.
    pub fn tagged(
        &mut self,
        tag: &'static str,
        name: &'static str,
        content: impl FnOnce(&mut Self),
    ) {
        self.tags.push((tag, name));
        content(self);
        assert!(
            self.tags.is_empty(),
            "the content of {name} is not an object"
        );
    }

    fn open(&mut self, bracket: char, open: impl FnOnce() -> Open) {
        match &mut self.sink {
            Sink::Text { text, indent } => {
                text.push(bracket);
                if let Some(indent) = indent {
                    *indent += 1;
                }
            }
            Sink::Tree(tree) => tree.push(open()),
        }
    }

    /// Go to the place of the next item.
    fn next_item(&mut self, is_first: bool) {
        if let Sink::Text { text, indent } = &mut self.sink {
            if !is_first {
                text.push(',');
            }
            new_line(text, *indent);
        }
    }

    fn key(&mut self, key: &str) {
        match &mut self.sink {
            Sink::Text { text, indent } => {
                escape_into(text, key);
                text.push_str(if indent.is_some() { ": " } else { ":" });
            }
            Sink::Tree(open) => {
                if let Some(Open::Object(_, next)) = open.last_mut() {
                    *next = Some(key.to_owned());
                }
            }
        }
    }

    fn close(&mut self, bracket: char, had_items: bool) {
        match &mut self.sink {
            Sink::Text { text, indent } => {
                if let Some(indent) = indent {
                    *indent -= 1;
                }
                if had_items {
                    new_line(text, *indent);
                }
                text.push(bracket);
            }
            Sink::Tree(open) => {
                let value = match open.pop() {
                    Some(Open::Array(items)) => Value::Array(items),
                    Some(Open::Object(members, _)) => Value::Object(members),
                    _ => unreachable!("only what was opened is closed"),
                };
                self.place(value);
            }
        }
    }
}

fn new_line(text: &mut String, indent: Option<usize>) {
    if let Some(indent) = indent {
        text.push('\n');
        text.extend(std::iter::repeat_n("  ", indent));
    }
}

/// Writes the members of an object. Call [`Self::end`] after the last one.
pub struct ObjectWriter<'a> {
    writer: &'a mut Writer,
    is_empty: bool,
}

impl ObjectWriter<'_> {
    pub fn field<T: Serialize + ?Sized>(&mut self, key: &str, value: &T) {
        self.field_with(key, |writer| value.serialize(writer));
    }

    /// Write a member whose value is written by a function.
    pub fn field_with(&mut self, key: &str, value: impl FnOnce(&mut Writer)) {
        self.writer.next_item(self.is_empty);
        self.is_empty = false;
        self.writer.key(key);
        value(self.writer);
    }

    pub fn end(self) {
        self.writer.close('}', !self.is_empty);
    }
}

/// Writes a JSON string, with quotes, backslashes and control characters escaped.
fn escape_into(out: &mut String, value: &str) {
    out.push('"');
    let mut written = 0;
    for (index, byte) in value.bytes().enumerate() {
        let escape = match byte {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            0x08 => "\\b",
            0x0c => "\\f",
            0..=0x1f => "",
            _ => continue,
        };
        out.push_str(&value[written..index]);
        if escape.is_empty() {
            write!(out, "\\u{byte:04x}").expect("a string takes any text");
        } else {
            out.push_str(escape);
        }
        written = index + 1;
    }
    out.push_str(&value[written..]);
    out.push('"');
}
