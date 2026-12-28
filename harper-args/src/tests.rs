use std::path::PathBuf;

use crate::{Arguments, Stop, Value};

/// Check texts.
#[derive(Arguments, Debug, PartialEq)]
struct Program {
    /// Print no colors.
    #[arg(long)]
    no_color: bool,
    #[arg(command)]
    command: Work,
}

#[derive(Arguments, Debug, PartialEq)]
enum Work {
    /// Check files.
    ///
    /// Reads the standard input when there are no files.
    CheckFiles {
        /// The files to check, which can also be folders whose files are all checked, one after the
        /// other.
        files: Vec<PathBuf>,
        /// Only count.
        #[arg(short, long, conflicts_with = "format")]
        count: bool,
        /// The rules to use.
        #[arg(long, delimiter = ",")]
        only: Option<Vec<String>>,
        #[arg(short, long, default = "us")]
        dialect: String,
        #[arg(short = "o", long, default = "short")]
        format: Format,
        #[arg(long)]
        packs: Vec<String>,
    },
    /// Rename a flag.
    Rename {
        old: String,
        new: String,
        times: Option<u32>,
    },
    /// Join files.
    Join {
        into: PathBuf,
        #[arg(required)]
        files: Vec<PathBuf>,
    },
    Words,
}

#[derive(Clone, Copy, Debug, PartialEq, Value)]
enum Format {
    /// One line for each.
    Short,
    LongLines,
}

fn read(line: &str) -> Result<Program, Stop> {
    Program::read_from(line.split_whitespace())
}

fn check(
    line: &str,
) -> (
    Vec<PathBuf>,
    bool,
    Option<Vec<String>>,
    String,
    Format,
    Vec<String>,
) {
    match read(line) {
        Ok(Program {
            command:
                Work::CheckFiles {
                    files,
                    count,
                    only,
                    dialect,
                    format,
                    packs,
                },
            ..
        }) => (files, count, only, dialect, format, packs),
        other => panic!("{line}: {other:?}"),
    }
}

fn answer(line: &str) -> String {
    match read(line) {
        Err(Stop::Answer(text)) => text,
        other => panic!("{line}: {other:?}"),
    }
}

fn wrong(line: &str) -> String {
    match read(line) {
        Err(Stop::Wrong(text)) => text.lines().next().unwrap().to_owned(),
        other => panic!("{line}: {other:?}"),
    }
}

#[test]
fn values_and_options() {
    let (files, count, only, dialect, format, packs) = check("check-files");
    assert_eq!((files.len(), count, only, packs.len()), (0, false, None, 0));
    assert_eq!((dialect.as_str(), format), ("us", Format::Short));

    let line =
        "check-files a.md --only One,Two -d uk b.md --format=long-lines --packs p --packs=q -";
    let (files, count, only, dialect, format, packs) = check(line);
    assert_eq!(files, ["a.md", "b.md", "-"].map(PathBuf::from));
    assert!(!count);
    assert_eq!(only.unwrap(), ["One", "Two"]);
    assert_eq!((dialect.as_str(), format), ("uk", Format::LongLines));
    assert_eq!(packs, ["p", "q"]);
}

#[test]
fn letters_together() {
    for line in [
        "check-files -cd uk",
        "check-files -cduk",
        "check-files -c -d=uk",
    ] {
        let (_, count, _, dialect, ..) = check(line);
        assert_eq!((count, dialect.as_str()), (true, "uk"), "{line}");
    }
}

#[test]
fn two_hyphens_end_the_options() {
    let (files, count, ..) = check("check-files -c -- -c --dialect help");
    assert!(count);
    assert_eq!(files, ["-c", "--dialect", "help"].map(PathBuf::from));
}

#[test]
fn outer_options_stand_anywhere() {
    for line in ["--no-color words", "words --no-color"] {
        let program = read(line).unwrap();
        assert!(program.no_color, "{line}");
        assert_eq!(program.command, Work::Words);
    }
    assert!(!read("words").unwrap().no_color);
}

#[test]
fn optional_values_come_last() {
    let renamed = |times| Work::Rename {
        old: "a".into(),
        new: "b".into(),
        times,
    };
    assert_eq!(read("rename a b").unwrap().command, renamed(None));
    assert_eq!(read("rename a b 3").unwrap().command, renamed(Some(3)));

    let joined = Work::Join {
        into: "a".into(),
        files: vec!["b".into(), "c".into()],
    };
    assert_eq!(read("join a b c").unwrap().command, joined);
}

#[test]
fn says_what_is_wrong() {
    for (line, what) in [
        ("fix", "there is no command \"fix\""),
        ("help fix", "there is no command \"fix\""),
        ("words a", "unexpected value \"a\""),
        ("words --count", "there is no option `--count`"),
        ("words -x", "there is no option `-x`"),
        ("--count words", "there is no option `--count`"),
        ("check-files --dialect", "`--dialect` needs a value"),
        ("check-files -d -c", "`-d` needs a value"),
        ("check-files --count=1", "`--count` does not take a value"),
        ("check-files -cc", "`-c` is given more than once"),
        ("check-files -d a -d b", "`-d` is given more than once"),
        (
            "check-files --count -o short",
            "`--count` cannot be used with `--format`",
        ),
        (
            "check-files -o long",
            "invalid value \"long\" for `format`: this has to be one of short, long-lines",
        ),
        ("rename a", "<NEW> is missing"),
        ("join", "<INTO> is missing"),
        ("join a", "<FILES>... is missing"),
        (
            "rename a b c",
            "invalid value \"c\" for `times`: invalid digit found in string",
        ),
    ] {
        assert_eq!(wrong(line), format!("error: {what}"), "{line}");
    }

    // Without a command, there is nothing to do but to say which there are.
    assert_eq!(read(""), Err(Stop::Wrong(answer("--help"))));
}

#[test]
fn help() {
    assert_eq!(
        answer("help"),
        "\
Check texts.

Usage: harper-args [OPTIONS] <COMMAND>

Commands:
  check-files  Check files.

               Reads the standard input when there are no files.
  rename       Rename a flag.
  join         Join files.
  words
  help         Print this, or the help of a command.

Options:
      --no-color  Print no colors.
  -h, --help      Print help.
  -V, --version   Print the version."
    );

    let of_check = answer("check-files -h");
    assert_eq!(answer("help check-files"), of_check);
    assert_eq!(answer("check-files a.md --help"), of_check);
    assert_eq!(
        of_check,
        "\
Check files.

Reads the standard input when there are no files.

Usage: harper-args check-files [OPTIONS] [FILES]...

Arguments:
  [FILES]...  The files to check, which can also be folders whose files are all checked, one after
              the other.

Options:
  -c, --count              Only count.
      --only <ONLY>        The rules to use.
  -d, --dialect <DIALECT>  [default: us]
  -o, --format <FORMAT>    [default: short]
                           Possible values:
                           - short: One line for each.
                           - long-lines
      --packs <PACKS>
      --no-color           Print no colors.
  -h, --help               Print help.
  -V, --version            Print the version."
    );

    let version = concat!("harper-args ", env!("CARGO_PKG_VERSION"));
    assert_eq!(answer("--version"), version);
    assert_eq!(answer("words -V"), version);
}
