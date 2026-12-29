//! Changes a text in place: the first suggestion of each lint for `harper-cli lint --fix`, and
//! the edits of `--unhaper`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use harper_core::{
    Document, Span,
    linting::{Lint, mark_cleanup::word_reach},
};
use harper_error::message;

use crate::lint_reporter::char_index_to_line_col;
use crate::unhaper::{Edit, Kind, Unhaper, edits};

/// How many stretches without a change the summary names.
const NAMED_STRETCHES: usize = 5;

/// What to do with a text.
pub struct FixOptions<'a> {
    /// Apply the first suggestion of each lint.
    pub fix: bool,
    /// `MarkWordChoice` is among the rules, so the summary says how far the changes reach.
    pub word_choice: bool,
    /// Make the edits of `--unhaper`.
    pub unhaper: Option<&'a Unhaper>,
    /// The same text read as Markdown, for a text without a file. `--unhaper` goes by it, so
    /// that code and headings stay as they are.
    pub as_markdown: Option<&'a Document>,
}

/// Puts what `write` writes in place of the content of a file.
///
/// The new content goes to a new file in the same folder, which then takes the place of the old
/// one. A write that fails leaves the file as it was. The file keeps its permissions, a link
/// stays a link to the file, and a file that is read-only is refused. On Linux it keeps its
/// access list too.
fn replace_file(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let path = std::fs::canonicalize(path)?;
    let permissions = std::fs::metadata(&path)?.permissions();
    if permissions.readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the file is read-only",
        ));
    }
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::other("the path names no file in a folder"));
    };

    // A name that no file has yet. `create_new` never opens a file that is there. Until the new
    // file has the permissions of the old one, only its owner can read it.
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut number = 0;
    let (temporary, mut file) = loop {
        let mut temporary_name = OsString::from(".");
        temporary_name.push(name);
        temporary_name.push(format!(".{}.{number}.tmp", std::process::id()));
        let temporary = folder.join(temporary_name);

        match options.open(&temporary) {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && number < 100 => {
                number += 1
            }
            Err(error) => return Err(error),
        }
    };

    // The closure owns the new file, so it is closed before it is moved or removed.
    let target = &path;
    let result = (move || {
        write(&mut file)?;
        // A folder can give its new files an access list of its own. The new file takes the
        // list of the old one, or none, before it takes its place.
        harper_os::copy_access_list(target, &file)?;
        file.set_permissions(permissions)?;
        file.sync_all()
    })()
    .and_then(|()| std::fs::rename(&temporary, &path));

    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// Writes the changed text back to its file, or returns it if it has none, and says on standard
/// error what was done. For `MarkWordChoice` and `--unhaper`, the summary also says how much of
/// the text the changes reach and names the longest stretches that they do not reach.
pub fn fix_one_input(
    shown_path: &str,
    file: Option<&Path>,
    document: &Document,
    named_lints: &BTreeMap<String, Vec<Lint>>,
    options: FixOptions,
) -> harper_error::Result<Option<String>> {
    let mut fixes: Vec<(&str, &Lint)> = named_lints
        .iter()
        .flat_map(|(rule, lints)| lints.iter().map(move |lint| (rule.as_str(), lint)))
        .filter(|(_, lint)| !lint.suggestions.is_empty())
        .collect();
    fixes.sort_by_key(|(_, lint)| (lint.span.start, lint.span.end));

    // Of fixes that overlap, the first one is applied.
    let mut applied: Vec<(&str, &Lint)> = Vec::new();
    for fix in fixes {
        if applied
            .last()
            .is_none_or(|(_, last)| last.span.end <= fix.1.span.start)
        {
            applied.push(fix);
        }
    }

    // The edits of `--unhaper` keep away from the fixes, so no two changes overlap.
    let read_for_edits = options.as_markdown.unwrap_or(document);
    let mut spans: Vec<Span<char>> = applied.iter().map(|(_, lint)| lint.span).collect();
    let edits = options
        .unhaper
        .map(|unhaper| edits(read_for_edits, &spans, unhaper))
        .unwrap_or_default();
    spans.extend(edits.iter().map(|edit| edit.span));

    let source = document.get_source();
    let mut fixed = source.to_vec();
    let mut changes: Vec<(Span<char>, Option<&Lint>, Option<&Edit>)> = applied
        .iter()
        .map(|(_, lint)| (lint.span, Some(*lint), None))
        .chain(edits.iter().map(|edit| (edit.span, None, Some(edit))))
        .collect();
    // From the end of the text to its start. Of two changes that start at one place, the one
    // that inserts there comes last, so the places of the other still hold.
    changes.sort_by_key(|(span, ..)| std::cmp::Reverse((span.start, span.end)));
    for (span, lint, edit) in changes {
        if let Some(lint) = lint {
            lint.suggestions[0].apply(span, &mut fixed);
        } else if let Some(edit) = edit {
            fixed.splice(span.start..span.end, edit.replacement.iter().copied());
        }
    }
    let fixed: String = fixed.into_iter().collect();

    let text_without_a_file = match file {
        Some(path) => {
            if !spans.is_empty() {
                replace_file(path, |file| file.write_all(fixed.as_bytes()))
                    .map_err(|error| message!("Failed to write {}: {error}", path.display()))?;
            }
            None
        }
        None => Some(fixed),
    };

    if options.fix {
        let mut by_rule: BTreeMap<&str, usize> = BTreeMap::new();
        for (rule, _) in &applied {
            *by_rule.entry(rule).or_default() += 1;
        }
        let rules: Vec<String> = by_rule
            .iter()
            .map(|(rule, count)| format!("{rule} {count}"))
            .collect();
        let detail = if rules.is_empty() {
            String::new()
        } else {
            format!(": {}", rules.join(", "))
        };
        eprintln!("{shown_path}: {} fixes applied{detail}", applied.len());
    }

    if options.unhaper.is_some() {
        let count = |kind: Kind| edits.iter().filter(|edit| edit.kind == kind).count();
        eprintln!(
            "{shown_path}: {} edits made by --unhaper: typos {}, slips {}, fillers {}, letters of another script {}",
            edits.len(),
            count(Kind::Typo),
            count(Kind::Slip),
            count(Kind::Filler),
            count(Kind::Lookalike)
        );
    }

    if options.word_choice || options.unhaper.is_some() {
        let reach = word_reach(read_for_edits, &spans);
        let percent = (reach.reached * 100).checked_div(reach.words).unwrap_or(0);
        eprintln!(
            "{shown_path}: the changes reach {} of {} words ({percent}%), counting the four tokens after each change. This is an estimate.",
            reach.reached, reach.words
        );

        for (span, words) in reach.untouched.iter().take(NAMED_STRETCHES) {
            let (line, column) = char_index_to_line_col(source, span.start);
            eprintln!("{shown_path}:{line}:{column}: {words} words in a row without a change");
        }
    }

    Ok(text_without_a_file)
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::path::Path;

    use super::replace_file;

    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn replaces_the_content_and_leaves_no_other_file() {
        let root = harper_tempdir::tempdir().unwrap();
        let file = root.path().join("note.md");
        std::fs::write(&file, "the old text, which is longer").unwrap();

        replace_file(&file, |out| out.write_all(b"the new text")).unwrap();

        assert_eq!(std::fs::read_to_string(&file).unwrap(), "the new text");
        assert_eq!(names_in(root.path()), ["note.md"]);
    }

    #[test]
    fn a_write_that_fails_leaves_the_file_as_it_was() {
        let root = harper_tempdir::tempdir().unwrap();
        let file = root.path().join("note.md");
        std::fs::write(&file, "the old text").unwrap();

        let result = replace_file(&file, |out| {
            out.write_all(b"the n")?;
            Err(io::Error::other("no room is left"))
        });

        assert_eq!(result.unwrap_err().to_string(), "no room is left");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "the old text");
        assert_eq!(names_in(root.path()), ["note.md"]);
    }

    #[test]
    fn a_read_only_file_is_refused() {
        let root = harper_tempdir::tempdir().unwrap();
        let file = root.path().join("note.md");
        std::fs::write(&file, "the old text").unwrap();
        let writable = std::fs::metadata(&file).unwrap().permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        std::fs::set_permissions(&file, read_only).unwrap();

        let result = replace_file(&file, |out| out.write_all(b"the new text"));
        // The folder of the test can only be removed with the file writable again.
        std::fs::set_permissions(&file, writable).unwrap();

        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "the old text");
        assert_eq!(names_in(root.path()), ["note.md"]);
    }

    #[cfg(unix)]
    #[test]
    fn the_new_file_is_private_while_it_is_written() {
        use std::os::unix::fs::PermissionsExt;

        let root = harper_tempdir::tempdir().unwrap();
        let file = root.path().join("note.md");
        std::fs::write(&file, "the old text").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();

        let mut mode_while_written = 0;
        replace_file(&file, |out| {
            mode_while_written = out.metadata()?.permissions().mode() & 0o777;
            out.write_all(b"the new text")
        })
        .unwrap();

        assert_eq!(mode_while_written, 0o600);
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }

    #[cfg(unix)]
    #[test]
    fn keeps_the_permissions_and_follows_a_link() {
        use std::os::unix::fs::PermissionsExt;

        let root = harper_tempdir::tempdir().unwrap();
        let file = root.path().join("note.md");
        let link = root.path().join("link.md");
        std::fs::write(&file, "the old text").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();

        replace_file(&link, |out| out.write_all(b"the new text")).unwrap();

        assert_eq!(std::fs::read_to_string(&file).unwrap(), "the new text");
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(names_in(root.path()), ["link.md", "note.md"]);
    }
}
