//! The files that keep what Harper knows about a single document, such as the words in its own
//! dictionary. harper-ls writes them and harper-cli reads them, so both take their names from here.

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

/// The name of the file about the document with this whole path, by the same conventions as
/// [Neovim's undo-files](https://neovim.io/doc/user/options.html#'undodir').
pub fn document_file_name(document: &Path) -> OsString {
    let mut name = OsString::new();

    for part in document.components() {
        if !matches!(part, Component::RootDir) {
            name.push(part);
            name.push("%");
        }
    }

    // A path starts with `C:` or `\\server\share` on Windows. Joined to a folder, a name that starts
    // like that would be a path of its own, outside of the folder.
    if cfg!(windows) {
        let name = name.to_string_lossy();
        return name.replace([':', '\\', '/'], "%").into();
    }

    name
}

/// The path to read the file with this name from. It is in `folder`, unless there is only a file
/// from an earlier version on Windows, which wrote it to another place.
pub fn existing_document_file(folder: &Path, name: &OsStr) -> PathBuf {
    let path = folder.join(name);

    if cfg!(windows) && !path.exists() {
        let former_path = folder.join(former_name(&name.to_string_lossy()));
        if former_path.exists() {
            return former_path;
        }
    }

    path
}

/// The name that earlier versions gave a document's file on Windows, from the name it has now. They
/// kept the colon after the drive's letter, and wrote `server:/share` for `\\server\share`.
fn former_name(name: &str) -> String {
    match name.strip_prefix("%%") {
        Some(network_path) => network_path.replacen('%', ":%", 1),
        None => name.replacen("%%", ":%", 1),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{document_file_name, existing_document_file, former_name};

    #[test]
    fn names_hold_the_whole_path() {
        let paths = if cfg!(windows) {
            [
                (r"C:\notes\a b.md", "C%%notes%a b.md%"),
                ("C:/notes/a b.md", "C%%notes%a b.md%"),
                (r"\\server\share\notes\a.md", "%%server%share%notes%a.md%"),
            ]
        } else {
            [
                ("/notes/a b.md", "notes%a b.md%"),
                ("/notes//./a b.md", "notes%a b.md%"),
                ("/c:/notes/a.md", "c:%notes%a.md%"),
            ]
        };

        for (path, name) in paths {
            assert_eq!(document_file_name(Path::new(path)), name);
            // None of them leaves the folder, and there is no file from an earlier version.
            let folder = Path::new("no such folder");
            assert_eq!(folder.join(name).parent(), Some(folder));
            assert_eq!(
                existing_document_file(folder, name.as_ref()),
                folder.join(name)
            );
        }
    }

    #[test]
    fn former_names_have_their_colon() {
        assert_eq!(former_name("d%%notes%a.md%"), "d:%notes%a.md%");
        assert_eq!(
            former_name("%%server%share%notes%a.md%"),
            "server:%share%notes%a.md%"
        );
        assert_eq!(former_name("home%me%a.md%"), "home%me%a.md%");
    }
}
