use super::Parser;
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
    fn html_reset_positions(&self, source: &[char]) -> Vec<usize> {
        let mask = self.masker.create_mask(source);
        let mut positions = Vec::new();
        for (index, (span, content)) in mask.iter_allowed(source).enumerate() {
            if index > 0 {
                positions.push(span.start);
            }
            positions.extend(
                self.parser
                    .html_reset_positions(content)
                    .into_iter()
                    .map(|position| span.start + position),
            );
        }
        positions
    }

    fn markup_format(&self) -> super::MarkupFormat {
        self.parser.markup_format()
    }

    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.parse_with_html_ranges(source).0
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        let mask = self.masker.create_mask(source);

        let mut tokens: Vec<Token> = Vec::new();
        let mut html_ranges = Vec::new();

        let mut last_allowed: Option<Span<char>> = None;

        for (span, content) in mask.iter_allowed(source) {
            // Check for a line break separating the current chunk from the preceding one.
            if let Some(last_allowed) = last_allowed {
                let intervening = Span::new(last_allowed.end, span.start);

                if intervening.get_content(source).contains(&'\n') {
                    tokens.push(Token::new(intervening, TokenKind::ParagraphBreak))
                }
            }

            let (mut new_tokens, new_ranges) = self.parser.parse_with_html_ranges(content);

            for token in new_tokens.iter_mut() {
                token.span.push_by(span.start);
            }

            html_ranges.extend(new_ranges.into_iter().map(|mut range| {
                range.push_by(span.start);
                range
            }));

            tokens.append(&mut new_tokens);
            last_allowed = Some(span);
        }

        (tokens, html_ranges)
    }
}
