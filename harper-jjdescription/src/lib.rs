mod text;

use harper_core::parsers::{self, Markdown, MarkdownOptions, Parser};
use harper_core::{FindText, Span, Token};
use text::text;

pub struct JJDescriptionParser {
    /// Used to grab the text nodes, and parse them as markdown.
    inner: parsers::Mask<FindText, Markdown>,
}

impl JJDescriptionParser {
    pub fn new(markdown_options: MarkdownOptions) -> Self {
        Self {
            inner: parsers::Mask::new(text, Markdown::new(markdown_options)),
        }
    }
}

impl Parser for JJDescriptionParser {
    fn html_reset_positions(&self, source: &[char]) -> Vec<usize> {
        self.inner.html_reset_positions(source)
    }

    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.parse_with_html_ranges(source).0
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        self.inner.parse_with_html_ranges(source)
    }
}
