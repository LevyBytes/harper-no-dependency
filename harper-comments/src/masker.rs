use harper_core::spell::MutableDictionary;
use harper_core::{DictWordMetadata, Mask, Masker, Span};

use crate::languages::Language;

/// What a comment has in it if it is not to be checked.
const IGNORE_MARKS: [&str; 8] = [
    "spellchecker:ignore",
    "spellchecker: ignore",
    "spell-checker:ignore",
    "spell-checker: ignore",
    "spellcheck:ignore",
    "spellcheck: ignore",
    "harper:ignore",
    "harper: ignore",
];

/// Finds the comments in the source code of a programming language.
pub struct CommentMasker {
    language: &'static Language,
}

impl CommentMasker {
    pub fn new(language: &'static Language) -> Self {
        Self { language }
    }

    /// Collect the names in the code, so that comments can have them.
    pub fn create_ident_dict(&self, source: &[char]) -> Option<MutableDictionary> {
        let mut names: Vec<&[char]> = self
            .language
            .read(source)
            .names
            .into_iter()
            .map(|place| &source[place])
            .collect();
        names.sort_unstable();
        names.dedup();

        let mut dictionary = MutableDictionary::new();
        dictionary.extend_words(
            names
                .into_iter()
                .map(|name| (name, DictWordMetadata::default())),
        );
        Some(dictionary)
    }
}

impl Masker for CommentMasker {
    fn create_mask(&self, source: &[char]) -> Mask {
        Mask::of_text(self.language.read(source).comments, source)
            .iter_allowed(source)
            .filter_map(|(mut span, chars)| {
                // A real shebang only applies to the first line of the file.
                // The comments after it are still checked.
                if span.start == 0 && chars.starts_with(&['#', '!']) {
                    span = trim_leading_shebang(span, chars)?;
                }

                let text: String = span.get_content(source).iter().collect();
                let is_ignored = IGNORE_MARKS.iter().any(|mark| text.contains(mark));
                (!is_ignored).then_some(span)
            })
            .collect()
    }
}

fn trim_leading_shebang(span: Span<char>, chars: &[char]) -> Option<Span<char>> {
    let first_line_end = chars
        .iter()
        .position(|c| *c == '\n')
        .map_or(chars.len(), |index| index + 1);

    let next_content = chars[first_line_end..]
        .iter()
        .position(|c| !c.is_whitespace())?;

    Some(Span::new(
        span.start + first_line_end + next_content,
        span.end,
    ))
}
