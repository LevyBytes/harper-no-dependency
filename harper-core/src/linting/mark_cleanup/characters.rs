use crate::char_ext::CharExt;
use crate::linting::{Lint, LintKind, Linter, Suggestion};
use crate::{Document, Token, TokenKind};

/// The name of a character that has no visible form, if it is one.
fn invisible_name(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{00AD}' => "soft hyphen",
        '\u{034F}' => "combining grapheme joiner",
        '\u{061C}' => "Arabic letter mark",
        '\u{180E}' => "Mongolian vowel separator",
        '\u{200B}' => "zero width space",
        '\u{200C}' => "zero width non-joiner",
        '\u{200D}' => "zero width joiner",
        '\u{200E}' => "left-to-right mark",
        '\u{200F}' => "right-to-left mark",
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => "text direction control",
        '\u{2060}' => "word joiner",
        '\u{2061}'..='\u{2064}' => "invisible operator",
        '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}' => "variation selector",
        '\u{FEFF}' => "zero width no-break space",
        '\u{E0000}'..='\u{E007F}' => "tag character",
        _ => return None,
    })
}

/// The name of a space that is not the ordinary one, if it is one.
fn odd_space_name(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{00A0}' => "no-break space",
        '\u{1680}' => "Ogham space mark",
        '\u{2000}' | '\u{2002}' => "en space",
        '\u{2001}' | '\u{2003}' => "em space",
        '\u{2004}' => "three-per-em space",
        '\u{2005}' => "four-per-em space",
        '\u{2006}' => "six-per-em space",
        '\u{2007}' => "figure space",
        '\u{2008}' => "punctuation space",
        '\u{2009}' => "thin space",
        '\u{200A}' => "hair space",
        '\u{202F}' => "narrow no-break space",
        '\u{205F}' => "medium mathematical space",
        '\u{3000}' => "ideographic space",
        _ => return None,
    })
}

/// The most tags that name the region of a flag, with the tag that ends the name.
const MAX_FLAG_TAGS: usize = 8;

/// Whether a character has a use where it stands, so that it is no mark.
fn has_a_use(c: char, at: usize, source: &[char]) -> bool {
    let before = at.checked_sub(1).and_then(|i| source.get(i)).copied();
    let after = source.get(at + 1).copied();
    // Letters of scripts that join, and emoji, are not Latin and not ASCII.
    let joins = |c: Option<char>| {
        c.is_some_and(|c| {
            !c.is_ascii()
                && !c.is_english_lingual()
                && !c.is_whitespace()
                && invisible_name(c).is_none()
                && odd_space_name(c).is_none()
        })
    };

    match c {
        // A byte order mark starts a file.
        '\u{FEFF}' => at == 0,
        // These join or part letters of Arabic and Indic scripts, and join emoji.
        '\u{200C}' | '\u{200D}' => joins(before) || joins(after),
        // These choose the form of the symbol before them.
        '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}' => {
            before.is_some_and(|c| !c.is_ascii_alphabetic() && !c.is_whitespace())
        }
        // These order text that runs from right to left.
        '\u{061C}' | '\u{200E}' | '\u{200F}' => joins(before) || joins(after),
        // After a black flag, tags name a region, as in the flag of England. The last one ends
        // the name.
        '\u{E0020}'..='\u{E007F}' => {
            let is_letter = |c: &char| ('\u{E0020}'..='\u{E007E}').contains(c);
            // A name is short, so neither search goes further than a name is long.
            let from = at.saturating_sub(MAX_FLAG_TAGS);
            let until = source.len().min(at + MAX_FLAG_TAGS + 1);
            let first = source[from..at]
                .iter()
                .rposition(|c| !is_letter(c))
                .map(|i| from + i)
                .filter(|i| source[*i] == '\u{1F3F4}');
            let last = source[at..until]
                .iter()
                .position(|c| !is_letter(c))
                .filter(|i| source[at + i] == '\u{E007F}')
                .map(|i| at + i);
            first
                .zip(last)
                .is_some_and(|(first, last)| last - first <= MAX_FLAG_TAGS)
        }
        _ => false,
    }
}

/// The tokens that hold one character each which no lexer knows.
///
/// Code is a longer token, with one exception: the Markdown parser gives the text inside an HTML
/// element for code, such as `<kbd>`, a token of its own, which can be one character long. The
/// tags are tokens too, so they are counted here as that parser counts them.
fn lone_characters<'a>(document: &'a Document) -> impl Iterator<Item = (&'a Token, char)> + 'a {
    let source = document.get_source();
    let mut code_depth = 0usize;

    document
        .get_tokens()
        .iter()
        .filter(move |token| {
            match token.kind {
                TokenKind::ParagraphBreak => code_depth = 0,
                TokenKind::Unlintable if token.span.len() > 1 => {
                    let tag: String = token.span.get_content(source).iter().collect();
                    if is_code_tag(&tag, "<") {
                        code_depth += 1;
                    } else if is_code_tag(&tag, "</") {
                        code_depth = code_depth.saturating_sub(1);
                    }
                }
                _ => {}
            }
            code_depth == 0 && token.kind.is_unlintable() && token.span.len() == 1
        })
        .map(|token| (token, source[token.span.start]))
}

/// Whether the text is an HTML tag that opens, with "<", or closes, with "</", an element for
/// code.
fn is_code_tag(text: &str, opening: &str) -> bool {
    ["code", "kbd", "samp"].iter().any(|name| {
        text.strip_prefix(opening)
            .and_then(|rest| rest.get(..name.len()).zip(rest.get(name.len()..)))
            .is_some_and(|(start, rest)| {
                start.eq_ignore_ascii_case(name)
                    && rest.starts_with(|c: char| c == '>' || c.is_ascii_whitespace())
            })
    })
}

/// Flags characters that have no visible form, such as a zero width space inside a word.
pub(super) struct MarkInvisibleCharacters;

impl Linter for MarkInvisibleCharacters {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let source = document.get_source();

        lone_characters(document)
            .filter(|(token, c)| !has_a_use(*c, token.span.start, source))
            .filter_map(|(token, c)| {
                let name = invisible_name(c)?;
                Some(Lint {
                    span: token.span,
                    lint_kind: LintKind::Formatting,
                    suggestions: vec![Suggestion::Remove],
                    message: format!(
                        "An invisible character is here: U+{:04X}, {name}.",
                        c as u32
                    ),
                    priority: 63,
                })
            })
            .collect()
    }

    fn description(&self) -> &str {
        "Flags characters that have no visible form, such as a zero width space, and offers to remove them."
    }
}

/// Flags spaces that are not the ordinary one, such as a narrow no-break space.
pub(super) struct MarkOddSpaces;

impl Linter for MarkOddSpaces {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        lone_characters(document)
            .filter_map(|(token, c)| {
                let name = odd_space_name(c)?;
                Some(Lint {
                    span: token.span,
                    lint_kind: LintKind::Formatting,
                    suggestions: vec![Suggestion::ReplaceWith(vec![' '])],
                    message: format!(
                        "This space is not an ordinary one: U+{:04X}, {name}.",
                        c as u32
                    ),
                    priority: 63,
                })
            })
            .collect()
    }

    fn description(&self) -> &str {
        "Flags spaces that are not the ordinary one, such as a no-break space or a thin space, and offers an ordinary space."
    }
}

#[cfg(test)]
mod tests {
    use super::{MarkInvisibleCharacters, MarkOddSpaces};
    use crate::linting::tests::{assert_lint_count, assert_no_lints, assert_suggestion_result};

    #[test]
    fn removes_invisible_characters() {
        assert_suggestion_result(
            "A zero\u{200B}width space, a soft\u{00AD}hyphen and a word\u{2060} joiner\u{FEFF}.",
            MarkInvisibleCharacters,
            "A zerowidth space, a softhyphen and a word joiner.",
        );
    }

    #[test]
    fn flags_tags_and_direction_controls() {
        assert_lint_count(
            "Hidden\u{E0041}\u{E0042} text and \u{202E}reversed\u{202C} text.",
            MarkInvisibleCharacters,
            4,
        );
    }

    #[test]
    fn allows_characters_in_use() {
        for text in [
            "\u{FEFF}A file may start with a byte order mark.",
            "A family: \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}.",
            "Persian: \u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}.",
            "A heart \u{2764}\u{FE0F} and a keycap 1\u{FE0F}\u{20E3}.",
            "Plain text.",
        ] {
            assert_no_lints(text, MarkInvisibleCharacters);
        }
    }

    #[test]
    fn keeps_the_tags_of_a_flag() {
        let england = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}";
        assert_no_lints(
            &format!("The flag {england} of England."),
            MarkInvisibleCharacters,
        );

        // Tags without the flag, without their end, or more of them than a region has.
        assert_lint_count(
            "A\u{E0067}\u{E0062}\u{E007F} flag.",
            MarkInvisibleCharacters,
            3,
        );
        assert_lint_count(
            "\u{1F3F4}\u{E0067}\u{E0062} flag.",
            MarkInvisibleCharacters,
            2,
        );
        let long = format!("{}{}{}", '\u{1F3F4}', "\u{E0067}".repeat(12), '\u{E007F}');
        assert_lint_count(&long, MarkInvisibleCharacters, 13);

        let very_long = format!(
            "{}{}{}",
            '\u{1F3F4}',
            "\u{E0067}".repeat(40_000),
            '\u{E007F}'
        );
        assert_lint_count(&very_long, MarkInvisibleCharacters, 40_001);
    }

    #[test]
    fn flags_a_selector_after_a_letter() {
        assert_lint_count("A wor\u{FE00}d.", MarkInvisibleCharacters, 1);
    }

    #[test]
    fn replaces_odd_spaces() {
        assert_suggestion_result(
            "A\u{202F}narrow space, a\u{00A0}no-break space and a\u{2009}thin space.",
            MarkOddSpaces,
            "A narrow space, a no-break space and a thin space.",
        );
    }

    #[test]
    fn allows_ordinary_spaces() {
        assert_no_lints("Plain text  with\ttabs\n  and line breaks.", MarkOddSpaces);
    }

    #[test]
    fn leaves_markdown_code_alone() {
        use crate::Document;
        use crate::linting::Linter;

        for text in [
            "Text and `code\u{200B}with\u{00A0}marks`.",
            "Press <kbd>\u{00A0}</kbd> and then <code>\u{200B}</code> to go on.",
            "Press <KBD class=\"key\">\u{200B}</KBD> to go on.",
            "It prints <samp><b>\u{200B}</b></samp> at the end.",
        ] {
            let document = Document::new_markdown_default_curated(text);
            assert!(MarkInvisibleCharacters.lint(&document).is_empty(), "{text}");
            assert!(MarkOddSpaces.lint(&document).is_empty(), "{text}");
        }
    }

    #[test]
    fn reads_the_text_after_html_code() {
        use crate::Document;
        use crate::linting::Linter;

        for text in [
            "Press <kbd>q</kbd> to go\u{200B} on, or\u{00A0}wait.",
            "Press <kbd>q to go on.\n\nThen wait\u{200B} here, or\u{00A0}leave.",
        ] {
            let document = Document::new_markdown_default_curated(text);
            assert_eq!(MarkInvisibleCharacters.lint(&document).len(), 1, "{text}");
            assert_eq!(MarkOddSpaces.lint(&document).len(), 1, "{text}");
        }
    }
}
