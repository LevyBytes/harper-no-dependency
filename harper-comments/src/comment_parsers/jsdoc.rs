use harper_core::Lrc;
use harper_core::parsers::{Markdown, MarkdownOptions, Parsed, Parser};
use harper_core::{Punctuation, Span, Token, TokenKind};

use super::{FenceState, add_html_comment_closers, cover_unlintable_spans, without_initiators};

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
                inline_tag_spans(line, &mut inline_tag_open)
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

/// Inline JSDoc tags may continue onto later comment lines.
pub(super) fn inline_tag_spans(line: &[char], open: &mut bool) -> Vec<Span<char>> {
    let actual = without_initiators(line);
    let content = actual.get_content(line);
    // `{@` inside Markdown code or an HTML comment is literal text. This
    // extra parse is needed only on lines that can open an inline tag.
    let ignored: Vec<Span<char>> = if !*open && content.windows(2).any(|pair| pair == ['{', '@']) {
        Markdown::default()
            .parse(content)
            .into_iter()
            .filter(|token| token.kind.is_unlintable())
            .map(|mut token| {
                token.span.push_by(actual.start);
                token.span
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut protected: Vec<Span<char>> = Vec::new();
    let mut start = (*open).then_some(actual.start);
    let mut at = 0;
    while at < content.len() {
        if *open && content[at] == '}' {
            protected.push(Span::new(start.unwrap(), actual.start + at + 1));
            *open = false;
            start = None;
        } else if !*open
            && content.get(at..at + 2) == Some(&['{', '@'])
            && !ignored
                .get(ignored.partition_point(|span| span.end <= actual.start + at))
                .is_some_and(|span| span.start <= actual.start + at)
        {
            *open = true;
            start = Some(actual.start + at);
            at += 1;
        }
        at += 1;
    }
    if let Some(start) = start {
        protected.push(Span::new(start, actual.end));
    }
    protected
}

fn parse_line(source: &[char], parser: Lrc<dyn Parser>, inline_tags: &[Span<char>]) -> Parsed {
    let actual_line = without_initiators(source);

    if actual_line.is_empty() {
        return Parsed::default();
    }

    let raw_line = actual_line.get_content(source);
    let mut source_line = raw_line.to_vec();
    for tag in inline_tags {
        let start = tag
            .start
            .saturating_sub(actual_line.start)
            .min(source_line.len());
        let end = tag
            .end
            .saturating_sub(actual_line.start)
            .min(source_line.len());
        source_line[start..end].fill(' ');
    }

    let mut parsed = parser.parse_with_html_context(&source_line);
    add_html_comment_closers(&source_line, &parsed.tokens, &mut parsed.html_ranges);
    let mut html_edit_ranges = parsed
        .html_edit_ranges
        .take()
        .unwrap_or_else(|| parsed.html_ranges.clone());

    let local_tags: Vec<_> = inline_tags
        .iter()
        .map(|tag| {
            Span::new(
                tag.start
                    .saturating_sub(actual_line.start)
                    .min(source_line.len()),
                tag.end
                    .saturating_sub(actual_line.start)
                    .min(source_line.len()),
            )
        })
        .collect();
    cover_unlintable_spans(&mut parsed.tokens, &local_tags);

    // Handle the block tag, if it exists on the current line.
    if raw_line.first() == Some(&'@') && raw_line.get(1).is_some_and(char::is_ascii_alphabetic) {
        html_edit_ranges.clear();
        for token in &mut parsed.tokens {
            token.kind = TokenKind::Unlintable;
        }
    }

    for token in parsed.tokens.iter_mut() {
        token.span.push_by(actual_line.start);
    }
    for range in &mut parsed.html_ranges {
        range.push_by(actual_line.start);
    }
    for range in &mut html_edit_ranges {
        range.push_by(actual_line.start);
    }
    for position in &mut parsed.html_reset_positions {
        *position += actual_line.start;
    }
    parsed.html_edit_ranges = Some(html_edit_ranges);

    parsed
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
    use harper_core::{Document, parsers::MarkdownOptions};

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

        for tag in ["{@link MyClass}", "{@link MyClass#foo}"] {
            let start = source.find(tag).unwrap();
            let end = start + tag.len();
            let mut covered = start;
            for token in document.tokens() {
                if token.span.end <= covered {
                    continue;
                }
                if token.span.start > covered || !token.kind.is_unlintable() {
                    break;
                }
                covered = token.span.end;
                if covered >= end {
                    break;
                }
            }
            assert!(covered >= end, "inline tag is not fully protected: {tag}");
        }
        for word in ["See", "and", "foo", "property"] {
            assert!(
                document.tokens().any(|token| {
                    token.kind.is_word() && document.get_span_content_str(&token.span) == word
                }),
                "surrounding prose was lost: {word}"
            );
        }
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
