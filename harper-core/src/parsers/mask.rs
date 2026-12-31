use super::{Parsed, Parser};
use crate::mask::Masker;
use crate::{Span, Token, TokenKind};

/// Composes a Masker and a Parser to parse only masked chunks of text.
pub struct Mask<M, P>
where
    M: Masker,
    P: Parser,
{
    pub masker: M,
    pub parser: P,
}

impl<M, P> Mask<M, P>
where
    M: Masker,
    P: Parser,
{
    pub fn new(masker: M, parser: P) -> Self {
        Self { masker, parser }
    }
}

impl<M, P> Parser for Mask<M, P>
where
    M: Masker,
    P: Parser,
{
    fn markup_format(&self) -> super::MarkupFormat {
        self.parser.markup_format()
    }

    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.parse_with_html_context(source).tokens
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        let parsed = self.parse_with_html_context(source);
        (parsed.tokens, parsed.html_ranges)
    }

    fn parse_with_html_context(&self, source: &[char]) -> Parsed {
        let mask = self.masker.create_mask(source);
        let mut parsed = Parsed::default();
        let mut last_allowed: Option<Span<char>> = None;

        for (span, content) in mask.iter_allowed(source) {
            // Check for a line break separating the current chunk from the preceding one.
            if let Some(last_allowed) = last_allowed {
                let intervening = Span::new(last_allowed.end, span.start);
                parsed.html_reset_positions.push(span.start);
                if intervening.get_content(source).contains(&'\n') {
                    parsed
                        .tokens
                        .push(Token::new(intervening, TokenKind::ParagraphBreak))
                }
            }

            let mut child = self.parser.parse_with_html_context(content);
            for token in &mut child.tokens {
                token.span.push_by(span.start);
            }
            let mut editable = child
                .html_edit_ranges
                .take()
                .unwrap_or_else(|| child.html_ranges.clone());
            for range in &mut editable {
                range.push_by(span.start);
            }
            parsed
                .html_edit_ranges
                .get_or_insert_with(Vec::new)
                .extend(editable);
            parsed
                .html_ranges
                .extend(child.html_ranges.into_iter().map(|mut range| {
                    range.push_by(span.start);
                    range
                }));
            parsed.html_reset_positions.extend(
                child
                    .html_reset_positions
                    .into_iter()
                    .map(|at| span.start + at),
            );
            parsed.tokens.append(&mut child.tokens);
            last_allowed = Some(span);
        }

        parsed
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use super::Mask;
    use crate::mask::Masker;
    use crate::{Document, Span, Token, parsers::Parser};

    struct CountingMasker(Arc<AtomicUsize>);

    impl Masker for CountingMasker {
        fn create_mask(&self, source: &[char]) -> crate::Mask {
            self.0.fetch_add(1, Ordering::SeqCst);
            crate::Mask::of_text([0..source.len()], source)
        }
    }

    struct TwoHtmlRanges;

    impl Parser for TwoHtmlRanges {
        fn parse(&self, _source: &[char]) -> Vec<Token> {
            Vec::new()
        }

        fn parse_with_html_ranges(&self, _source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
            (Vec::new(), vec![Span::new(0, 3), Span::new(4, 7)])
        }
    }

    #[test]
    fn builds_a_mask_once_for_multiple_html_regions() {
        let calls = Arc::new(AtomicUsize::new(0));
        let parser = Mask::new(CountingMasker(calls.clone()), TwoHtmlRanges);
        Document::new_curated("<a> <b>", &parser);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
