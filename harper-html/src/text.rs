use std::ops::Range;

use harper_scanner::Scanner;

/// Find the text between the tags of an HTML document.
///
/// It is read as browsers do, also where it is not valid. Character references such as `&amp;`,
/// comments, scripts and styles are left out.
pub fn text(source: &[char]) -> Vec<Range<usize>> {
    let mut scanner = Scanner::new(source);
    let mut found = Vec::new();

    while let Some(c) = scanner.peek() {
        let start = scanner.at();
        match c {
            '<' => skip_tag(&mut scanner),
            _ if skip_reference(&mut scanner) => {}
            _ if c == '>' || c.is_whitespace() => scanner.skip(1),
            _ => {
                while !matches!(scanner.peek(), None | Some('<' | '>'))
                    && !skip_reference(&mut scanner.clone())
                {
                    scanner.skip(1);
                }
                let text = scanner.since(start);
                let spaces = text.iter().rev().take_while(|c| c.is_whitespace()).count();
                found.push(start..scanner.at() - spaces);
            }
        }
    }

    found
}

/// The names of characters that browsers also know without a semicolon, in alphabetical order.
const OLD_NAMES: [&str; 106] = [
    "AElig", "AMP", "Aacute", "Acirc", "Agrave", "Aring", "Atilde", "Auml", "COPY", "Ccedil",
    "ETH", "Eacute", "Ecirc", "Egrave", "Euml", "GT", "Iacute", "Icirc", "Igrave", "Iuml", "LT",
    "Ntilde", "Oacute", "Ocirc", "Ograve", "Oslash", "Otilde", "Ouml", "QUOT", "REG", "THORN",
    "Uacute", "Ucirc", "Ugrave", "Uuml", "Yacute", "aacute", "acirc", "acute", "aelig", "agrave",
    "amp", "aring", "atilde", "auml", "brvbar", "ccedil", "cedil", "cent", "copy", "curren", "deg",
    "divide", "eacute", "ecirc", "egrave", "eth", "euml", "frac12", "frac14", "frac34", "gt",
    "iacute", "icirc", "iexcl", "igrave", "iquest", "iuml", "laquo", "lt", "macr", "micro",
    "middot", "nbsp", "not", "ntilde", "oacute", "ocirc", "ograve", "ordf", "ordm", "oslash",
    "otilde", "ouml", "para", "plusmn", "pound", "quot", "raquo", "reg", "sect", "shy", "sup1",
    "sup2", "sup3", "szlig", "thorn", "times", "uacute", "ucirc", "ugrave", "uml", "uuml",
    "yacute", "yen", "yuml",
];

/// Go past a character reference, such as `&amp;` or `&#160;`, if one comes next. Any other `&`, as
/// in `AT&T`, is text.
fn skip_reference(scanner: &mut Scanner) -> bool {
    let start = scanner.at();
    if !scanner.eat("&") {
        return false;
    }

    let is_reference = if scanner.eat("#") {
        let digit: fn(&char) -> bool = if scanner.eat("x") || scanner.eat("X") {
            char::is_ascii_hexdigit
        } else {
            char::is_ascii_digit
        };
        scanner.eat_while(|c| digit(&c)) > 0
    } else {
        let name = scanner.at();
        scanner.eat_while(|c| c.is_ascii_alphanumeric());
        let name: String = scanner.since(name).iter().collect();
        !name.is_empty() && (scanner.is_at(";") || OLD_NAMES.binary_search(&name.as_str()).is_ok())
    };
    if is_reference {
        scanner.eat(";");
    } else {
        scanner.go_to(start);
    }
    is_reference
}

/// Go past a tag, a comment, or a `<` without meaning.
fn skip_tag(scanner: &mut Scanner) {
    if scanner.eat("<!--") {
        scanner.eat_past("-->");
        return;
    }

    scanner.skip(1);
    let is_tag = scanner
        .peek()
        .is_some_and(|c| c.is_alphanumeric() || matches!(c, '/' | '!' | '?'));
    if !is_tag {
        return;
    }

    let start = scanner.at();
    scanner.eat_while(is_in_tag_name);
    let name: String = scanner.since(start).iter().collect();
    let has_text = !matches!(name.to_ascii_lowercase().as_str(), "script" | "style");

    // The tag ends before the next one if its own end is missing.
    while let Some(c) = scanner.peek().filter(|c| *c != '<') {
        scanner.skip(1);
        match c {
            '>' => break,
            '=' => {
                scanner.eat_while(char::is_whitespace);
                if let Some(quote @ ('"' | '\'')) = scanner.peek() {
                    scanner.skip(1);
                    scanner.eat_while(|c| c != quote);
                    scanner.skip(1);
                }
            }
            _ => {}
        }
    }

    if !has_text {
        while !scanner.is_done() && !is_end_of(scanner, &name) {
            scanner.skip(1);
        }
    }
}

/// Whether the tag that ends an element comes next.
fn is_end_of(scanner: &Scanner, name: &str) -> bool {
    scanner.is_at("</")
        && name.chars().enumerate().all(|(i, c)| {
            scanner
                .peek_after(2 + i)
                .is_some_and(|other| other.eq_ignore_ascii_case(&c))
        })
        && !scanner
            .peek_after(2 + name.chars().count())
            .is_some_and(is_in_tag_name)
}

fn is_in_tag_name(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '/' | '>' | '<')
}

#[cfg(test)]
mod tests {
    use super::text;

    fn texts(source: &str) -> Vec<String> {
        let source: Vec<char> = source.chars().collect();
        let ranges = text(&source).into_iter();
        ranges.map(|range| source[range].iter().collect()).collect()
    }

    #[test]
    fn finds_what_is_between_tags() {
        assert_eq!(
            texts("<!DOCTYPE html>\n<p class=\"a > b\" id = 'c>'>one <b>two\n</b> three</p>"),
            ["one", "two", "three"]
        );
    }

    #[test]
    fn leaves_out_character_references_only() {
        for reference in ["&amp;", "&#160;", "&#xA0;", "&#Xa0", "&nbsp", "&frac12;"] {
            assert_eq!(texts(&format!("one {reference} two")), ["one", "two"]);
            assert_eq!(texts(&format!("one{reference}")), ["one"]);
        }
        for text in [
            "AT&Ths is",
            "a & b",
            "R&D",
            "&",
            "&&#x &#;",
            "x&ampere",
            "&nbs",
        ] {
            assert_eq!(texts(&format!("<p>{text}</p>")), [text]);
        }
        assert_eq!(texts("R&D&lt;R&amp;D"), ["R&D", "R", "D"]);
        assert!(super::OLD_NAMES.is_sorted());
    }

    #[test]
    fn reads_the_whole_name_of_a_tag() {
        assert_eq!(texts("<script-demo>one</script-demo> two"), ["one", "two"]);
        assert_eq!(texts("<styled>one</styled>"), ["one"]);
        assert_eq!(
            texts("<script>a</scripture>b</script-x>c</script\n>one"),
            ["one"]
        );
        assert_eq!(texts("<style/>a</STYLE>one"), ["one"]);
    }

    #[test]
    fn leaves_out_comments_and_code() {
        assert_eq!(
            texts("<!-- <p>no --><SCRIPT>if (a < b) { '<p>' }</script>one<style>p {}</style>"),
            ["one"]
        );
    }

    #[test]
    fn reads_what_is_not_valid() {
        assert_eq!(texts("one < two"), ["one", "two"]);
        assert_eq!(texts("one <b two <i>three"), ["one", "three"]);
        assert_eq!(texts("one <!-- two"), ["one"]);
        assert_eq!(texts("<script>one"), Vec::<String>::new());
    }
}
