mod text;

use harper_core::parsers::{self, Markdown, MarkdownOptions, Parser};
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
    fn html_reset_positions(&self, source: &[char]) -> Vec<usize> {
        self.inner.html_reset_positions(source)
    }

    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.parse_with_html_ranges(source).0
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        let (mut tokens, html_ranges) = self.inner.parse_with_html_ranges(source);

        for token in &mut tokens {
            if let TokenKind::Space(v) = &mut token.kind {
                *v = (*v).clamp(0, 1);
            }
        }

        (tokens, html_ranges)
    }
}
