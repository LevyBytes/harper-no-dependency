use harper_core::Lrc;
use harper_core::Span;
use harper_core::Token;
use harper_core::parsers::{Markdown, MarkdownOptions, Parser};

use super::{FenceState, without_initiators};

#[derive(Clone)]
pub struct Lua {
    inner: Lrc<dyn Parser>,
}

impl Lua {
    pub fn new(parser: Lrc<dyn Parser>) -> Self {
        Self { inner: parser }
    }

    pub fn new_markdown(markdown_options: MarkdownOptions) -> Self {
        Self::new(Lrc::new(Markdown::new(markdown_options)))
    }
}

impl Parser for Lua {
    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.parse_with_html_ranges(source).0
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        let mut tokens = Vec::new();
        let mut html_ranges = Vec::new();
        let mut fence = FenceState::default();

        let mut chars_traversed = 0;

        for line in source.split(|c| *c == '\n') {
            let protected = fence.protects(line);
            if starts_with_prefix(line) {
                tokens.push(Token::new(
                    Span::empty(chars_traversed),
                    harper_core::TokenKind::Newline(2),
                ));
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
            if !protected {
                html_ranges.extend(new_ranges.into_iter().map(|mut range| {
                    range.push_by(chars_traversed);
                    range
                }));
            }

            chars_traversed += line.len() + 1;
            tokens.append(&mut new_tokens);
        }

        (tokens, html_ranges)
    }
}

fn starts_with_prefix(source: &[char]) -> bool {
    let actual = without_initiators(source);
    let actual_chars = actual.get_content(source);

    matches!(actual_chars, ['@', ..])
}

fn parse_line(source: &[char], parser: Lrc<dyn Parser>) -> (Vec<Token>, Vec<Span<char>>) {
    let actual = without_initiators(source);

    if actual.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let source = actual.get_content(source);

    let (mut new_tokens, mut html_ranges) = parser.parse_with_html_ranges(source);

    new_tokens
        .iter_mut()
        .for_each(|t| t.span.push_by(actual.start));
    for range in &mut html_ranges {
        range.push_by(actual.start);
    }

    (new_tokens, html_ranges)
}
