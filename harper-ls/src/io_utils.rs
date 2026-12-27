use harper_error::message;
use harper_os::document_file_name;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::lsp::types::Uri;

/// Whether `text` is the address of a web page. Any other address in a document, such as one that
/// starts with `file://`, could start a program when it is opened.
pub fn is_web_address(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

/// The path of the file in `folder` that keeps what Harper knows about a document.
pub fn document_file(folder: &Path, uri: &Uri) -> harper_error::Result<PathBuf> {
    Ok(folder.join(file_name(uri, &document_path(uri)?)))
}

/// The path to read the document's file from. This is [`document_file`], unless there is only a
/// file from an earlier version, which gave some documents another one.
pub fn existing_document_file(folder: &Path, uri: &Uri) -> harper_error::Result<PathBuf> {
    let document = document_path(uri)?;
    let path = harper_os::existing_document_file(folder, &file_name(uri, &document));

    // Outside Windows, earlier versions left the other computer's name out, so the file can also be
    // about the local document with the same path. If there is one, the file is its own.
    if !cfg!(windows) && uri.is_remote() && !path.exists() {
        let without_computer = document.components().skip(2);
        let local: PathBuf = std::iter::once(Component::RootDir)
            .chain(without_computer)
            .collect();
        let former_path = folder.join(document_file_name(&local));
        if former_path.exists() && !local.exists() {
            return Ok(former_path);
        }
    }

    Ok(path)
}

fn document_path(uri: &Uri) -> harper_error::Result<PathBuf> {
    // We assume that all URLs have a base.
    uri.to_file_path()
        .ok_or_else(|| message!("Unable to convert URI to file path."))
}

/// The name of the file about the document at a URI, which has this path.
fn file_name(uri: &Uri, document: &Path) -> OsString {
    let mut name = OsString::new();

    // On Windows, the path of a file on another computer starts with the two backslashes that
    // become this. Elsewhere, it would get the name of the local file `/server/share`.
    if !cfg!(windows) && uri.is_remote() {
        name.push("%%");
    }

    name.push(document_file_name(document));
    name
}

#[cfg(test)]
mod tests {
    use std::fs;

    use harper_tempdir::tempdir;

    use super::{document_file, existing_document_file, is_web_address};
    use crate::lsp::types::Uri;

    #[test]
    fn document_files_are_in_their_folder() {
        let folder = tempdir().unwrap();
        let folder = folder.path();

        for (uri, on_windows, elsewhere) in [
            (
                "file:///d%3A/notes/a%20b.md",
                "d%%notes%a b.md%",
                "d:%notes%a b.md%",
            ),
            ("file:///home/me/a.md", "home%me%a.md%", "home%me%a.md%"),
            (
                "file://server/share/notes/a.md",
                "%%server%share%notes%a.md%",
                "%%server%share%notes%a.md%",
            ),
            (
                "file://other/share/notes/a.md",
                "%%other%share%notes%a.md%",
                "%%other%share%notes%a.md%",
            ),
            (
                "file:///server/share/notes/a.md",
                "server%share%notes%a.md%",
                "server%share%notes%a.md%",
            ),
        ] {
            let uri: Uri = uri.parse().unwrap();
            let name = if cfg!(windows) { on_windows } else { elsewhere };
            let path = document_file(folder, &uri).unwrap();

            assert_eq!(path, folder.join(name));
            assert_eq!(path.parent(), Some(folder));
            // There is no file at all yet.
            assert_eq!(existing_document_file(folder, &uri).unwrap(), path);

            fs::write(&path, "word").unwrap();
            assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
            assert_eq!(existing_document_file(folder, &uri).unwrap(), path);
            fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    #[cfg(unix)]
    fn names_that_are_not_utf_8_stay_apart() {
        let file = |uri: &str| document_file("/".as_ref(), &uri.parse().unwrap()).unwrap();
        assert_ne!(file("file:///%FE.md"), file("file:///%FF.md"));
    }

    #[test]
    #[cfg(unix)]
    fn remote_documents_keep_their_former_file() {
        let (folder, documents) = (tempdir().unwrap(), tempdir().unwrap());
        let folder = folder.path();
        let local = documents.path().join("a.md");
        let remote: Uri = format!("file://server{}", local.display()).parse().unwrap();
        let same_path: Uri = format!("file://{}", local.display()).parse().unwrap();

        let path = document_file(folder, &remote).unwrap();
        let former_path = document_file(folder, &same_path).unwrap();
        assert_ne!(path, former_path);
        assert_eq!(existing_document_file(folder, &remote).unwrap(), path);

        // Earlier versions wrote the file without the computer's name.
        fs::write(&former_path, "former").unwrap();
        assert_eq!(
            existing_document_file(folder, &remote).unwrap(),
            former_path
        );
        // Files are always written with it.
        assert_eq!(document_file(folder, &remote).unwrap(), path);

        // The file is about the local document, if there is one.
        fs::write(&local, "text").unwrap();
        assert_eq!(existing_document_file(folder, &remote).unwrap(), path);
        fs::remove_file(&local).unwrap();

        // Once there is a file with the computer's name, it is the one.
        fs::write(&path, "word").unwrap();
        assert_eq!(existing_document_file(folder, &remote).unwrap(), path);
        assert_eq!(
            existing_document_file(folder, &same_path).unwrap(),
            former_path
        );
    }

    #[test]
    fn only_web_addresses_are_web_addresses() {
        for address in [
            "http://example.com",
            "https://example.com/a?b=c#d",
            "HTTPS://example.com",
        ] {
            assert!(is_web_address(address), "{address}");
        }

        for other in [
            "",
            "https",
            "https:example.com",
            "file:///C:/Windows/System32/calc.exe",
            "file://https://example.com",
            "ftp://example.com",
            " https://example.com",
            "xhttps://example.com",
            "C:\\Windows\\System32\\calc.exe",
        ] {
            assert!(!is_web_address(other), "{other}");
        }
    }
}
