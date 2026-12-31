use harper_core::Lrc;
use harper_core::Span;
use harper_core::Token;
use harper_core::parsers::{Markdown, MarkdownOptions, Parsed, Parser};

use super::{FenceState, add_html_comment_closers, without_initiators};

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

        let mut chars_traversed = 0;

        for line in source.split(|c| *c == '\n') {
            let protected = fence.protects(line);
            let mut child = parse_line(line, self.inner.clone());
            if starts_with_prefix(line) {
                if !protected {
                    parsed
                        .html_ranges
                        .extend(child.html_ranges.into_iter().map(|mut range| {
                            range.push_by(chars_traversed);
                            range
                        }));
                }
                parsed.tokens.push(Token::new(
                    Span::empty(chars_traversed),
                    harper_core::TokenKind::Newline(2),
                ));
                chars_traversed += line.len() + 1;
                continue;
            }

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

fn starts_with_prefix(source: &[char]) -> bool {
    let actual = without_initiators(source);
    let actual_chars = actual.get_content(source);

    matches!(actual_chars, ['@', ..])
}

fn parse_line(source: &[char], parser: Lrc<dyn Parser>) -> Parsed {
    let actual = without_initiators(source);

    if actual.is_empty() {
        return Parsed::default();
    }

    let source = actual.get_content(source);

    let mut parsed = parser.parse_with_html_context(source);
    add_html_comment_closers(source, &parsed.tokens, &mut parsed.html_ranges);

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
