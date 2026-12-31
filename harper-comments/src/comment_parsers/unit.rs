use harper_core::Lrc;
use harper_core::parsers::{Markdown, MarkdownOptions, Parser};
use harper_core::{Span, Token};

use super::{FenceState, add_html_comment_closers, without_initiators};

/// A comment parser that strips starting `/` and `*` characters.
///
/// It is meant to cover _most_ cases in _most_ programming languages.
///
/// It assumes it is being provided a single line of comment at a time,
/// including the comment initiation characters.
#[derive(Clone)]
pub struct Unit {
    inner: Lrc<dyn Parser>,
}

impl Unit {
    pub fn new(parser: Lrc<dyn Parser>) -> Self {
        Self { inner: parser }
    }

    pub fn new_markdown(markdown_options: MarkdownOptions) -> Self {
        Self::new(Lrc::new(Markdown::new(markdown_options)))
    }
}

impl Parser for Unit {
    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.parse_with_html_ranges(source).0
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        let mut tokens = Vec::new();
        let mut html_ranges = Vec::new();

        let mut chars_traversed = 0;
        let mut fence = FenceState::default();

        for line in source.split(|c| *c == '\n') {
            if fence.protects(line) {
                chars_traversed += line.len() + 1;
                continue;
            }

            let (mut new_tokens, new_ranges) = parse_line(line, self.inner.clone());

            if chars_traversed + line.len() < source.len() {
                new_tokens.push(Token::new(
                    Span::new_with_len(line.len(), 1),
                    harper_core::TokenKind::Newline(1),
                ));
            }

            new_tokens
                .iter_mut()
                .for_each(|t| t.span.push_by(chars_traversed));
            html_ranges.extend(new_ranges.into_iter().map(|mut range| {
                range.push_by(chars_traversed);
                range
            }));

            chars_traversed += line.len() + 1;
            tokens.append(&mut new_tokens);
        }

        (tokens, html_ranges)
    }
}

fn parse_line(source: &[char], parser: Lrc<dyn Parser>) -> (Vec<Token>, Vec<Span<char>>) {
    let actual = without_initiators(source);

    if actual.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let source = actual.get_content(source);

    let (mut new_tokens, mut html_ranges) = parser.parse_with_html_ranges(source);
    add_html_comment_closers(source, &new_tokens, &mut html_ranges);

    new_tokens
        .iter_mut()
        .for_each(|t| t.span.push_by(actual.start));
    for range in &mut html_ranges {
        range.push_by(actual.start);
    }

    (new_tokens, html_ranges)
}
