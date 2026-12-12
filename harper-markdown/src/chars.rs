//! Character classes and character references.

use std::sync::OnceLock;

/// ASCII punctuation as CommonMark defines it.
pub fn is_ascii_punctuation(byte: u8) -> bool {
    byte.is_ascii_punctuation()
}

/// Unicode punctuation as CommonMark defines it: general categories P and S.
pub fn is_punctuation(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation();
    }
    let ranges = punctuation_ranges();
    let cp = c as u32;
    let index = ranges.partition_point(|&(first, _)| first <= cp);
    index > 0 && cp <= ranges[index - 1].1
}

fn punctuation_ranges() -> &'static [(u32, u32)] {
    static RANGES: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    RANGES.get_or_init(|| {
        include_str!("punctuation.txt")
            .lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .map(|line| {
                let (first, last) = line.split_once(' ').expect("two fields");
                (
                    u32::from_str_radix(first, 16).expect("hex"),
                    u32::from_str_radix(last, 16).expect("hex"),
                )
            })
            .collect()
    })
}

/// Spaces, tabs and line endings, the whitespace of Markdown syntax.
pub fn is_ascii_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

pub fn is_space_or_tab(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// Looks up a named character reference, without its `&` and `;`.
pub fn named_entity(name: &str) -> Option<&'static str> {
    static TABLE: OnceLock<Vec<(&'static str, String)>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut rows: Vec<(&'static str, String)> = include_str!("entities.tsv")
            .lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .map(|line| {
                let (name, points) = line.split_once('\t').expect("two fields");
                let text = points
                    .split(' ')
                    .map(|p| {
                        char::from_u32(u32::from_str_radix(p, 16).expect("hex"))
                            .expect("valid code point")
                    })
                    .collect();
                (name, text)
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(b.0));
        rows
    });
    table
        .binary_search_by(|(entry, _)| entry.cmp(&name))
        .ok()
        .map(|index| table[index].1.as_str())
}

/// Reads a character reference at the start of `bytes` (which starts with `&`), returning its
/// length in bytes and the text it stands for.
pub fn scan_entity(bytes: &[u8]) -> Option<(usize, String)> {
    if bytes.get(1) == Some(&b'#') {
        let (digits_start, radix) = match bytes.get(2) {
            Some(b'x' | b'X') => (3, 16),
            _ => (2, 10),
        };
        let max_digits = if radix == 16 { 6 } else { 7 };
        let digits = bytes[digits_start..]
            .iter()
            .take_while(|b| (**b as char).is_digit(radix))
            .count();
        if digits == 0 || digits > max_digits || bytes.get(digits_start + digits) != Some(&b';') {
            return None;
        }
        let text = std::str::from_utf8(&bytes[digits_start..digits_start + digits]).ok()?;
        let code = u32::from_str_radix(text, radix).ok()?;
        let c = match code {
            0 => '\u{FFFD}',
            other => char::from_u32(other).unwrap_or('\u{FFFD}'),
        };
        return Some((digits_start + digits + 1, c.to_string()));
    }

    let name_len = bytes[1..]
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    if name_len == 0 || bytes.get(1 + name_len) != Some(&b';') {
        return None;
    }
    let name = std::str::from_utf8(&bytes[1..1 + name_len]).ok()?;
    named_entity(name).map(|text| (name_len + 2, text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::{is_punctuation, named_entity, scan_entity};

    #[test]
    fn punctuation_classes() {
        assert!(is_punctuation('!'));
        assert!(is_punctuation('“'));
        assert!(is_punctuation('€'));
        assert!(!is_punctuation('a'));
        assert!(!is_punctuation('é'));
        assert!(!is_punctuation(' '));
    }

    #[test]
    fn entities() {
        assert_eq!(named_entity("amp"), Some("&"));
        assert_eq!(named_entity("nope"), None);
        assert_eq!(scan_entity(b"&copy; x"), Some((6, "©".to_owned())));
        assert_eq!(scan_entity(b"&#35;"), Some((5, "#".to_owned())));
        assert_eq!(scan_entity(b"&#X22;"), Some((6, "\"".to_owned())));
        assert_eq!(scan_entity(b"&#0;"), Some((4, "\u{FFFD}".to_owned())));
        assert_eq!(scan_entity(b"&foo;"), None);
        assert_eq!(scan_entity(b"&#12345678;"), None);
        assert_eq!(scan_entity(b"&amp"), None);
    }
}
