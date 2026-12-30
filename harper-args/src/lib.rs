//! Reads the command line of Harper's programs.
//!
//! The fields of a struct are the arguments, and their comments are the help:
//!
//! ```
//! use harper_args::Arguments;
//!
//! /// Copy a file.
//! #[derive(Arguments)]
//! struct Copy {
//!     /// The file to copy.
//!     from: std::path::PathBuf,
//!     /// How many times to copy it.
//!     #[arg(short, long, default = "1")]
//!     times: u32,
//!     /// Say what is done.
//!     #[arg(short, long)]
//!     verbose: bool,
//! }
//!
//! let copy = Copy::read_from(["-vt3", "notes.md"]).unwrap();
//! assert_eq!(copy.from.to_str(), Some("notes.md"));
//! assert_eq!((copy.times, copy.verbose), (3, true));
//! ```
//!
//! A field with `short` or `long` is an option, and any other field is a value at its place. A
//! `bool` is an option without a value, `Option<T>` can be left out, `Vec<T>` can be given several
//! times, and any other type has to be given unless it has a `default`. These can be added:
//!
//! - `short = "o"` gives an option another letter than the first one of its name.
//! - `required` refuses a `Vec<T>` without a value.
//! - `delimiter = ","` divides one value into several.
//! - `conflicts_with = "other"` refuses the option together with the field `other`.
//! - `command` makes the field an enum, whose variants are commands with arguments of their own.
//!   The options outside of the enum can also stand after the command.

// The derives name this crate, also in its own tests.
#[cfg(test)]
extern crate self as harper_args;

mod help;
mod value;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::process;

pub use harper_derive::{Arguments, Value};
pub use value::{Value, text};

/// The arguments of a program or of its commands. Derive this instead of implementing it.
pub trait Arguments: Sized {
    /// Add what there is to a command.
    fn describe(command: &mut Command);

    /// Take the values out of what was given.
    fn take(given: &mut Given) -> Result<Self, String>;

    /// Read the command line of this program. When it is wrong, or asks for the help or the
    /// version, this prints an answer and ends the program.
    fn parse() -> Self {
        Self::parse_with_order().0
    }

    /// Read the command line and retain the order in which values were supplied.
    fn parse_with_order() -> (Self, Vec<&'static str>) {
        match Self::read_from_with_order(std::env::args_os().skip(1)) {
            Ok(arguments) => arguments,
            Err(Stop::Answer(text)) => {
                println!("{text}");
                process::exit(0)
            }
            Err(Stop::Wrong(text)) => {
                eprintln!("{text}");
                process::exit(2)
            }
        }
    }

    /// Read the arguments that come after the name of the program.
    fn read_from<T: Into<OsString>>(arguments: impl IntoIterator<Item = T>) -> Result<Self, Stop> {
        Self::read_from_with_order(arguments).map(|(arguments, _)| arguments)
    }

    /// Read arguments and return the field name for each supplied value in source order.
    fn read_from_with_order<T: Into<OsString>>(
        arguments: impl IntoIterator<Item = T>,
    ) -> Result<(Self, Vec<&'static str>), Stop> {
        let mut program = Command::default();
        Self::describe(&mut program);

        let mut given = read(&program, arguments.into_iter().map(Into::into))?;
        let order = given.order.clone();
        let arguments =
            Self::take(&mut given).map_err(|what| wrong(&program, given.command, &what))?;
        Ok((arguments, order))
    }
}

/// Why there is nothing to do for the program.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// The help or the version, which was asked for.
    Answer(String),
    /// What is wrong.
    Wrong(String),
}

/// A program, or one of its commands.
#[derive(Default)]
pub struct Command {
    pub name: String,
    pub version: &'static str,
    pub help: &'static str,
    pub arguments: Vec<Argument>,
    pub commands: Vec<Command>,
}

pub struct Argument {
    /// The name of the field.
    pub name: &'static str,
    pub help: &'static str,
    pub short: Option<char>,
    pub long: bool,
    pub takes: Takes,
    pub is_required: bool,
    pub default: Option<OsString>,
    pub delimiter: Option<&'static str>,
    pub conflicts_with: Option<&'static str>,
    pub choices: &'static [(&'static str, &'static str)],
}

/// How many values an argument has.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// None. This is an option that is there or not.
    Nothing,
    One,
    Several,
}

/// The values that were given for every argument, by the name of its field.
#[derive(Default)]
pub struct Given {
    command: Option<usize>,
    values: BTreeMap<&'static str, Vec<OsString>>,
    order: Vec<&'static str>,
}

impl Given {
    /// The number of the command, which is always given if there is one.
    pub fn command(&self) -> usize {
        self.command.unwrap_or_default()
    }

    pub fn flag(&mut self, name: &str) -> bool {
        self.values.remove(name).is_some()
    }

    pub fn several<T: Value>(&mut self, name: &str) -> Result<Vec<T>, String> {
        let read = |text: OsString| {
            T::read(&text).map_err(|error| {
                let field = name.replace('_', "-");
                format!("invalid value {text:?} for `{field}`: {error}")
            })
        };
        let given = self.values.remove(name).unwrap_or_default();
        given.into_iter().map(read).collect()
    }

    pub fn one<T: Value>(&mut self, name: &str) -> Result<Option<T>, String> {
        self.several(name).map(|mut values| values.pop())
    }

    /// The value of an argument that is always given.
    pub fn required<T: Value>(&mut self, name: &str) -> Result<T, String> {
        self.one(name)?
            .ok_or_else(|| format!("`{name}` is missing"))
    }
}

impl Command {
    fn command(&self, name: &OsStr) -> Option<usize> {
        self.commands
            .iter()
            .position(|command| *command.name == *name)
    }
}

/// Find out which argument every part of the command line belongs to.
fn read(program: &Command, words: impl Iterator<Item = OsString>) -> Result<Given, Stop> {
    let mut words = words.peekable();
    let mut given = Given::default();
    let mut only_values = false;

    while let Some(word) = words.next() {
        let current = given.command.map_or(program, |i| &program.commands[i]);
        let wrong = |what: &str| Err(wrong(program, given.command, what));
        let find = |fits: &dyn Fn(&Argument) -> bool| {
            let outer = program.arguments.iter();
            current.arguments.iter().chain(outer).find(|a| fits(a))
        };

        // An option starts with a hyphen, and a value that does so has to be one of an option.
        let option = word
            .to_str()
            .filter(|text| !only_values && text.len() > 1)
            .and_then(|text| text.strip_prefix('-'));
        let Some(option) = option else {
            if !current.commands.is_empty() {
                if word == "help" {
                    return Err(match words.next() {
                        None => Stop::Answer(help::of(program, None)),
                        Some(name) => match program.command(&name) {
                            Some(command) => Stop::Answer(help::of(program, Some(command))),
                            None => return wrong(&format!("there is no command {name:?}")),
                        },
                    });
                }
                match program.command(&word) {
                    Some(command) => given.command = Some(command),
                    None => return wrong(&format!("there is no command {word:?}")),
                }
                continue;
            }

            let is_free = |a: &Argument| {
                !a.is_option() && (a.takes == Takes::Several || !given.values.contains_key(a.name))
            };
            match find(&is_free) {
                Some(argument) => {
                    given.values.entry(argument.name).or_default().push(word);
                    given.order.push(argument.name);
                }
                None => return wrong(&format!("unexpected value {word:?}")),
            }
            continue;
        };

        if option == "-" {
            only_values = true;
            continue;
        }

        // One option by its name, or several by their letters, of which the last can have a value.
        let mut rest = option;
        loop {
            let (written, argument, value) = if let Some(long) = option.strip_prefix('-') {
                rest = "";
                let (name, value) = match long.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None => (long, None),
                };
                let argument = find(&|a| a.long && a.name.replace('_', "-") == name);
                (format!("--{name}"), argument, value)
            } else {
                let mut letters = rest.chars();
                let Some(letter) = letters.next() else { break };
                rest = letters.as_str();
                let argument = find(&|a| a.short == Some(letter));
                let value = (!rest.is_empty()).then(|| rest.strip_prefix('=').unwrap_or(rest));
                (format!("-{letter}"), argument, value)
            };

            let Some(argument) = argument else {
                return match written.as_str() {
                    "-h" | "--help" => Err(Stop::Answer(help::of(program, given.command))),
                    "-V" | "--version" => Err(Stop::Answer(format!(
                        "{} {}",
                        program.name, program.version
                    ))),
                    _ => wrong(&format!("there is no option `{written}`")),
                };
            };

            let is_repeated = given.values.contains_key(argument.name);
            if is_repeated && argument.takes != Takes::Several {
                return wrong(&format!("`{written}` is given more than once"));
            }

            if argument.takes == Takes::Nothing {
                if option.starts_with('-') && value.is_some() {
                    return wrong(&format!("`{written}` does not take a value"));
                }
                given.values.insert(argument.name, Vec::new());
            } else {
                let next = |word: &OsString| {
                    let bytes = word.as_encoded_bytes();
                    bytes.len() < 2 || bytes[0] != b'-'
                };
                let value = match value {
                    Some(value) => value.into(),
                    None => match words.next_if(next) {
                        Some(value) => value,
                        None => return wrong(&format!("`{written}` needs a value")),
                    },
                };
                let values = given.values.entry(argument.name).or_default();
                let before = values.len();
                match (argument.delimiter, value.to_str()) {
                    (Some(delimiter), Some(text)) => {
                        values.extend(text.split(delimiter).map(Into::into));
                    }
                    _ => values.push(value),
                }
                given
                    .order
                    .extend(std::iter::repeat_n(argument.name, values.len() - before));
                rest = "";
            }

            if rest.is_empty() {
                break;
            }
        }
    }

    complete(program, &mut given)?;
    Ok(given)
}

/// Fill in the defaults, and check that nothing is missing.
fn complete(program: &Command, given: &mut Given) -> Result<(), Stop> {
    let current = match given.command {
        Some(i) => &program.commands[i],
        None if program.commands.is_empty() => program,
        None => return Err(Stop::Wrong(help::of(program, None))),
    };

    for argument in program.arguments.iter().chain(&current.arguments) {
        let is_given = given.values.contains_key(argument.name);
        let what = match argument.conflicts_with {
            Some(other) if is_given && given.values.contains_key(other) => {
                let (name, other) = (argument.name.replace('_', "-"), other.replace('_', "-"));
                format!("`--{name}` cannot be used with `--{other}`")
            }
            _ if argument.is_required && !is_given => {
                format!("{} is missing", argument.usage())
            }
            _ => continue,
        };
        return Err(wrong(program, given.command, &what));
    }

    for argument in program.arguments.iter().chain(&current.arguments) {
        if let Some(default) = &argument.default {
            given
                .values
                .entry(argument.name)
                .or_insert_with(|| vec![default.clone()]);
        }
    }

    Ok(())
}

fn wrong(program: &Command, command: Option<usize>, what: &str) -> Stop {
    Stop::Wrong(format!(
        "error: {what}\n\n{}\n\nFor more information, try `--help`.",
        help::usage(program, command)
    ))
}

#[cfg(test)]
mod tests;
