use harper_error::message;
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
    Ok(folder.join(fileify_path(uri)?))
}

/// The path to read the document's file from. This is [`document_file`], unless there is only a
/// file from an earlier version on Windows, which wrote it to another place.
pub fn existing_document_file(folder: &Path, uri: &Uri) -> harper_error::Result<PathBuf> {
    let name = fileify_path(uri)?;
    let path = folder.join(&name);

    if cfg!(windows) && !path.exists() {
        let former_path = folder.join(former_name(&name.to_string_lossy()));
        if former_path.exists() {
            return Ok(former_path);
        }
    }

    Ok(path)
}

/// Rewrites a path to a filename using the same conventions as
/// [Neovim's undo-files](https://neovim.io/doc/user/options.html#'undodir').
fn fileify_path(uri: &Uri) -> harper_error::Result<OsString> {
    let mut rewritten = OsString::new();

    // On Windows, the path of a file on another computer starts with the two backslashes that
    // become this. Elsewhere, it would get the name of the local file `/server/share`.
    if !cfg!(windows) && uri.is_remote() {
        rewritten.push("%%");
    }

    // We assume that all URLs have a base.
    for seg in uri
        .to_file_path()
        .ok_or_else(|| message!("Unable to convert URI to file path."))?
        .components()
    {
        if !matches!(seg, Component::RootDir) {
            rewritten.push(seg.as_os_str());
            rewritten.push("%");
        }
    }

    // A path starts with `C:` or `\\server\share` on Windows. Joined to a folder, a name that starts
    // like that would be a path of its own, outside of the folder.
    if cfg!(windows) {
        let name = rewritten.to_string_lossy();
        return Ok(name.replace([':', '\\', '/'], "%").into());
    }

    Ok(rewritten)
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
    use std::fs;

    use harper_tempdir::tempdir;

    use super::{document_file, existing_document_file, former_name, is_web_address};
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
    fn former_names_have_their_colon() {
        assert_eq!(former_name("d%%notes%a.md%"), "d:%notes%a.md%");
        assert_eq!(
            former_name("%%server%share%notes%a.md%"),
            "server:%share%notes%a.md%"
        );
        assert_eq!(former_name("home%me%a.md%"), "home%me%a.md%");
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
