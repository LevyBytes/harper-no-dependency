use crate::linting::{Lint, LintKind, Linter, Suggestion};
use crate::{Document, Span, Token};

/// The Latin letter that a letter of another script looks like, if it looks like one.
fn latin_lookalike(c: char) -> Option<char> {
    Some(match c {
        // Cyrillic
        '\u{0430}' => 'a',
        '\u{0435}' => 'e',
        '\u{043E}' => 'o',
        '\u{0440}' => 'p',
        '\u{0441}' => 'c',
        '\u{0443}' => 'y',
        '\u{0445}' => 'x',
        '\u{0455}' => 's',
        '\u{0456}' => 'i',
        '\u{0458}' => 'j',
        '\u{04BB}' => 'h',
        '\u{0501}' => 'd',
        '\u{051B}' => 'q',
        '\u{051D}' => 'w',
        '\u{0410}' => 'A',
        '\u{0412}' => 'B',
        '\u{0415}' => 'E',
        '\u{041A}' => 'K',
        '\u{041C}' => 'M',
        '\u{041D}' => 'H',
        '\u{041E}' => 'O',
        '\u{0420}' => 'P',
        '\u{0421}' => 'C',
        '\u{0422}' => 'T',
        '\u{0425}' => 'X',
        '\u{0405}' => 'S',
        '\u{0406}' => 'I',
        '\u{0408}' => 'J',
        // Greek
        '\u{03BF}' => 'o',
        '\u{03BD}' => 'v',
        '\u{03B9}' => 'i',
        '\u{0391}' => 'A',
        '\u{0392}' => 'B',
        '\u{0395}' => 'E',
        '\u{0396}' => 'Z',
        '\u{0397}' => 'H',
        '\u{0399}' => 'I',
        '\u{039A}' => 'K',
        '\u{039C}' => 'M',
        '\u{039D}' => 'N',
        '\u{039F}' => 'O',
        '\u{03A1}' => 'P',
        '\u{03A4}' => 'T',
        '\u{03A5}' => 'Y',
        '\u{03A7}' => 'X',
        // Letters of full width
        '\u{FF21}'..='\u{FF3A}' => char::from_u32(c as u32 - 0xFF21 + 'A' as u32)?,
        '\u{FF41}'..='\u{FF5A}' => char::from_u32(c as u32 - 0xFF41 + 'a' as u32)?,
        _ => return None,
    })
}

/// Flags a word that mixes Latin letters with letters of another script that look the same, such
/// as a Cyrillic `а` in `pаyment`. A word that is all in the other script is left alone.
pub(super) struct MarkLookalikeLetters;

impl Linter for MarkLookalikeLetters {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let source = document.get_source();
        let tokens = document.get_tokens();

        let lookalike = |token: &Token| {
            (token.kind.is_unlintable() && token.span.len() == 1)
                .then(|| latin_lookalike(source[token.span.start]))
                .flatten()
        };
        let is_part = |token: &Token| token.kind.is_word() || lookalike(token).is_some();

        let mut lints = Vec::new();
        let mut at = 0;

        while at < tokens.len() {
            if !is_part(&tokens[at]) {
                at += 1;
                continue;
            }

            // The tokens of one word: nothing is between them in the text.
            let mut end = at + 1;
            while end < tokens.len()
                && is_part(&tokens[end])
                && tokens[end - 1].span.end == tokens[end].span.start
            {
                end += 1;
            }

            let span = Span::new(tokens[at].span.start, tokens[end - 1].span.end);
            let word = span.get_content(source);
            let lookalikes = word
                .iter()
                .filter(|c| latin_lookalike(**c).is_some())
                .count();

            if lookalikes > 0 && word.iter().any(char::is_ascii_alphabetic) {
                let latin: Vec<char> = word
                    .iter()
                    .map(|c| latin_lookalike(*c).unwrap_or(*c))
                    .collect();

                lints.push(Lint {
                    span,
                    lint_kind: LintKind::Formatting,
                    message: format!(
                        "This word mixes Latin letters with {lookalikes} of another script that look the same."
                    ),
                    suggestions: vec![Suggestion::ReplaceWith(latin)],
                    priority: 63,
                });
            }

            at = end;
        }

        lints
    }

    fn description(&self) -> &str {
        "Flags words that mix Latin letters with letters of another script that look the same, and offers the Latin ones."
    }
}

#[cfg(test)]
mod tests {
    use super::MarkLookalikeLetters;
    use crate::linting::tests::{assert_no_lints, assert_suggestion_result};

    #[test]
    fn replaces_lookalikes() {
        assert_suggestion_result(
            "The p\u{0430}yment w\u{0430}s m\u{0430}d\u{0435} t\u{03BF} \u{0421}arol by \u{FF41}ccount.",
            MarkLookalikeLetters,
            "The payment was made to Carol by account.",
        );
    }

    #[test]
    fn allows_other_scripts() {
        for text in [
            "The Russian word \u{043C}\u{043E}\u{043B}\u{043E}\u{043A}\u{043E} means milk.",
            "\u{0441}\u{043E}\u{0440}\u{0435}",
            "The Greek letter \u{03BF} is called omicron.",
            "Plain text.",
        ] {
            assert_no_lints(text, MarkLookalikeLetters);
        }
    }
}
