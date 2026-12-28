mod syntax;

use harper_core::{
    Punctuation, Quote, Span, Token, TokenKind,
    parsers::{Parser, PlainEnglish},
};
use syntax::{Kind, Node};

/// A parser that wraps Harper's `PlainEnglish` parser allowing one to ingest Typst files.
pub struct Typst;

impl Parser for Typst {
    fn parse(&self, source: &[char]) -> Vec<Token> {
        let mut translator = Translator {
            source,
            tokens: Vec::new(),
        };
        translator.markup(&syntax::parse(source));
        translator.tokens
    }
}

/// Turns the parts of a document into tokens.
struct Translator<'a> {
    source: &'a [char],
    tokens: Vec<Token>,
}

impl Translator<'_> {
    fn push(&mut self, start: usize, end: usize, kind: TokenKind) {
        self.tokens.push(Token {
            span: Span::new(start, end),
            kind,
        });
    }

    fn english(&mut self, start: usize, end: usize) {
        let tokens = PlainEnglish.parse(&self.source[start..end]);
        self.tokens.extend(tokens.into_iter().map(|mut token| {
            token.span.push_by(start);
            token
        }));
    }

    fn markup(&mut self, nodes: &[Node]) {
        let is_block =
            |node: Option<&Node>| node.is_some_and(|node| matches!(node.kind, Kind::Block(_)));

        let mut i = 0;
        while let Some(node) = nodes.get(i) {
            let last = i + self.contraction(&nodes[i..]);
            if last > i {
                self.english(node.range.start, nodes[last].range.end);
            } else if node.kind == Kind::Space
                && i > 0
                && i + 1 < nodes.len()
                && (is_block(nodes.get(i - 1)) || is_block(nodes.get(i + 1)))
            {
                self.push(node.range.start, node.range.end, TokenKind::ParagraphBreak);
            } else {
                self.node(node);
            }
            i = last + 1;
        }
    }

    /// How many of the nodes after the first one belong to the same word or text, since there is
    /// only an apostrophe between them.
    fn contraction(&self, nodes: &[Node]) -> usize {
        nodes
            .windows(3)
            .step_by(2)
            .take_while(|nodes| {
                let [left, quote, right] = nodes else {
                    return false;
                };
                (&left.kind, &quote.kind, &right.kind)
                    == (&Kind::Text, &Kind::SingleQuote, &Kind::Text)
                    && left.range.end == quote.range.start
                    && quote.range.end == right.range.start
                    && self.source[left.range.end - 1].is_alphabetic()
                    && self.source[right.range.start].is_alphabetic()
            })
            .count()
            * 2
    }

    fn node(&mut self, node: &Node) {
        let (start, end) = (node.range.start, node.range.end);
        let kind = match &node.kind {
            Kind::Text => return self.english(start, end),
            // Without the quotes.
            Kind::String => return self.english(start + 1, end - 1),
            Kind::Block(body) | Kind::Inline(body) => return self.markup(body),
            Kind::Code(parts) => return parts.iter().for_each(|part| self.node(part)),
            Kind::Content(body) => {
                // What is around the content is not in the same paragraph.
                let first = self.tokens.len();
                self.push(start + 1, start + 1, TokenKind::ParagraphBreak);
                self.markup(body);
                if let Some(token) = self.tokens.get(first + 1) {
                    self.tokens[first].span = Span::empty(token.span.start);
                }
                let end = self.tokens[self.tokens.len() - 1].span.end;
                return self.push(end, end, TokenKind::ParagraphBreak);
            }
            Kind::Space if self.source[start] == '\n' => TokenKind::Newline(1),
            Kind::Space => TokenKind::Space(end - start),
            Kind::LineBreak => TokenKind::Newline(1),
            Kind::ParagraphBreak => TokenKind::ParagraphBreak,
            Kind::SingleQuote => TokenKind::Punctuation(Punctuation::Apostrophe),
            Kind::DoubleQuote => {
                TokenKind::Punctuation(Punctuation::Quote(Quote { twin_loc: None }))
            }
            Kind::Link => TokenKind::Url,
            Kind::Field => TokenKind::Word(None),
            Kind::Opaque => TokenKind::Unlintable,
        };
        self.push(start, end, kind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harper_core::parsers::StrParser;

    #[test]
    fn issue_1898() {
        Typst.parse_str("#for ");
        Typst.parse_str("#(.$#$$$. ");
        Typst.parse_str("=#{m\"\".'m\"\"#p#");
    }

    #[test]
    fn issue_2126_show_rule_preserves_token_order() {
        let tokens = Typst.parse_str("#show \"a\": \"a\"");
        let spans: Vec<_> = tokens
            .iter()
            .map(|token| (token.span.start, token.span.end))
            .collect();

        assert_eq!(spans, vec![(7, 8), (12, 13)]);
    }

    /// The words that are checked, and `|` between paragraphs.
    fn words(source: &str) -> Vec<String> {
        let characters: Vec<char> = source.chars().collect();
        Typst
            .parse(&characters)
            .iter()
            .filter_map(|token| match token.kind {
                TokenKind::ParagraphBreak => Some("|".to_owned()),
                TokenKind::Word(_) => Some(token.span.get_content_string(&characters)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn list_items_can_hold_other_items() {
        assert_eq!(
            words("- one\n  two\n  - three\n- = four\nfive"),
            ["one", "two", "|", "three", "|", "four", "|", "five"]
        );
    }

    #[test]
    fn a_comment_does_not_end_a_list_item() {
        assert_eq!(
            words("- one\n// comment\n  two\n= three"),
            ["one", "two", "|", "three"]
        );
    }

    #[test]
    fn a_heading_ends_with_its_line_or_label() {
        assert_eq!(
            words("= one two <label>\nthree\n=four"),
            ["one", "two", "|", "three", "four"]
        );
    }

    #[test]
    fn statements_leave_no_line_break() {
        let kinds = |source: &str| {
            let tokens = Typst.parse_str(source);
            tokens.iter().filter(|t| t.kind.is_newline()).count()
        };
        assert_eq!(
            kinds("#let x = 1\n#set text(red)\n#import \"a.typ\"\nText"),
            0
        );
        assert_eq!(kinds("#let x = 1;\n#x\nText"), 2);
    }

    #[test]
    fn text_in_code_is_checked() {
        assert_eq!(
            words(
                "#let note(body, title: \"one\") = { if body == 1 [two] else { text(\"three\") } }"
            ),
            ["one", "|", "two", "|", "three"]
        );
        assert_eq!(
            words("#(a: [one], \"b\": (\"two\", 3pt))"),
            ["|", "one", "|", "b", "two"]
        );
        assert_eq!(words("#x => \"one\" #f(x => \"two\")"), ["one", "two"]);
    }

    #[test]
    fn arguments_without_prose_are_not_checked() {
        assert!(words("#image(\"some/path.png\", width: 50%)").is_empty());
        assert!(words("#std.cite(<label>, style: \"apa\")").is_empty());
        assert_eq!(words("#image(\"a.png\", alt: \"one\")"), ["one"]);
    }

    #[test]
    fn code_that_is_not_valid_does_not_hide_the_text() {
        assert_eq!(
            words("#) one #12px two #else three"),
            ["one", "two", "three"]
        );
        assert_eq!(words("] one } two"), ["one", "two"]);
    }

    #[test]
    fn everything_can_be_at_the_nesting_limit() {
        for part in [
            "s[a]", "s(a)", "[a]", "(a)", "{a}", "if a [b]", "\"a\"", "$a$", "x => a", "-a",
        ] {
            for depth in 0..=super::syntax::MAX_DEPTH {
                Typst.parse_str(&format!("#{}{part}", "{".repeat(depth)));
                Typst.parse_str(&format!("{}*{part}*", "#[".repeat(depth)));
            }
        }
    }

    #[test]
    fn hostile_documents_are_read_in_a_short_time() {
        for part in [
            "[", "#[", "#(", "#{", "#f(", "*", "*_", "$", "$#", "`", "\"", "#\"", "/*", "//\n",
            "- ", "- a\n", "= ", "/ a", "<a", "@a", "#a.", "#not ", "#(-", "#let ", "#show ",
            "#if ", "#x=>", "#(..", "#(a:", "\n//a\n", "\n /**/", "\\", "\\u{", "http://(",
            "\r\n ",
        ] {
            let source: Vec<char> = part.chars().cycle().take(60_000).collect();
            for token in Typst.parse(&source) {
                assert!(token.span.start <= token.span.end && token.span.end <= source.len());
            }
        }
    }
}
