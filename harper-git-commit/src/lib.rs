mod text;

use harper_core::parsers::{self, Markdown, MarkdownOptions, Parsed, Parser};
use harper_core::{FindText, Span, Token, TokenKind};
use text::text;

pub struct GitCommitParser {
    inner: parsers::Mask<FindText, Markdown>,
}

impl GitCommitParser {
    pub fn new(markdown_options: MarkdownOptions) -> Self {
        Self {
            inner: parsers::Mask::new(text, Markdown::new(markdown_options)),
        }
    }
}

impl Default for GitCommitParser {
    fn default() -> Self {
        Self::new(MarkdownOptions::default())
    }
}

impl Parser for GitCommitParser {
    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.parse_with_html_context(source).tokens
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        let parsed = self.parse_with_html_context(source);
        (parsed.tokens, parsed.html_ranges)
    }

    fn parse_with_html_context(&self, source: &[char]) -> Parsed {
        let mut parsed = self.inner.parse_with_html_context(source);

        for token in &mut parsed.tokens {
            if let TokenKind::Space(v) = &mut token.kind {
                *v = (*v).clamp(0, 1);
            }
        }

        parsed
    }
}
