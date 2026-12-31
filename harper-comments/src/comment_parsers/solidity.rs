use harper_core::Lrc;
use harper_core::Span;
use harper_core::Token;
use harper_core::parsers::{MarkdownOptions, Parsed, Parser};

use super::jsdoc::JsDoc;
use super::{FenceState, cover_unlintable_spans, without_initiators};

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
        self.parse_with_html_context(source).tokens
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        let parsed = self.parse_with_html_context(source);
        (parsed.tokens, parsed.html_ranges)
    }

    fn parse_with_html_context(&self, source: &[char]) -> Parsed {
        let mut parsed = Parsed {
            html_edit_ranges: Some(Vec::new()),
            ..Parsed::default()
        };
        let mut fence = FenceState::default();
        let mut inline_tag_open = false;

        let mut chars_traversed = 0;

        for line in source.split(|c| *c == '\n') {
            let protected = fence.protects(line);
            let inline_tags = if protected {
                Vec::new()
            } else {
                super::jsdoc::inline_tag_spans(line, &mut inline_tag_open)
            };
            let mut child = parse_line(line, self.inner.clone(), &inline_tags);

            if chars_traversed + line.len() < source.len() {
                child.tokens.push(Token::new(
                    Span::new_with_len(line.len(), 1),
                    harper_core::TokenKind::Newline(1),
                ));
            }

            child
                .tokens
                .iter_mut()
                .for_each(|t| t.span.push_by(chars_traversed));
            if !protected {
                let editable = child
                    .html_edit_ranges
                    .take()
                    .unwrap_or_else(|| child.html_ranges.clone());
                parsed
                    .html_edit_ranges
                    .as_mut()
                    .unwrap()
                    .extend(editable.into_iter().map(|mut range| {
                        range.push_by(chars_traversed);
                        range
                    }));
                parsed
                    .html_ranges
                    .extend(child.html_ranges.into_iter().map(|mut range| {
                        range.push_by(chars_traversed);
                        range
                    }));
                parsed.html_reset_positions.extend(
                    child
                        .html_reset_positions
                        .into_iter()
                        .map(|at| at + chars_traversed),
                );
            }

            chars_traversed += line.len() + 1;
            parsed.tokens.append(&mut child.tokens);
        }

        parsed
    }
}

fn parse_line(source: &[char], parser: Lrc<dyn Parser>, inline_tags: &[Span<char>]) -> Parsed {
    let mut actual = without_initiators(source);
    if actual.is_empty() {
        return Parsed::default();
    }
    let mut actual_source = actual.get_content(source);

    // ignore the special SPDX-License-Identifier comment
    if actual_source.starts_with(&['S', 'P', 'D', 'X', '-']) {
        let Some(terminator) = source.iter().position(|c| *c == '\n') else {
            return Parsed::default();
        };

        actual.start += terminator;

        let Some(new_source) = actual.try_get_content(actual_source) else {
            return Parsed::default();
        };

        actual_source = new_source
    }

    let mut masked = actual_source.to_vec();
    for tag in inline_tags {
        let start = tag.start.saturating_sub(actual.start).min(masked.len());
        let end = tag.end.saturating_sub(actual.start).min(masked.len());
        masked[start..end].fill(' ');
    }
    let mut parsed = parser.parse_with_html_context(&masked);
    let local_tags: Vec<_> = inline_tags
        .iter()
        .map(|tag| {
            Span::new(
                tag.start.saturating_sub(actual.start).min(masked.len()),
                tag.end.saturating_sub(actual.start).min(masked.len()),
            )
        })
        .collect();
    cover_unlintable_spans(&mut parsed.tokens, &local_tags);

    parsed
        .tokens
        .iter_mut()
        .for_each(|t| t.span.push_by(actual.start));
    for range in &mut parsed.html_ranges {
        range.push_by(actual.start);
    }
    for range in parsed.html_edit_ranges.iter_mut().flatten() {
        range.push_by(actual.start);
    }
    for position in &mut parsed.html_reset_positions {
        *position += actual.start;
    }

    parsed
}
