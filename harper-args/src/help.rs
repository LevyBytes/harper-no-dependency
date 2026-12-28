//! Writes the help.

use crate::{Argument, Command, Takes};

const WIDTH: usize = 100;
/// The widest that the names on the left can be before the text goes below them.
const NAMES: usize = 36;

impl Argument {
    pub(crate) fn is_option(&self) -> bool {
        self.long || self.short.is_some()
    }

    /// The argument as it is written on the command line, such as `--times <TIMES>` or `[FILES]...`.
    pub(crate) fn usage(&self) -> String {
        let value = self.name.to_uppercase();
        if self.is_option() {
            let name = match self.short {
                _ if self.long => format!("--{}", self.name.replace('_', "-")),
                Some(letter) => format!("-{letter}"),
                None => String::new(),
            };
            return match self.takes {
                Takes::Nothing => name,
                Takes::One | Takes::Several => format!("{name} <{value}>"),
            };
        }

        let value = if self.is_required {
            format!("<{value}>")
        } else {
            format!("[{value}]")
        };
        match self.takes {
            Takes::Several => value + "...",
            Takes::Nothing | Takes::One => value,
        }
    }
}

/// How to call the program or its command.
pub(crate) fn usage(program: &Command, command: Option<usize>) -> String {
    let current = command.map_or(program, |i| &program.commands[i]);

    let mut parts = vec![format!("Usage: {}", program.name)];
    if command.is_some() {
        parts.push(current.name.clone());
    }
    parts.push("[OPTIONS]".to_owned());
    let is_needed = |argument: &&Argument| argument.is_required || !argument.is_option();
    parts.extend(
        current
            .arguments
            .iter()
            .filter(is_needed)
            .map(Argument::usage),
    );
    if !current.commands.is_empty() {
        parts.push("<COMMAND>".to_owned());
    }
    parts.join(" ")
}

pub(crate) fn of(program: &Command, command: Option<usize>) -> String {
    let current = command.map_or(program, |i| &program.commands[i]);

    let mut out = String::new();
    if !current.help.is_empty() {
        for line in wrap(current.help, WIDTH) {
            out.push_str(&line);
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(&usage(program, command));

    let commands: Vec<_> = current
        .commands
        .iter()
        .map(|command| (command.name.clone(), command.help.to_owned()))
        .chain((!current.commands.is_empty()).then(|| {
            (
                "help".to_owned(),
                "Print this, or the help of a command.".to_owned(),
            )
        }))
        .collect();
    section(&mut out, "Commands", &commands);

    let outer = command.map(|_| &program.arguments).into_iter().flatten();
    let (options, values): (Vec<_>, Vec<_>) = current
        .arguments
        .iter()
        .chain(outer)
        .partition(|argument| argument.is_option());
    let values: Vec<_> = values.iter().map(|a| (a.usage(), describe(a))).collect();
    section(&mut out, "Arguments", &values);

    let mut options: Vec<_> = options
        .iter()
        .map(|a| {
            let letter = match a.short {
                Some(letter) if a.long => format!("-{letter}, "),
                Some(_) => String::new(),
                None => "    ".to_owned(),
            };
            (letter + &a.usage(), describe(a))
        })
        .collect();
    options.push(("-h, --help".to_owned(), "Print help.".to_owned()));
    options.push(("-V, --version".to_owned(), "Print the version.".to_owned()));
    section(&mut out, "Options", &options);

    out
}

/// The help of an argument, with its default and the values there are.
fn describe(argument: &Argument) -> String {
    let mut text = argument.help.to_owned();
    if let Some(default) = &argument.default {
        text += &format!("\n[default: {}]", default.display());
    }
    if !argument.choices.is_empty() {
        text += "\nPossible values:";
        for (name, help) in argument.choices {
            text += &format!("\n- {name}");
            if !help.trim().is_empty() {
                text += &format!(": {}", help.trim());
            }
        }
    }
    text
}

fn section(out: &mut String, title: &str, rows: &[(String, String)]) {
    if rows.is_empty() {
        return;
    }
    let widest = rows.iter().map(|(name, _)| name.chars().count());
    let width = widest.filter(|width| *width <= NAMES).max().unwrap_or(0) + 4;

    out.push_str("\n\n");
    out.push_str(title);
    out.push(':');
    for (name, text) in rows {
        out.push_str(&format!("\n  {name}"));
        let mut column = 2 + name.chars().count();
        for line in wrap(text, WIDTH - width) {
            if column >= width {
                out.push('\n');
                column = 0;
            }
            if !line.is_empty() {
                out.push_str(&" ".repeat(width - column));
                out.push_str(&line);
            }
            column = WIDTH;
        }
    }
}

/// Divide text into lines. A line that ends a sentence, or that starts with a mark, keeps its end,
/// and any other line is joined with the next.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut is_joined = false;

    for line in text.trim().lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['-', '[']) || !is_joined {
            lines.push(String::new());
        }
        for word in line.split_whitespace() {
            let last = lines.last_mut().expect("a line was added before");
            if last.is_empty() {
                last.push_str(word);
            } else if last.chars().count() + 1 + word.chars().count() <= width {
                last.push(' ');
                last.push_str(word);
            } else {
                lines.push(word.to_owned());
            }
        }
        is_joined = !line.is_empty() && !line.ends_with(['.', ':', ']']);
    }

    lines
}
