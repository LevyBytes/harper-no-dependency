mod text;

use harper_core::parsers::{self, Markdown, MarkdownOptions, Parser};
use harper_core::{FindText, Token};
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
    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.inner.parse(source)
    }
}
