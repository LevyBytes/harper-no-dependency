use harper_collections::IterExt;
use harper_core::Lrc;
use harper_core::parsers::{Markdown, MarkdownOptions, Parser};
use harper_core::{Punctuation, Span, Token, TokenKind};

use super::{FenceState, without_initiators};

#[derive(Clone)]
pub struct JsDoc {
    inner: Lrc<dyn Parser>,
}

impl JsDoc {
    pub fn new(parser: Lrc<dyn Parser>) -> Self {
        Self { inner: parser }
    }

    pub fn new_markdown(markdown_options: MarkdownOptions) -> Self {
        Self::new(Lrc::new(Markdown::new(markdown_options)))
    }
}

impl Parser for JsDoc {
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
            retain_outside_inline_tags(line, &mut new_ranges, &mut inline_tag_open);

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

/// Inline JSDoc tags may continue onto later comment lines.
pub(super) fn retain_outside_inline_tags(
    line: &[char],
    ranges: &mut Vec<Span<char>>,
    open: &mut bool,
) {
    let actual = without_initiators(line);
    let content = actual.get_content(line);
    let mut protected: Vec<Span<char>> = Vec::new();
    let mut start = (*open).then_some(actual.start);
    let mut at = 0;
    while at < content.len() {
        if *open && content[at] == '}' {
            protected.push(Span::new(start.unwrap(), actual.start + at + 1));
            *open = false;
            start = None;
        } else if !*open && content.get(at..at + 2) == Some(&['{', '@']) {
            *open = true;
            start = Some(actual.start + at);
            at += 1;
        }
        at += 1;
    }
    if let Some(start) = start {
        protected.push(Span::new(start, actual.end));
    }
    ranges.retain(|range| {
        protected
            .iter()
            .all(|tag| range.end <= tag.start || tag.end <= range.start)
    });
}

fn parse_line(source: &[char], parser: Lrc<dyn Parser>) -> (Vec<Token>, Vec<Span<char>>) {
    let actual_line = without_initiators(source);

    if actual_line.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let source_line = actual_line.get_content(source);

    let (mut new_tokens, mut html_ranges) = parser.parse_with_html_ranges(source_line);

    // Handle inline tags
    let inline_tags = mark_inline_tags(&mut new_tokens);
    html_ranges.retain(|range| {
        inline_tags
            .iter()
            .all(|tag| range.end <= tag.start || tag.end <= range.start)
    });

    // Handle the block tag, if it exists on the current line.
    if let Some(tag_start) = new_tokens.iter().tuple_windows().position(|(a, b)| {
        matches!(
            (a, b),
            (
                Token {
                    kind: TokenKind::Punctuation(Punctuation::At),
                    ..
                },
                Token {
                    kind: TokenKind::Word(..),
                    ..
                }
            )
        )
    }) {
        let blocked_at = new_tokens[tag_start].span.start;
        html_ranges.retain(|range| range.end <= blocked_at);
        for token in &mut new_tokens[tag_start..] {
            token.kind = TokenKind::Unlintable;
        }
    }

    for token in new_tokens.iter_mut() {
        token.span.push_by(actual_line.start);
    }
    for range in &mut html_ranges {
        range.push_by(actual_line.start);
    }

    (new_tokens, html_ranges)
}

/// Locate all inline tags (i.e. `{@tag ..}`) and mark them as unlintable
pub(super) fn mark_inline_tags(tokens: &mut [Token]) -> Vec<Span<char>> {
    let mut cursor = 0;
    let mut protected = Vec::new();

    loop {
        if cursor >= tokens.len() {
            break;
        }

        if let Some(new_cursor) = &tokens[cursor..]
            .iter()
            .position(|t| t.kind == TokenKind::Punctuation(Punctuation::OpenCurly))
            .map(|i| i + cursor)
        {
            cursor = *new_cursor;
        } else {
            break;
        }

        if let Some(p) = parse_inline_tag(&tokens[cursor..]) {
            protected.push(Span::new(
                tokens[cursor].span.start,
                tokens[cursor + p - 1].span.end,
            ));
            for tok in &mut tokens[cursor..cursor + p] {
                tok.kind = TokenKind::Unlintable;
            }

            cursor += p;
            continue;
        }
        cursor += 1;
    }
    protected
}

/// Checks if the provided token slice begins with an inline tag, returning its
/// end if so.
fn parse_inline_tag(tokens: &[Token]) -> Option<usize> {
    if !matches!(
        tokens,
        [
            Token {
                kind: TokenKind::Punctuation(Punctuation::OpenCurly),
                ..
            },
            Token {
                kind: TokenKind::Punctuation(Punctuation::At),
                ..
            },
            Token {
                kind: TokenKind::Word(..),
                ..
            },
            ..,
        ]
    ) {
        return None;
    }

    if tokens.len() <= 3 {
        return None;
    }

    let mut cursor = 3;

    while cursor < tokens.len()
        && !matches!(
            tokens.get(cursor),
            Some(Token {
                kind: TokenKind::Punctuation(Punctuation::CloseCurly),
                ..
            })
        )
    {
        cursor += 1;
    }

    // The closing bracket can be missing.
    Some((cursor + 1).min(tokens.len()))
}

#[cfg(test)]
mod tests {
    use harper_core::{Document, Punctuation, TokenKind, parsers::MarkdownOptions};

    use crate::CommentParser;

    #[test]
    fn escapes_loop() {
        let source = "/** This should _not_cause an infinite loop: {@ */";
        let parser =
            CommentParser::new_from_language_id("javascript", MarkdownOptions::default()).unwrap();
        Document::new_curated(source, &parser);
    }

    #[test]
    fn handles_a_tag_without_an_end() {
        for language in ["javascript", "typescript", "java", "solidity"] {
            for source in [
                "/** See {@link Foo",
                "// See {@link Foo\n",
                "/* {@a b\n * {@c d */",
            ] {
                let parser =
                    CommentParser::new_from_language_id(language, MarkdownOptions::default())
                        .unwrap();
                let document = Document::new_curated(source, &parser);
                assert!(document.tokens().any(|t| t.kind.is_unlintable()));
            }
        }
    }

    #[test]
    fn handles_inline_link() {
        let source = "/** See {@link MyClass} and [MyClass's foo property]{@link MyClass#foo}. */";
        let parser =
            CommentParser::new_from_language_id("javascript", MarkdownOptions::default()).unwrap();
        let document = Document::new_curated(source, &parser);

        assert!(matches!(
            document
                .tokens()
                .map(|t| t.kind.clone())
                .collect::<Vec<_>>()
                .as_slice(),
            &[
                TokenKind::Word(..),
                TokenKind::Space(1),
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Space(1),
                TokenKind::Word(..),
                TokenKind::Space(1),
                TokenKind::Punctuation(Punctuation::OpenSquare),
                TokenKind::Word(..),
                TokenKind::Space(1),
                TokenKind::Word(..),
                TokenKind::Space(1),
                TokenKind::Word(..),
                TokenKind::Punctuation(Punctuation::CloseSquare),
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Unlintable,
                TokenKind::Punctuation(Punctuation::Period),
            ]
        ));
    }

    #[test]
    fn handles_class() {
        let source = "/** @class Circle representing a circle. */";
        let parser =
            CommentParser::new_from_language_id("javascript", MarkdownOptions::default()).unwrap();
        let document = Document::new_curated(source, &parser);

        assert!(
            document.tokens().all(|t| t.kind.is_unlintable()
                || t.kind.is_newline()
                || t.kind.is_paragraph_break())
        );
    }
}
