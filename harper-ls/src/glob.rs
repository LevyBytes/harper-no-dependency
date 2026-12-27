//! Glob patterns for paths.
//!
//! - `?` stands for any character, and `*` for any number of them, `/` included.
//! - `**` in the place of a folder's name stands for any number of folders, or none. `**/` alone
//!   stands for any path.
//! - `[ab]` and `[a-z]` stand for one of these characters, and `[!ab]` for any other one.
//! - `{a,b}` stands for `a` or `b`, which are patterns themselves.
//! - A backslash takes the special meaning from the character after it. On Windows it is a
//!   separator instead, in patterns and in paths. Inside `[]` it is an ordinary character.
//!
//! A pattern has to match the whole path.

use std::path::{Path, is_separator};
use std::str::Chars;

use harper_error::{Result, message};

/// Patterns that a path matches when it matches one of them.
#[derive(Debug, Clone, Default)]
pub struct GlobSet {
    globs: Vec<Glob>,
}

impl GlobSet {
    pub fn add(&mut self, pattern: &str) -> Result<()> {
        let glob = Glob::new(pattern, is_separator('\\'))
            .map_err(|problem| message!("The glob pattern \"{pattern}\" is invalid: {problem}."))?;
        self.globs.push(glob);
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.globs.is_empty()
    }

    pub fn is_match(&self, path: impl AsRef<Path>) -> bool {
        let path = path.as_ref().to_string_lossy();
        self.globs.iter().any(|glob| glob.is_match(&path))
    }
}

/// A pattern as an automaton, which can be in several of its steps at once. That way the time to
/// match a path grows only with the lengths of the path and of the pattern.
#[derive(Debug, Clone)]
struct Glob {
    steps: Vec<Step>,
    backslash_separates: bool,
}

#[derive(Debug, Clone)]
enum Step {
    /// Takes a character and goes on to the next step.
    Take(Class),
    /// Takes any number of characters before it goes on to the next step.
    TakeAll,
    /// Goes on to each of these steps.
    Fork(Vec<usize>),
}

/// A set of characters.
#[derive(Debug, Clone)]
struct Class {
    /// The first and the last character of each range.
    ranges: Vec<(char, char)>,
    /// Whether the set holds the characters that are not in the ranges.
    is_negated: bool,
}

/// A `{` whose `}` is still to come.
struct Group {
    /// The step that will fork to the alternatives.
    fork: usize,
    /// The first step of each alternative.
    starts: Vec<usize>,
    /// The last step of each alternative, which will go on after the group.
    ends: Vec<usize>,
}

impl Glob {
    fn new(pattern: &str, backslash_separates: bool) -> Result<Self, &'static str> {
        let separates = |c: char| c == '/' || (backslash_separates && c == '\\');
        let mut chars = pattern.chars();

        // Patterns of nothing but `**/` stand for any path, also for one with no separator.
        let mut rest = pattern;
        while let Some(after) = rest.strip_prefix("**") {
            rest = after.strip_prefix(separates).unwrap_or(after);
            if rest.is_empty() {
                return Ok(Self {
                    steps: vec![Step::TakeAll],
                    backslash_separates,
                });
            }
            if rest.len() == after.len() {
                break;
            }
        }

        let mut steps: Vec<Step> = Vec::new();
        let mut groups: Vec<Group> = Vec::new();
        // Whether the next character is the first one of a name.
        let mut starts_name = true;

        while let Some(c) = chars.next() {
            let is_first = starts_name;
            starts_name = false;

            match c {
                '?' => steps.push(Step::Take(Class::any())),
                '*' if is_first
                    && let Some(rest) = chars.as_str().strip_prefix('*')
                    && let Some(rest) = rest.strip_prefix(separates) =>
                {
                    // Skips the next two steps, or takes any folders up to a slash.
                    let next = steps.len() + 1;
                    steps.push(Step::Fork(vec![next, next + 2]));
                    steps.push(Step::TakeAll);
                    steps.push(Step::Take(Class::one('/')));
                    chars = rest.chars();
                    starts_name = true;
                }
                '*' => steps.push(Step::TakeAll),
                '[' => steps.push(Step::Take(Class::parse(&mut chars)?)),
                '{' => {
                    groups.push(Group {
                        fork: steps.len(),
                        starts: vec![steps.len() + 1],
                        ends: Vec::new(),
                    });
                    steps.push(Step::Fork(Vec::new()));
                    // In a group, `**/` does not need a separator before it.
                    starts_name = true;
                }
                ',' if !groups.is_empty() => {
                    if let Some(group) = groups.last_mut() {
                        group.end_alternative(&mut steps);
                        group.starts.push(steps.len());
                        starts_name = true;
                    }
                }
                '}' => {
                    let mut group = groups.pop().ok_or("a `}` comes without a `{` before it")?;
                    group.end_alternative(&mut steps);
                    group.close(&mut steps);
                }
                _ => {
                    let literal = if separates(c) {
                        '/'
                    } else if c == '\\' {
                        chars
                            .next()
                            .ok_or("nothing comes after its last backslash")?
                    } else {
                        c
                    };
                    steps.push(Step::Take(Class::one(literal)));
                    starts_name = literal == '/';
                }
            }
        }

        if !groups.is_empty() {
            return Err("a `{` is never closed");
        }
        Ok(Self {
            steps,
            backslash_separates,
        })
    }

    fn is_match(&self, path: &str) -> bool {
        let path = with_slashes(path, self.backslash_separates);

        // For each step whether the automaton is there, and at last whether it is past them all.
        let end = self.steps.len();
        let mut current = vec![false; end + 1];
        self.go_to(0, &mut current);

        for c in path.chars() {
            let mut next = vec![false; end + 1];

            for (place, step) in self.steps.iter().enumerate() {
                if !current[place] {
                    continue;
                }
                match step {
                    Step::Take(class) if class.contains(c) => self.go_to(place + 1, &mut next),
                    Step::TakeAll => self.go_to(place, &mut next),
                    Step::Take(_) | Step::Fork(_) => {}
                }
            }

            current = next;
        }

        current[end]
    }

    /// Marks a step, and all those that follow from it before another character is taken.
    fn go_to(&self, place: usize, places: &mut [bool]) {
        let mut waiting = vec![place];

        while let Some(place) = waiting.pop() {
            if places[place] {
                continue;
            }
            places[place] = true;

            match self.steps.get(place) {
                Some(Step::TakeAll) => waiting.push(place + 1),
                Some(Step::Fork(targets)) => waiting.extend(targets),
                Some(Step::Take(_)) | None => {}
            }
        }
    }
}

impl Class {
    fn one(c: char) -> Self {
        Self {
            ranges: vec![(c, c)],
            is_negated: false,
        }
    }

    fn any() -> Self {
        Self {
            ranges: Vec::new(),
            is_negated: true,
        }
    }

    fn contains(&self, c: char) -> bool {
        let is_in_range = self
            .ranges
            .iter()
            .any(|(first, last)| (first..=last).contains(&&c));

        is_in_range != self.is_negated
    }

    /// Reads the rest of a class after its `[`.
    fn parse(chars: &mut Chars<'_>) -> Result<Self, &'static str> {
        let is_negated = chars.as_str().starts_with(['!', '^']);
        if is_negated {
            chars.next();
        }

        let mut ranges = Vec::new();
        loop {
            let first = chars.next().ok_or("a `[` is never closed")?;
            // As the first character, a `]` belongs to the class.
            if first == ']' && !ranges.is_empty() {
                return Ok(Self { ranges, is_negated });
            }

            // As the last character, a `-` does too.
            let mut ahead = chars.clone();
            let last = match (ahead.next(), ahead.next()) {
                (Some('-'), Some(last)) if last != ']' => {
                    *chars = ahead;
                    last
                }
                _ => first,
            };
            if last < first {
                return Err("a range in a class ends before it starts");
            }
            ranges.push((first, last));
        }
    }
}

impl Group {
    /// Ends the current alternative. An empty one does not count: `a{,b}` matches only `ab`.
    fn end_alternative(&mut self, steps: &mut Vec<Step>) {
        if self.starts.last() == Some(&steps.len()) {
            self.starts.pop();
        } else {
            self.ends.push(steps.len());
            steps.push(Step::Fork(Vec::new()));
        }
    }

    /// Connects the alternatives with the steps before and after the group.
    fn close(self, steps: &mut Vec<Step>) {
        if self.starts.is_empty() {
            steps.truncate(self.fork);
            return;
        }

        let after = steps.len();
        for end in self.ends {
            steps[end] = Step::Fork(vec![after]);
        }
        steps[self.fork] = Step::Fork(self.starts);
    }
}

fn with_slashes(text: &str, backslash_separates: bool) -> String {
    if backslash_separates {
        text.replace('\\', "/")
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Glob, GlobSet};

    /// Checks paths that a pattern matches and paths that it does not, where a backslash is not a
    /// separator.
    #[track_caller]
    fn check(pattern: &str, matched: &[&str], others: &[&str]) {
        let glob = Glob::new(pattern, false).unwrap();

        for path in matched {
            assert!(glob.is_match(path), "{pattern} does not match {path}");
        }
        for path in others {
            assert!(!glob.is_match(path), "{pattern} matches {path}");
        }
    }

    #[test]
    fn wildcards_match_separators() {
        check("*.rs", &["foo.rs", "foo/bar.rs", ".rs"], &["Cargo.toml"]);
        check("a?c", &["abc", "a/c", "aéc"], &["ac", "abbc"]);
        check("*", &["", "a", "a/b"], &[]);
        check("", &[""], &["a"]);
    }

    #[test]
    fn the_whole_path_has_to_match() {
        check("b", &["b"], &["a/b", "b/c", "B", "bb", ""]);
        check("a,b]", &["a,b]"], &["a", "b"]);
    }

    #[test]
    fn two_stars_match_folders() {
        check(
            "**/foo",
            &["foo", "bar/foo", "a/b/foo"],
            &["barfoo", "foo/a"],
        );
        check("foo/**", &["foo/a", "foo/a/b"], &["foo", "foobar"]);
        check(
            "a/**/b",
            &["a/b", "a/x/b", "a/x/y/b"],
            &["ab", "a/xb", "ax/b"],
        );
        check("a/**/**/b", &["a/b", "a/x/b"], &["ab"]);
        check("**", &["", "a", "a/b"], &[]);
        check("src/**/foo.rs", &["src/bar/baz/foo.rs"], &["src/bar.rs"]);
        check("**/", &["", "a", "a/", "a/b"], &[]);
        check("**/**/", &["", "a", "a/b"], &[]);
        check("a/**/", &["a/", "a/b/"], &["a", "a/b"]);
    }

    #[test]
    fn two_stars_in_a_name_are_two_stars() {
        check("a**b", &["ab", "axb", "a/x/b"], &["a"]);
        check("a**/b", &["a/b", "ax/b"], &["ab"]);
        check("**b", &["b", "a/b"], &["a"]);
        check("***/b", &["/b", "a/b"], &["b"]);
    }

    #[test]
    fn classes_match_one_character() {
        check("[ab]", &["a", "b"], &["c", "ab", ""]);
        check("[!ab]", &["c", "/", "é"], &["a", "b", ""]);
        check("[a-c]x", &["ax", "cx"], &["dx", "-x"]);
        check("[a-c0-9é]", &["b", "5", "é"], &["d", "-"]);
        check("[*]", &["*"], &["a"]);
        check("[{,}]", &["{", ",", "}"], &["a"]);
        // Characters that are special in a class only in some places.
        check("[a-]", &["a", "-"], &["b"]);
        check("[-a]", &["a", "-"], &["b"]);
        check("[]a]", &["]", "a"], &["b"]);
        check("[!]a]", &["b"], &["]", "a"]);
        check("[a!]", &["a", "!"], &["b"]);
    }

    #[test]
    fn braces_match_an_alternative() {
        check("*.{md,txt}", &["a.md", "a.txt"], &["a.", "a.md,txt"]);
        check("a{b,c,d}e", &["abe", "ace", "ade"], &["ae", "abce"]);
        check("{a,{b,c}d}", &["a", "bd", "cd"], &["b", "d", "ad"]);
        check("{*.md,b/**}", &["x.md", "b/x"], &["b", "x"]);
        check("{**/a,b}c", &["ac", "x/ac", "bc"], &["xac", "x/bc"]);
        check("a{[b,]}c", &["abc", "a,c"], &["ac"]);
        check("x{a,**/b}", &["xa", "xb", "x/b", "xy/b"], &["xyb"]);
        // Empty alternatives do not count.
        check("foo{,.txt}", &["foo.txt"], &["foo"]);
        check("a{}b", &["ab"], &["a", "b"]);
        check("a{{},b}", &["ab"], &["a"]);
    }

    #[test]
    fn a_backslash_escapes() {
        check(r"\*", &["*"], &["a", r"\*"]);
        check(r"\{a,b\}", &["{a,b}"], &["a", "b"]);
        check(r"\a\\", &[r"a\"], &["a"]);
        check(r"a\/**/b", &["a/b", "a/x/b"], &["ab"]);
    }

    #[test]
    fn a_backslash_separates_on_windows() {
        for pattern in [r"target\**\*.rs", "target/**/*.rs"] {
            let glob = Glob::new(pattern, true).unwrap();

            for path in [r"target\a.rs", r"target\debug\a.rs", "target/debug/a.rs"] {
                assert!(glob.is_match(path), "{pattern} does not match {path}");
            }
            assert!(!glob.is_match(r"targets\a.rs"));
        }

        assert!(Glob::new(r"a\*", true).unwrap().is_match("a/b"));
        assert!(!Glob::new(r"[a\]", true).unwrap().is_match(r"\"));
        assert!(Glob::new(r"[\-[]", true).is_err());
        assert!(Glob::new(r"a\", true).unwrap().is_match("a/"));
    }

    #[test]
    fn invalid_patterns_are_refused() {
        for (pattern, problem) in [
            ("[a", "a `[` is never closed"),
            ("[]", "a `[` is never closed"),
            ("[!]", "a `[` is never closed"),
            ("[z-a]", "a range in a class ends before it starts"),
            ("a}", "a `}` comes without a `{` before it"),
            ("{a}}", "a `}` comes without a `{` before it"),
            ("{a,b", "a `{` is never closed"),
            ("{a,{b}", "a `{` is never closed"),
            (r"a\", "nothing comes after its last backslash"),
        ] {
            assert_eq!(Glob::new(pattern, false).unwrap_err(), problem, "{pattern}");
        }
    }

    #[test]
    fn many_stars_take_little_time() {
        let pattern = "*a".repeat(200) + "b";
        let path = "a".repeat(2_000);
        check(&pattern, &[&format!("{path}b")], &[&path]);

        let pattern = "{a,a}".repeat(200);
        check(&pattern, &[&"a".repeat(200)], &[&"a".repeat(201)]);
    }

    #[test]
    fn a_set_matches_when_one_of_its_patterns_does() {
        let mut set = GlobSet::default();
        assert!(set.is_empty());
        assert!(!set.is_match("a.rs"));

        set.add("*.rs").unwrap();
        set.add("b/*").unwrap();
        assert!(!set.is_empty());
        assert!(set.is_match("a.rs"));
        assert!(set.is_match(Path::new("b").join("c")));
        assert!(!set.is_match("c.txt"));

        let error = set.add("[a").unwrap_err().to_string();
        assert!(error.contains("[a") && error.contains("never closed"));
    }
}
