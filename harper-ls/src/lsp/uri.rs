//! Document addresses as the protocol sends them: URI strings, compared as written.

use std::borrow::Cow;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use harper_json::{Deserialize, Key, Reader, Serialize, Writer};

/// A URI, such as `file:///home/user/notes.md` or `untitled:Untitled-1`.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Uri(String);

/// Why a string is not a URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidUri(String);

impl fmt::Display for InvalidUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid URI: {}", self.0)
    }
}

impl std::error::Error for InvalidUri {}

/// A URI's scheme, compared without regard to case.
#[derive(Debug, Clone, Copy)]
pub struct Scheme<'a>(&'a str);

impl Scheme<'_> {
    /// Whether the scheme is `lowercase`, ignoring the case of the scheme.
    pub fn eq_lowercase(&self, lowercase: &str) -> bool {
        self.0.eq_ignore_ascii_case(lowercase)
    }
}

fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

fn hex_value(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        _ => b - b'A' + 10,
    }
}

/// Bytes a URI may hold as they are: unreserved, reserved and `%` for escapes.
fn is_uri_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&b)
}

impl FromStr for Uri {
    type Err = InvalidUri;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = |why: &str| Err(InvalidUri(format!("{why}: {text:?}")));
        let Some(colon) = text.find(':') else {
            return invalid("no scheme");
        };
        let scheme = &text.as_bytes()[..colon];
        let scheme_ok = scheme.first().is_some_and(u8::is_ascii_alphabetic)
            && scheme
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        if !scheme_ok {
            return invalid("bad scheme");
        }
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'%' => {
                    if !(bytes.get(i + 1).copied().is_some_and(is_hex)
                        && bytes.get(i + 2).copied().is_some_and(is_hex))
                    {
                        return invalid("bad percent escape");
                    }
                    i += 3;
                }
                b if is_uri_byte(b) => i += 1,
                _ => return invalid("character not allowed"),
            }
        }
        Ok(Self(text.to_owned()))
    }
}

/// Decodes `%XX` escapes. The bytes need not form UTF-8.
fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && bytes.get(i + 1).copied().is_some_and(is_hex)
            && bytes.get(i + 2).copied().is_some_and(is_hex)
        {
            out.push(hex_value(bytes[i + 1]) * 16 + hex_value(bytes[i + 2]));
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// The path that `bytes` spell. Every file name is bytes, whatever they mean.
#[cfg(unix)]
fn path_from_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;

    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

/// The path that `bytes` spell, if they are UTF-8. A file name is text.
#[cfg(not(unix))]
fn path_from_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

fn is_localhost(host: &[u8]) -> bool {
    host.eq_ignore_ascii_case(b"localhost")
}

impl Uri {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn scheme(&self) -> Option<Scheme<'_>> {
        self.0.find(':').map(|colon| Scheme(&self.0[..colon]))
    }

    /// The host of the authority, if the URI has one: between `//` and the path, without a
    /// user or a port.
    fn host(&self) -> Option<&str> {
        let rest = &self.0[self.0.find(':')? + 1..];
        let authority = rest.strip_prefix("//")?;
        let end = authority.find(['/', '?', '#']).unwrap_or(authority.len());
        let authority = &authority[..end];
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = match host.rfind(':') {
            Some(colon) if !host.ends_with(']') => &host[..colon],
            _ => host,
        };
        Some(host)
    }

    /// The path, still escaped: after the scheme and the authority, before a query or fragment.
    fn raw_path(&self) -> &str {
        let Some(colon) = self.0.find(':') else {
            return "";
        };
        let mut rest = &self.0[colon + 1..];
        if let Some(authority) = rest.strip_prefix("//") {
            let end = authority.find(['/', '?', '#']).unwrap_or(authority.len());
            rest = &authority[end..];
        }
        let end = rest.find(['?', '#']).unwrap_or(rest.len());
        &rest[..end]
    }

    /// Whether the URI names something on another computer, as `file://server/share/notes.md`
    /// does.
    pub fn is_remote(&self) -> bool {
        let host = percent_decode(self.host().unwrap_or_default());
        !host.is_empty() && !is_localhost(&host)
    }

    /// The path the URI names. The scheme is not checked. On Windows, `file:///C:/notes.md`
    /// names `C:/notes.md` and `file://server/share/notes.md` names `\\server\share\notes.md`.
    /// Elsewhere, the second names `//server/share/notes.md`, which is no local `/share`.
    pub fn to_file_path(&self) -> Option<PathBuf> {
        let path = percent_decode(self.raw_path());
        if path.is_empty() {
            return None;
        }
        let host = percent_decode(self.host().unwrap_or_default());
        if cfg!(windows) {
            let has_drive = path.get(2) == Some(&b':');
            if host.is_empty() || (is_localhost(&host) && has_drive) {
                // `file:///c:/...` has a slash before the drive letter.
                return path_from_bytes(path.get(1..)?.to_vec());
            }
        } else if !self.is_remote() {
            return path_from_bytes(path);
        }
        let mut full = [b"//".as_slice(), &host, &path].concat();
        if cfg!(windows) {
            for byte in full.iter_mut().filter(|byte| **byte == b'/') {
                *byte = b'\\';
            }
        }
        path_from_bytes(full)
    }
}

impl fmt::Display for Uri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Uri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Uri({:?})", self.0)
    }
}

impl Key for Uri {
    fn to_key(&self) -> Cow<'_, str> {
        self.0.as_str().into()
    }

    fn from_key(key: &str) -> Option<Self> {
        key.parse().ok()
    }
}

impl Serialize for Uri {
    fn serialize(&self, writer: &mut Writer) {
        writer.string(&self.0);
    }
}

impl<'de> Deserialize<'de> for Uri {
    fn deserialize(reader: &mut Reader<'de>) -> harper_json::Result<Self> {
        reader
            .string()?
            .parse()
            .map_err(|error: InvalidUri| reader.error(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::Uri;
    #[cfg(windows)]
    use std::path::PathBuf;

    #[test]
    fn parses_and_rejects() {
        assert!("file:///home/a%20b.md".parse::<Uri>().is_ok());
        assert!("untitled:Untitled-1".parse::<Uri>().is_ok());
        assert!("no scheme".parse::<Uri>().is_err());
        assert!("file:///a b".parse::<Uri>().is_err());
        assert!("file:///a%2".parse::<Uri>().is_err());
        assert!("1file:///a".parse::<Uri>().is_err());
    }

    #[test]
    fn scheme_ignores_case() {
        let uri: Uri = "UNTITLED:x".parse().unwrap();
        assert!(uri.scheme().unwrap().eq_lowercase("untitled"));
    }

    #[test]
    #[cfg(unix)]
    fn file_paths() {
        use std::os::unix::ffi::OsStrExt;

        let cases: [(&str, &[u8]); 4] = [
            ("file:///home/a%20b.md", b"/home/a b.md"),
            ("file://localhost/home/a.md", b"/home/a.md"),
            ("file://server/share/a.md", b"//server/share/a.md"),
            // A file name need not be UTF-8.
            ("file:///home/%FFa.md", b"/home/\xffa.md"),
        ];
        for (uri, path) in cases {
            let uri: Uri = uri.parse().unwrap();
            // Compared as bytes, because a path with two slashes first equals one with one.
            assert_eq!(uri.to_file_path().unwrap().as_os_str().as_bytes(), path);
        }
    }

    #[test]
    #[cfg(windows)]
    fn file_paths() {
        let uri: Uri = "file:///c%3A/Users/a%20b.md".parse().unwrap();
        assert_eq!(uri.to_file_path(), Some(PathBuf::from("c:/Users/a b.md")));

        let uri: Uri = "file://localhost/c:/Users/a.md".parse().unwrap();
        assert_eq!(uri.to_file_path(), Some(PathBuf::from("c:/Users/a.md")));

        let uri: Uri = "file://localhost/share/a.md".parse().unwrap();
        assert_eq!(
            uri.to_file_path(),
            Some(PathBuf::from(r"\\localhost\share\a.md"))
        );

        let uri: Uri = "file://wsl%24/Ubuntu/home/a%20b.md".parse().unwrap();
        let path = uri.to_file_path().unwrap();
        assert_eq!(path.to_str(), Some(r"\\wsl$\Ubuntu\home\a b.md"));
        assert!(path.is_absolute());

        // No file name on Windows holds such a byte, so this is not another file's name.
        let uri: Uri = "file:///c:/%FFa.md".parse().unwrap();
        assert_eq!(uri.to_file_path(), None);
    }

    #[test]
    fn only_other_computers_are_remote() {
        for (uri, remote) in [
            ("file:///home/a.md", false),
            ("file://localhost/home/a.md", false),
            ("file://LOCALHOST/home/a.md", false),
            ("untitled:Untitled-1", false),
            ("file://server/share/a.md", true),
            ("file://me@server:22/share/a.md", true),
        ] {
            assert_eq!(uri.parse::<Uri>().unwrap().is_remote(), remote, "{uri}");
        }
    }

    #[test]
    fn query_and_fragment_are_not_path() {
        let uri: Uri = "file:///a/b.md?x=1#y".parse().unwrap();
        assert!(uri.to_file_path().unwrap().ends_with("b.md"));
    }
}
