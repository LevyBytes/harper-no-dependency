use harper_core::Lrc;
use harper_core::Span;
use harper_core::Token;
use harper_core::parsers::{MarkdownOptions, Parser};

use super::jsdoc::JsDoc;
use super::{FenceState, without_initiators};

#[derive(Clone)]
pub struct Solidity {
    inner: Lrc<dyn Parser>,
}

impl Solidity {
    pub fn new(parser: Lrc<dyn Parser>) -> Self {
        Self { inner: parser }
    }

    pub fn new_markdown(markdown_options: MarkdownOptions) -> Self {
        Self::new(Lrc::new(JsDoc::new_markdown(markdown_options)))
    }
}

impl Parser for Solidity {
    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.parse_with_html_ranges(source).0
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        let mut tokens = Vec::new();
        let mut html_ranges = Vec::new();
        let mut fence = FenceState::default();
        let mut inline_tag_open = false;

        let mut chars_traversed = 0;

        for line in source.split(|c| *c == '\n') {
            let protected = fence.protects(line);
            let (mut new_tokens, mut new_ranges) = parse_line(line, self.inner.clone());
            super::jsdoc::retain_outside_inline_tags(line, &mut new_ranges, &mut inline_tag_open);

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

fn parse_line(source: &[char], parser: Lrc<dyn Parser>) -> (Vec<Token>, Vec<Span<char>>) {
    let mut actual = without_initiators(source);
    if actual.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut actual_source = actual.get_content(source);

    // ignore the special SPDX-License-Identifier comment
    if actual_source.starts_with(&['S', 'P', 'D', 'X', '-']) {
        let Some(terminator) = source.iter().position(|c| *c == '\n') else {
            return (Vec::new(), Vec::new());
        };

        actual.start += terminator;

        let Some(new_source) = actual.try_get_content(actual_source) else {
            return (Vec::new(), Vec::new());
        };

        actual_source = new_source
    }

    let (mut new_tokens, mut html_ranges) = parser.parse_with_html_ranges(actual_source);

    new_tokens
        .iter_mut()
        .for_each(|t| t.span.push_by(actual.start));
    for range in &mut html_ranges {
        range.push_by(actual.start);
    }

    (new_tokens, html_ranges)
}
