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
            '&' => {
                scanner.skip(1);
                scanner.eat("#");
                scanner.eat_while(|c| c.is_ascii_alphanumeric());
                scanner.eat(";");
            }
            _ if c == '>' || c.is_whitespace() => scanner.skip(1),
            _ => {
                scanner.eat_while(|c| !matches!(c, '<' | '>' | '&'));
                let text = scanner.since(start);
                let spaces = text.iter().rev().take_while(|c| c.is_whitespace()).count();
                found.push(start..scanner.at() - spaces);
            }
        }
    }

    found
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
    scanner.eat_while(|c| c.is_alphanumeric());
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
        assert_eq!(texts("one &amp; two&#160;three"), ["one", "two", "three"]);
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
        assert_eq!(texts("&"), Vec::<String>::new());
    }
}
