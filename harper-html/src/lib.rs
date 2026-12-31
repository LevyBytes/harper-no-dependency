mod text;

use harper_core::parsers::{self, MarkupFormat, Parser, PlainEnglish};
use harper_core::{FindText, Token, TokenKind};
use text::text;

pub struct HtmlParser {
    /// Used to grab the text nodes.
    inner: parsers::Mask<FindText, PlainEnglish>,
}

impl Default for HtmlParser {
    fn default() -> Self {
        Self {
            inner: parsers::Mask::new(text, PlainEnglish),
        }
    }
}

impl Parser for HtmlParser {
    fn markup_format(&self) -> MarkupFormat {
        MarkupFormat::Html
    }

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
