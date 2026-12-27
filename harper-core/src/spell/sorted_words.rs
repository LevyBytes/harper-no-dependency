/// A fixed list of words, searched by prefix.
///
/// The words are in ascending order, so the ones that share a prefix are side by side. The curated
/// dictionary has about 140,000 words, so all of them are in one buffer, and as UTF-8, which
/// takes a quarter of the memory of [`char`]s and sorts in the same order.
pub struct SortedWords {
    /// The words, one after the other, each of them once.
    text: String,
    /// Where each word ends in `text`.
    ends: Vec<usize>,
}

impl SortedWords {
    pub fn new<'a>(words: impl Iterator<Item = &'a [char]>) -> Self {
        let mut words: Vec<&[char]> = words.collect();
        words.sort_unstable();
        words.dedup();

        let mut text = String::new();
        let mut ends = Vec::with_capacity(words.len());

        for word in words {
            text.extend(word);
            ends.push(text.len());
        }

        text.shrink_to_fit();

        Self { text, ends }
    }

    fn get(&self, index: usize) -> &str {
        let start = if index == 0 { 0 } else { self.ends[index - 1] };
        &self.text[start..self.ends[index]]
    }

    /// The words that start with `prefix`, in ascending order.
    pub fn starting_with(&self, prefix: &str) -> impl Iterator<Item = &str> {
        // Find the first word that does not sort before the prefix.
        let mut low = 0;
        let mut high = self.ends.len();

        while low < high {
            let middle = low + (high - low) / 2;
            if self.get(middle) < prefix {
                low = middle + 1;
            } else {
                high = middle;
            }
        }

        (low..self.ends.len())
            .map(move |index| self.get(index))
            .take_while(move |word| word.starts_with(prefix))
    }

    /// The words that are a prefix of `word`, itself included, from the shortest to the longest.
    pub fn prefixes_of(&self, word: &str) -> Vec<&str> {
        let mut found = Vec::new();

        for end in word
            .char_indices()
            .map(|(start, _)| start)
            .chain([word.len()])
        {
            let prefix = &word[..end];

            // If no word starts with this prefix, none starts with a longer one.
            let Some(first) = self.starting_with(prefix).next() else {
                break;
            };

            // A word sorts before every longer word that starts with it.
            if first == prefix {
                found.push(first);
            }
        }

        found
    }
}

#[cfg(test)]
mod tests {
    use super::SortedWords;

    fn sorted_words(words: &[&str]) -> SortedWords {
        let words: Vec<Vec<char>> = words.iter().map(|word| word.chars().collect()).collect();
        SortedWords::new(words.iter().map(Vec::as_slice))
    }

    fn starting_with<'a>(words: &'a SortedWords, prefix: &str) -> Vec<&'a str> {
        words.starting_with(prefix).collect()
    }

    #[test]
    fn keeps_each_word_once_in_ascending_order() {
        let words = sorted_words(&["b", "a", "b", "ab", "B", "a"]);

        assert_eq!(starting_with(&words, ""), ["B", "a", "ab", "b"]);
    }

    #[test]
    fn finds_words_with_a_prefix() {
        let words = sorted_words(&["prf", "press", "dwight", "pre", "pr", "prep"]);

        assert_eq!(starting_with(&words, "d"), ["dwight"]);
        assert_eq!(starting_with(&words, "pre"), ["pre", "prep", "press"]);
        assert_eq!(starting_with(&words, "press"), ["press"]);
        assert_eq!(starting_with(&words, "prf"), ["prf"]);

        for missing in ["a", "dwights", "pra", "prg", "pressed", "z"] {
            assert!(starting_with(&words, missing).is_empty(), "{missing}");
        }
    }

    #[test]
    fn finds_words_that_are_a_prefix() {
        let words = sorted_words(&["prf", "press", "dwight", "pre", "pr", "prep"]);

        assert_eq!(words.prefixes_of("preposition"), ["pr", "pre", "prep"]);
        assert_eq!(words.prefixes_of("prep"), ["pr", "pre", "prep"]);
        assert_eq!(words.prefixes_of("prints"), ["pr"]);

        for missing in ["", "p", "Pre", "dwigh", "epr", "z"] {
            assert!(words.prefixes_of(missing).is_empty(), "{missing}");
        }
    }

    #[test]
    fn handles_characters_of_any_width() {
        // These take one to four bytes each.
        let words = sorted_words(&["z", "é", "éz", "प", "पé", "😀", "😀z"]);

        assert_eq!(starting_with(&words, "é"), ["é", "éz"]);
        assert_eq!(starting_with(&words, "प"), ["प", "पé"]);
        assert_eq!(words.prefixes_of("😀zé"), ["😀", "😀z"]);
        assert_eq!(words.prefixes_of("पéz"), ["प", "पé"]);
        // Its first byte is the same as that of "é".
        assert!(words.prefixes_of("ê").is_empty());
    }

    #[test]
    fn an_empty_list_has_no_words() {
        let words = sorted_words(&[]);

        assert!(starting_with(&words, "").is_empty());
        assert!(words.prefixes_of("word").is_empty());
    }
}
