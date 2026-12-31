use std::collections::VecDeque;

use harper_core::parsers::{Parsed, Parser};
use harper_core::{Punctuation, Span, Token, TokenKind, VecExt};
use harper_html::HtmlParser;

use super::{exclude_html_span, without_initiators};

#[derive(Default)]
pub struct JavaDoc {
    html_parser: HtmlParser,
}

impl Parser for JavaDoc {
    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.parse_with_html_context(source).tokens
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        let parsed = self.parse_with_html_context(source);
        (parsed.tokens, parsed.html_ranges)
    }

    fn parse_with_html_context(&self, source: &[char]) -> Parsed {
        let actual = without_initiators(source);
        let actual_source = actual.get_content(source);

        let mut tokens = self.html_parser.parse(actual_source);

        // We need to remove leading spaces and stars from the block of tokens.
        let mut remove_these: VecDeque<usize> = VecDeque::new();

        let mut cursor = 0;

        while cursor < tokens.len() {
            let maybe_newline = &tokens[cursor];

            if let TokenKind::Newline(_) = maybe_newline.kind {
                cursor += 1;

                loop {
                    if cursor >= tokens.len() {
                        break;
                    }

                    let maybe_removable = &tokens[cursor];

                    if matches!(
                        maybe_removable.kind,
                        TokenKind::Punctuation(Punctuation::Star) | TokenKind::Space(_)
                    ) {
                        remove_these.push_back(cursor);
                        cursor += 1;
                    } else {
                        break;
                    }
                }
            } else {
                cursor += 1;
            }
        }

        tokens.remove_indices(remove_these);

        for token in tokens.iter_mut() {
            token.span.push_by(actual.start);
        }

        let inline_tags = super::jsdoc::mark_inline_tags(&mut tokens);
        let mut html_ranges = if actual.is_empty() {
            Vec::new()
        } else {
            vec![actual]
        };
        for tag in inline_tags {
            exclude_html_span(&mut html_ranges, tag);
        }
        let mut html_edit_ranges = html_ranges.clone();

        let mut line_start = actual.start;
        while line_start < actual.end {
            let line_end = source[line_start..actual.end]
                .iter()
                .position(|c| *c == '\n')
                .map_or(actual.end, |offset| line_start + offset);
            let mut tag_start = line_start;
            while tag_start < line_end && source[tag_start].is_whitespace() {
                tag_start += 1;
            }
            while tag_start < line_end && source[tag_start] == '*' {
                tag_start += 1;
            }
            while tag_start < line_end && source[tag_start].is_whitespace() {
                tag_start += 1;
            }
            if source.get(tag_start) == Some(&'@')
                && source
                    .get(tag_start + 1)
                    .is_some_and(char::is_ascii_alphabetic)
            {
                exclude_html_span(&mut html_edit_ranges, Span::new(tag_start, line_end));
            }
            line_start = line_end + 1;
        }

        // Mark @tags as unlintable
        for i in 3..tokens.len() {
            let a = &tokens[i - 3];
            let b = &tokens[i - 2];
            let c = &tokens[i - 1];
            let d = &tokens[i];

            if a.kind.is_at() && b.kind.is_word() && c.kind.is_space() && d.kind.is_word() {
                tokens[i - 3].kind = TokenKind::Unlintable;
                tokens[i - 2].kind = TokenKind::Unlintable;
                tokens[i - 1].kind = TokenKind::Unlintable;
                tokens[i].kind = TokenKind::Unlintable;
            }
        }

        Parsed {
            tokens,
            html_ranges,
            html_edit_ranges: Some(html_edit_ranges),
            ..Parsed::default()
        }
    }
}
