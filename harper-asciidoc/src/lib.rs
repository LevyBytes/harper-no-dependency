mod text;

use harper_core::parsers::{self, Parser, PlainEnglish};
use harper_core::{FindText, Token, TokenKind};
use text::text;

pub struct AsciidocParser {
    inner: parsers::Mask<FindText, PlainEnglish>,
}

impl Default for AsciidocParser {
    fn default() -> Self {
        Self {
            inner: parsers::Mask::new(text, PlainEnglish),
        }
    }
}

impl Parser for AsciidocParser {
    fn parse(&self, source: &[char]) -> Vec<Token> {
        let mut tokens = self.inner.parse(source);

        for token in &mut tokens {
            if let TokenKind::Space(v) = &mut token.kind {
                *v = (*v).clamp(0, 1);
            }
        }

        tokens
    }
}
