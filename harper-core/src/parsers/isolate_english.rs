use super::{Parsed, Parser, Token, TokenStringExt};
use crate::Span;
use crate::language_detection::is_likely_english;
use crate::spell::Dictionary;

/// A parser that wraps another, using heuristics to quickly redact paragraphs of a document that aren't
/// intended to be English text.
pub struct IsolateEnglish<D: Dictionary> {
    inner: Box<dyn Parser>,
    dict: D,
}

impl<D: Dictionary> IsolateEnglish<D> {
    pub fn new(inner: Box<dyn Parser>, dictionary: D) -> Self {
        Self {
            inner,
            dict: dictionary,
        }
    }
}

impl<D: Dictionary> Parser for IsolateEnglish<D> {
    fn markup_format(&self) -> super::MarkupFormat {
        match self.inner.markup_format() {
            super::MarkupFormat::Html => super::MarkupFormat::IsolatedHtml,
            format => format,
        }
    }

    fn parse(&self, source: &[char]) -> Vec<Token> {
        self.parse_with_html_context(source).tokens
    }

    fn parse_with_html_ranges(&self, source: &[char]) -> (Vec<Token>, Vec<Span<char>>) {
        let parsed = self.parse_with_html_context(source);
        (parsed.tokens, parsed.html_ranges)
    }

    fn parse_with_html_context(&self, source: &[char]) -> Parsed {
        let mut parsed = self.inner.parse_with_html_context(source);
        let tokens = std::mem::take(&mut parsed.tokens);

        let mut english_tokens: Vec<Token> = Vec::with_capacity(tokens.len());
        let mut english_regions: Vec<Span<char>> = Vec::new();
        let mut previous_end = 0;

        for chunk in tokens.iter_chunks() {
            let end = chunk.last().map_or(previous_end, |token| token.span.end);
            if chunk.len() < 4 || is_likely_english(chunk, source, &self.dict) {
                english_tokens.extend_from_slice(chunk);
                english_regions.push(Span::new(previous_end, end));
            }
            previous_end = end;
        }

        if self.inner.markup_format() != super::MarkupFormat::Html {
            let editable = parsed
                .html_edit_ranges
                .take()
                .unwrap_or_else(|| parsed.html_ranges.clone());
            let mut retained = Vec::new();
            let mut region_index = 0;
            for range in editable {
                while region_index < english_regions.len()
                    && english_regions[region_index].end <= range.start
                {
                    region_index += 1;
                }
                for region in &english_regions[region_index..] {
                    if region.start >= range.end {
                        break;
                    }
                    let start = range.start.max(region.start);
                    let end = range.end.min(region.end);
                    if start < end {
                        retained.push(Span::new(start, end));
                    }
                }
            }
            parsed.html_edit_ranges = Some(retained);
        }
        parsed.tokens = english_tokens;
        parsed
    }
}

#[cfg(test)]
mod tests {
    use super::IsolateEnglish;
    use crate::spell::FstDictionary;
    use crate::{Document, TokenStringExt, parsers::PlainEnglish};

    /// Assert that the provided text contains _no_ chunks of valid English
    fn assert_no_english(text: &str) {
        let dict = FstDictionary::curated();

        let document = Document::new(
            text,
            &IsolateEnglish::new(Box::new(PlainEnglish), dict.clone()),
            &dict,
        );

        assert_eq!(document.iter_words().count(), 0);
        assert_eq!(document.iter_punctuations().count(), 0);
    }

    /// Assert that, once stripped of non-English chunks, the resulting document looks like another
    /// piece of text.
    fn assert_stripped_english(source: &str, target: &str) {
        let dict = FstDictionary::curated();

        let document = Document::new(
            source,
            &IsolateEnglish::new(Box::new(PlainEnglish), dict.clone()),
            &dict,
        );

        assert_eq!(document.to_string(), target);
    }

    #[test]
    fn mixed_spanish_english_breakfast() {
        assert_no_english(
            "En la mañana, como a dish de los huevos, un poquito of tocino, y a lot of leche.",
        );
    }

    #[test]
    fn discarded_non_english_paragraph_has_no_live_html() {
        use crate::parsers::{Markdown, Parser};

        let source: Vec<char> = "En la mañana, como huevos y tocino, y un poquito de leche. <a href=\"https://example.com/?utm_source=openai\">Más</a>."
            .chars()
            .collect();
        let parser = IsolateEnglish::new(Box::new(Markdown::default()), FstDictionary::curated());
        let parsed = parser.parse_with_html_context(&source);
        assert!(parsed.tokens.is_empty());
        assert!(!parsed.html_ranges.is_empty());
        assert!(parsed.html_edit_ranges.unwrap().is_empty());
    }

    #[test]
    fn mixed_spanish_english_politics() {
        assert_no_english(
            "No estoy of acuerdo con the politics de Los estados unidos ahora; pienso que we need mas diversidad in el gobierno.",
        );
    }

    #[test]
    fn english_no_edit_motto() {
        assert_stripped_english(
            "I have a simple motto in life: ",
            "I have a simple motto in life: ",
        );
    }

    #[test]
    fn chunked_trad_chinese_english() {
        assert_stripped_english(
            "I have a simple motto in life: 如果你渴了，就喝水。",
            "I have a simple motto in life:",
        );
    }

    #[test]
    fn chunked_trad_polish_english() {
        assert_stripped_english(
            "I have a simple motto in life: jeśli jesteś spragniony, napij się wody.",
            "I have a simple motto in life:",
        );
    }
}
