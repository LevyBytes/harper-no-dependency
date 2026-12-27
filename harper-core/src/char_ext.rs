use crate::Punctuation;

mod private {
    pub trait Sealed {}

    impl Sealed for char {}
}

pub trait CharExt: private::Sealed {
    fn is_cjk(&self) -> bool;
    /// Whether a character can be a component of an English word.
    fn is_english_lingual(&self) -> bool;
    fn is_emoji(&self) -> bool;
    fn is_punctuation(&self) -> bool;
    /// Whether the character is an (English) vowel.
    ///
    /// Checks whether the character is in the set (A, E, I, O, U); case-insensitive.
    fn is_vowel(&self) -> bool;
    fn normalized(&self) -> Self;
}

/// The letters of the Latin script, as Unicode 18 has them, in order. Its numerals, such as `Ⅳ`, are
/// not among them.
const LATIN_LETTERS: [(char, char); 40] = [
    ('A', 'Z'),
    ('a', 'z'),
    ('ª', 'ª'),
    ('º', 'º'),
    ('À', 'Ö'),
    ('Ø', 'ö'),
    ('ø', '\u{02B8}'),
    ('\u{02E0}', '\u{02E4}'),
    ('\u{1D00}', '\u{1D25}'),
    ('\u{1D2C}', '\u{1D5C}'),
    ('\u{1D62}', '\u{1D65}'),
    ('\u{1D6B}', '\u{1D77}'),
    ('\u{1D79}', '\u{1DBE}'),
    ('\u{1E00}', '\u{1EFF}'),
    ('\u{2071}', '\u{2071}'),
    ('\u{207F}', '\u{207F}'),
    ('\u{2090}', '\u{209F}'),
    ('\u{212A}', '\u{212B}'),
    ('\u{2132}', '\u{2132}'),
    ('\u{214E}', '\u{214E}'),
    ('\u{2183}', '\u{2184}'),
    ('\u{2C60}', '\u{2C7F}'),
    ('\u{A722}', '\u{A787}'),
    ('\u{A78B}', '\u{A7DD}'),
    ('\u{A7E2}', '\u{A7E2}'),
    ('\u{A7F1}', '\u{A7FF}'),
    ('\u{AB30}', '\u{AB5A}'),
    ('\u{AB5C}', '\u{AB64}'),
    ('\u{AB66}', '\u{AB69}'),
    ('\u{AB6C}', '\u{AB6D}'),
    ('\u{FB00}', '\u{FB06}'),
    ('\u{FF21}', '\u{FF3A}'),
    ('\u{FF41}', '\u{FF5A}'),
    ('\u{10780}', '\u{10785}'),
    ('\u{10787}', '\u{107B0}'),
    ('\u{107B2}', '\u{107BF}'),
    ('\u{1DF00}', '\u{1DF81}'),
    ('\u{1DF90}', '\u{1DF96}'),
    ('\u{1DFCD}', '\u{1DFF2}'),
    ('\u{1DFF5}', '\u{1DFFF}'),
];

impl CharExt for char {
    fn is_english_lingual(&self) -> bool {
        if self.is_ascii() {
            return self.is_ascii_alphabetic();
        }

        let next = LATIN_LETTERS.partition_point(|(first, _)| first <= self);
        self <= &LATIN_LETTERS[next - 1].1
    }

    fn normalized(&self) -> Self {
        match self {
            '\u{2018}' | '\u{2019}' | '\u{02BC}' | '\u{FF07}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{FF02}' => '"',
            '\u{2013}' | '\u{2014}' | '\u{2212}' | '\u{FF0D}' => '-',
            _ => *self,
        }
    }

    fn is_emoji(&self) -> bool {
        // By their blocks.
        matches!(
            self,
            // Miscellaneous Symbols
            '\u{2600}'..='\u{26FF}'
                // Variation Selectors
                | '\u{FE00}'..='\u{FE0F}'
                // Specials
                | '\u{FFF0}'..='\u{FFFF}'
                // Emoticons
                | '\u{1F600}'..='\u{1F64F}'
                // Supplemental Symbols and Pictographs
                | '\u{1F900}'..='\u{1F9FF}'
        )
    }

    fn is_cjk(&self) -> bool {
        // By their blocks.
        matches!(
            self,
            // Hangul Jamo
            '\u{1100}'..='\u{11FF}'
                // CJK Radicals Supplement
                | '\u{2E80}'..='\u{2EFF}'
                // CJK Symbols and Punctuation, Hiragana
                | '\u{3000}'..='\u{309F}'
                // Hangul Compatibility Jamo
                | '\u{3130}'..='\u{318F}'
                // CJK Strokes
                | '\u{31C0}'..='\u{31EF}'
                // Enclosed CJK Letters and Months, CJK Compatibility, CJK Unified Ideographs
                // Extension A
                | '\u{3200}'..='\u{4DBF}'
                // CJK Unified Ideographs
                | '\u{4E00}'..='\u{9FFF}'
                // Hangul Jamo Extended-A
                | '\u{A960}'..='\u{A97F}'
                // Hangul Syllables, Hangul Jamo Extended-B
                | '\u{AC00}'..='\u{D7FF}'
                // CJK Compatibility Ideographs
                | '\u{F900}'..='\u{FAFF}'
                // CJK Compatibility Forms
                | '\u{FE30}'..='\u{FE4F}'
                // CJK Unified Ideographs Extension B
                | '\u{20000}'..='\u{2A6DF}'
                // CJK Unified Ideographs Extensions C, D, E, F and I
                | '\u{2A700}'..='\u{2EE5F}'
                // CJK Compatibility Ideographs Supplement
                | '\u{2F800}'..='\u{2FA1F}'
                // CJK Unified Ideographs Extensions G and H
                | '\u{30000}'..='\u{323AF}'
        )
    }

    fn is_punctuation(&self) -> bool {
        Punctuation::from_char(*self).is_some()
    }

    fn is_vowel(&self) -> bool {
        matches!(self.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u')
    }
}

#[cfg(test)]
mod tests {
    use super::{CharExt, LATIN_LETTERS};

    #[test]
    fn the_table_is_in_order() {
        assert!(LATIN_LETTERS.iter().all(|(first, last)| first <= last));
        assert!(LATIN_LETTERS.windows(2).all(|pair| pair[0].1 < pair[1].0));
    }

    #[test]
    fn the_table_holds_letters_only() {
        for (first, last) in LATIN_LETTERS {
            for c in first..=last {
                assert!(c.is_alphabetic() && !c.is_numeric(), "{c:?}");
            }
        }
    }

    #[test]
    fn letters_of_english_words() {
        for c in "azAZéÖßøŁǅſªºﬁＡｚ".chars() {
            assert!(c.is_english_lingual(), "{c}");
            assert!(c.is_alphabetic(), "{c}");
        }
        for c in "\0 @[`{09-'’«¬×÷\u{0301}ʹΑяא٣Ⅳⅻ①あ한☺\u{FFFD}😀\u{10FFFF}".chars()
        {
            assert!(!c.is_english_lingual(), "{c:?}");
        }
        assert_eq!(
            (char::MIN..=char::MAX)
                .filter(CharExt::is_english_lingual)
                .count(),
            LATIN_LETTERS
                .iter()
                .map(|(first, last)| *last as usize - *first as usize + 1)
                .sum()
        );
    }

    #[test]
    fn blocks() {
        for c in "\u{1100}⺀　あㄱ㇀㈱㐀中ꥠ가\u{D7FF}豈︰𠀀𪜀𮹟\u{2F800}𰀀".chars()
        {
            assert!(c.is_cjk(), "{c:?}");
        }
        for c in "a\u{10FF}\u{1200}\u{30A0}ア\u{A000}\u{A980}\u{E000}\u{FE50}\u{2A6E0}".chars() {
            assert!(!c.is_cjk(), "{c:?}");
        }
        for c in "☀☺\u{FE0F}\u{FFFD}😀🤖".chars() {
            assert!(c.is_emoji(), "{c:?}");
        }
        for c in "a#✂🌍🚀\u{25FF}".chars() {
            assert!(!c.is_emoji(), "{c:?}");
        }
    }

    #[test]
    fn cjk_is_not_english_lingual() {
        assert!(!'世'.is_english_lingual())
    }
}
