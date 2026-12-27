use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

use crate::DictWordMetadata;

use super::sorted_words::SortedWords;
use super::{CanonicalWordId, Dictionary, FstDictionary, FuzzyMatchResult};

/// A [`Dictionary`] optimized for pre- and postfix search.
/// Wraps another dictionary to implement other operations.
pub struct TrieDictionary<D: Dictionary> {
    words: SortedWords,
    inner: D,
}

pub static DICT: LazyLock<Arc<TrieDictionary<Arc<FstDictionary>>>> =
    LazyLock::new(|| Arc::new(TrieDictionary::new(FstDictionary::curated())));

impl TrieDictionary<Arc<FstDictionary>> {
    /// Create a dictionary from the curated dictionary included
    /// in the Harper binary.
    pub fn curated() -> Arc<Self> {
        (*DICT).clone()
    }
}

impl<D: Dictionary> TrieDictionary<D> {
    pub fn new(inner: D) -> Self {
        let words = SortedWords::new(inner.words_iter());

        Self { words, inner }
    }
}

impl<D: Dictionary> Dictionary for TrieDictionary<D> {
    fn contains_word(&self, word: &[char]) -> bool {
        self.inner.contains_word(word)
    }

    fn contains_word_str(&self, word: &str) -> bool {
        self.inner.contains_word_str(word)
    }

    fn contains_exact_word(&self, word: &[char]) -> bool {
        self.inner.contains_exact_word(word)
    }

    fn contains_exact_word_str(&self, word: &str) -> bool {
        self.inner.contains_exact_word_str(word)
    }

    fn fuzzy_match(
        &'_ self,
        word: &[char],
        max_distance: u8,
        max_results: usize,
    ) -> Vec<FuzzyMatchResult<'_>> {
        self.inner.fuzzy_match(word, max_distance, max_results)
    }

    fn fuzzy_match_str(
        &'_ self,
        word: &str,
        max_distance: u8,
        max_results: usize,
    ) -> Vec<FuzzyMatchResult<'_>> {
        self.inner.fuzzy_match_str(word, max_distance, max_results)
    }

    fn get_correct_capitalization_of(&self, word: &[char]) -> Option<&'_ [char]> {
        self.inner.get_correct_capitalization_of(word)
    }

    fn get_word_metadata(&self, word: &[char]) -> Option<Cow<'_, DictWordMetadata>> {
        self.inner.get_word_metadata(word)
    }

    fn get_word_metadata_str(&self, word: &str) -> Option<Cow<'_, DictWordMetadata>> {
        self.inner.get_word_metadata_str(word)
    }

    fn words_iter(&self) -> Box<dyn Iterator<Item = &'_ [char]> + Send + '_> {
        self.inner.words_iter()
    }

    fn word_count(&self) -> usize {
        self.inner.word_count()
    }

    fn get_word_from_id(&self, id: &CanonicalWordId) -> Option<&[char]> {
        self.inner.get_word_from_id(id)
    }

    fn get_word_metadata_exact(&self, word: &[char]) -> Option<&DictWordMetadata> {
        self.inner.get_word_metadata_exact(word)
    }

    fn get_correct_capitalizations_of(
        &self,
        word: &[char],
    ) -> Box<dyn Iterator<Item = &[char]> + Send + '_> {
        self.inner.get_correct_capitalizations_of(word)
    }

    fn find_words_with_prefix(&self, prefix: &[char]) -> Vec<Cow<'_, [char]>> {
        let prefix: String = prefix.iter().collect();

        self.words
            .starting_with(&prefix)
            .map(|word| Cow::Owned(word.chars().collect()))
            .collect()
    }

    fn find_words_with_common_prefix(&self, word: &[char]) -> Vec<Cow<'_, [char]>> {
        let word: String = word.iter().collect();

        self.words
            .prefixes_of(&word)
            .into_iter()
            .map(|word| Cow::Owned(word.chars().collect()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::sync::Arc;

    use crate::DictWordMetadata;
    use crate::char_string::char_string;
    use crate::spell::dictionary::Dictionary;
    use crate::spell::trie_dictionary::TrieDictionary;
    use crate::spell::{MergedDictionary, MutableDictionary};

    #[test]
    fn gets_prefixes_as_expected() {
        let mut inner = MutableDictionary::new();
        inner.append_word_str("predict", DictWordMetadata::default());
        inner.append_word_str("prelude", DictWordMetadata::default());
        inner.append_word_str("preview", DictWordMetadata::default());
        inner.append_word_str("dwight", DictWordMetadata::default());

        let dict = TrieDictionary::new(inner);

        let with_prefix = dict.find_words_with_prefix(char_string!("pre").as_slice());

        assert_eq!(with_prefix.len(), 3);
        assert!(with_prefix.contains(&Cow::Owned(char_string!("predict").into_vec())));
        assert!(with_prefix.contains(&Cow::Owned(char_string!("prelude").into_vec())));
        assert!(with_prefix.contains(&Cow::Owned(char_string!("preview").into_vec())));
    }

    #[test]
    fn gets_common_prefixes_as_expected() {
        let mut inner = MutableDictionary::new();
        inner.append_word_str("pre", DictWordMetadata::default());
        inner.append_word_str("prep", DictWordMetadata::default());
        inner.append_word_str("dwight", DictWordMetadata::default());

        let dict = TrieDictionary::new(inner);

        let with_prefix =
            dict.find_words_with_common_prefix(char_string!("preposition").as_slice());

        assert_eq!(with_prefix.len(), 2);
        assert!(with_prefix.contains(&Cow::Owned(char_string!("pre").into_vec())));
        assert!(with_prefix.contains(&Cow::Owned(char_string!("prep").into_vec())));
    }

    /// The inner dictionary finds the same words by looking at every one of them.
    #[test]
    fn agrees_with_the_inner_dictionary() {
        let inner = MutableDictionary::curated();
        let dict = TrieDictionary::new(inner.clone());

        for word in inner.words_iter().step_by(1000) {
            let prefix = &word[..word.len().min(3)];
            let mut expected = inner.find_words_with_prefix(prefix);
            expected.sort_unstable();
            assert_eq!(dict.find_words_with_prefix(prefix), expected);

            let longer = [word, &['s', 'q']].concat();
            let mut expected = inner.find_words_with_common_prefix(&longer);
            expected.sort_unstable();
            assert_eq!(dict.find_words_with_common_prefix(&longer), expected);
        }
    }

    #[test]
    fn finds_a_word_in_several_dictionaries_once() {
        let mut child = MutableDictionary::new();
        child.append_word_str("prep", DictWordMetadata::default());
        let child = Arc::new(child);

        let mut inner = MergedDictionary::new();
        inner.add_dictionary(child.clone());
        inner.add_dictionary(child);

        let dict = TrieDictionary::new(inner);
        let word = char_string!("prep");

        assert_eq!(dict.find_words_with_prefix(&word), [word.as_slice()]);
        assert_eq!(dict.find_words_with_common_prefix(&word), [word.as_slice()]);
    }
}
