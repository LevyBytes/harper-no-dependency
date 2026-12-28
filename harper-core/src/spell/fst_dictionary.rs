use std::{
    borrow::Cow,
    sync::{Arc, LazyLock},
};

use super::{
    CanonicalWordId, Dictionary, FuzzyMatchResult, MutableDictionary, fuzzy_index::FuzzyIndex,
};
use crate::{CharString, CharStringExt, DictWordMetadata};

/// An immutable dictionary allowing for very fast spellchecking.
///
/// For dictionaries with changing contents, such as user and file dictionaries, prefer
/// [`MutableDictionary`].
pub struct FstDictionary {
    /// Underlying [`super::MutableDictionary`] used for everything except fuzzy finding
    mutable_dict: Arc<MutableDictionary>,
    /// Used for fuzzy-finding the words, whose IDs are in the same order.
    index: FuzzyIndex,
    word_ids: Vec<CanonicalWordId>,
}

static DICT: LazyLock<Arc<FstDictionary>> =
    LazyLock::new(|| Arc::new(FstDictionary::from_shared(MutableDictionary::curated())));

impl PartialEq for FstDictionary {
    fn eq(&self, other: &Self) -> bool {
        self.mutable_dict == other.mutable_dict
    }
}

impl FstDictionary {
    /// Create a dictionary from the curated dictionary included
    /// in the Harper binary.
    pub fn curated() -> Arc<Self> {
        (*DICT).clone()
    }

    /// Construct a new [`FstDictionary`] using a wordlist as a source.
    /// This can be expensive, so only use this if fast fuzzy searches are worth it.
    pub fn new(mut words: Vec<(CharString, DictWordMetadata)>) -> Self {
        words.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        words.dedup_by(|(a, _), (b, _)| a == b);

        let mut mutable_dict = MutableDictionary::new();
        mutable_dict.extend_words(words);

        Self::from_shared(Arc::new(mutable_dict))
    }

    /// Build the fuzzy-finding index on top of an existing [`MutableDictionary`], sharing it
    /// instead of copying it.
    ///
    /// Converting a [`MutableDictionary`] with `.into()` rebuilds it from its words, so a caller
    /// that keeps the original (like [`Self::curated`]) ends up with two resident copies.
    pub fn from_shared(mutable_dict: Arc<MutableDictionary>) -> Self {
        let mut words: Vec<&[char]> = mutable_dict.words_iter().collect();
        words.sort_unstable();
        words.dedup();

        let index = FuzzyIndex::new(words.iter().copied());
        let word_ids = words
            .into_iter()
            .map(CanonicalWordId::from_word_chars)
            .collect();

        FstDictionary {
            mutable_dict,
            index,
            word_ids,
        }
    }
}

/// The matches with the fewest edits, without the word itself.
fn closest(mut found: Vec<FuzzyMatchResult>, max_results: usize) -> Vec<FuzzyMatchResult> {
    found.retain(|v| v.edit_distance > 0);
    found.sort_unstable_by(|a, b| {
        a.edit_distance
            .cmp(&b.edit_distance)
            .then_with(|| a.word.cmp(b.word))
    });
    found.truncate(max_results);
    found
}

impl Dictionary for FstDictionary {
    fn contains_word(&self, word: &[char]) -> bool {
        self.mutable_dict.contains_word(word)
    }

    fn contains_word_str(&self, word: &str) -> bool {
        self.mutable_dict.contains_word_str(word)
    }

    fn get_word_metadata(&self, word: &[char]) -> Option<Cow<'_, DictWordMetadata>> {
        self.mutable_dict.get_word_metadata(word)
    }

    fn get_word_metadata_str(&self, word: &str) -> Option<Cow<'_, DictWordMetadata>> {
        self.mutable_dict.get_word_metadata_str(word)
    }

    fn get_word_metadata_exact(&self, word: &[char]) -> Option<&DictWordMetadata> {
        self.mutable_dict.get_word_metadata_exact(word)
    }

    fn get_correct_capitalizations_of(
        &self,
        word: &[char],
    ) -> Box<dyn Iterator<Item = &[char]> + Send + '_> {
        self.mutable_dict.get_correct_capitalizations_of(word)
    }

    fn fuzzy_match(
        &'_ self,
        word: &[char],
        max_distance: u8,
        max_results: usize,
    ) -> Vec<FuzzyMatchResult<'_>> {
        let word = word.normalized();
        let word_lower = word.to_lower();

        let mut found = self.index.search(&word, max_distance);
        if word_lower != word {
            // A word can be found with both, and then the smaller distance counts.
            found.extend(self.index.search(&word_lower, max_distance));
            found.sort_unstable();
            found.dedup_by_key(|(number, _)| *number);
        }

        let found = found
            .into_iter()
            .map(|(number, edit_distance)| {
                let word = self
                    .mutable_dict
                    .get_word_from_id(&self.word_ids[number])
                    .unwrap();
                let metadata = self.mutable_dict.get_word_metadata_exact(word).unwrap();
                FuzzyMatchResult {
                    word,
                    edit_distance,
                    metadata: Cow::Borrowed(metadata),
                }
            })
            .collect();
        closest(found, max_results)
    }

    fn fuzzy_match_str(
        &'_ self,
        word: &str,
        max_distance: u8,
        max_results: usize,
    ) -> Vec<FuzzyMatchResult<'_>> {
        self.fuzzy_match(
            word.chars().collect::<Vec<_>>().as_slice(),
            max_distance,
            max_results,
        )
    }

    fn words_iter(&self) -> Box<dyn Iterator<Item = &'_ [char]> + Send + '_> {
        self.mutable_dict.words_iter()
    }

    fn word_count(&self) -> usize {
        self.mutable_dict.word_count()
    }

    fn contains_exact_word(&self, word: &[char]) -> bool {
        self.mutable_dict.contains_exact_word(word)
    }

    fn contains_exact_word_str(&self, word: &str) -> bool {
        self.mutable_dict.contains_exact_word_str(word)
    }

    fn get_correct_capitalization_of(&self, word: &[char]) -> Option<&'_ [char]> {
        self.mutable_dict.get_correct_capitalization_of(word)
    }

    fn get_word_from_id(&self, id: &CanonicalWordId) -> Option<&[char]> {
        self.mutable_dict.get_word_from_id(id)
    }

    fn find_words_with_prefix(&self, prefix: &[char]) -> Vec<Cow<'_, [char]>> {
        self.mutable_dict.find_words_with_prefix(prefix)
    }

    fn find_words_with_common_prefix(&self, word: &[char]) -> Vec<Cow<'_, [char]>> {
        self.mutable_dict.find_words_with_common_prefix(word)
    }
}

#[cfg(test)]
mod tests {
    use harper_collections::IterExt;

    use crate::DictWordMetadata;
    use crate::edit_distance::edit_distance_min_alloc;
    use crate::spell::{CanonicalWordId, Dictionary, MutableDictionary};

    use super::FstDictionary;

    fn test_dictionaries(words: &[&str]) -> (MutableDictionary, FstDictionary) {
        let mut mutable = MutableDictionary::new();

        for word in words {
            mutable.append_word_str(word, DictWordMetadata::default());
        }

        let fst = FstDictionary::from(mutable.clone());

        (mutable, fst)
    }

    fn fuzzy_matches<D: Dictionary + ?Sized>(
        dict: &D,
        word: &str,
        max_distance: u8,
        max_results: usize,
    ) -> Vec<(String, u8)> {
        let mut matches = dict
            .fuzzy_match_str(word, max_distance, max_results)
            .into_iter()
            .map(|result| (result.word.iter().collect::<String>(), result.edit_distance))
            .collect_vec();

        matches.sort_unstable_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        matches
    }

    #[test]
    fn curated_shares_the_curated_mutable_dictionary() {
        assert!(std::sync::Arc::ptr_eq(
            &FstDictionary::curated().mutable_dict,
            &MutableDictionary::curated()
        ));
    }

    #[test]
    fn every_curated_word_finds_the_same_words_as_a_table_of_edits() {
        let dict = FstDictionary::curated();
        let words: Vec<_> = dict.words_iter().sorted().collect();
        let (mut row, mut next) = (Vec::new(), Vec::new());

        // Swapped characters count as one edit here and as two there.
        for word in ["speling", "Haloween", "teh", "acomodate", "sdkjfh"] {
            let found = dict.fuzzy_match_str(word, 3, usize::MAX);
            let lower = word.to_lowercase();
            let texts = [word, &lower].map(|text| text.chars().collect::<Vec<_>>());

            for word in &words {
                let edits = texts
                    .iter()
                    .map(|text| edit_distance_min_alloc(text, word, &mut row, &mut next))
                    .min();
                if matches!(edits, Some(1..=3)) {
                    let found = found.iter().find(|found| found.word == *word);
                    assert!(found.is_some_and(|found| Some(found.edit_distance) <= edits));
                }
            }
        }
    }

    #[test]
    fn long_words_and_many_edits() {
        let long = "a".repeat(70);
        let (_, fst) = test_dictionaries(&["spelling", "bell", &long]);

        assert_eq!(
            fuzzy_matches(&fst, "spe", 5, 10),
            [("bell".to_owned(), 4), ("spelling".to_owned(), 5)]
        );
        assert_eq!(fuzzy_matches(&fst, &long, 3, 10), []);
        assert_eq!(fuzzy_matches(&fst, &long[1..], 3, 10), [(long, 1)]);

        // Two characters that are swapped are one edit in a word of any length.
        for length in [62, 63, 64, 70] {
            let word = format!("{}bc", "a".repeat(length - 2));
            let swapped = format!("{}cb", "a".repeat(length - 2));
            let (_, fst) = test_dictionaries(&[&word]);
            assert_eq!(fuzzy_matches(&fst, &swapped, 1, 10), [(word, 1)]);
        }

        // In lowercase, the first character becomes two.
        let word = format!("i\u{307}{}b", "a".repeat(61));
        let (_, fst) = test_dictionaries(&[&word]);
        let written = format!("\u{130}{}", "a".repeat(62));
        assert_eq!(fuzzy_matches(&fst, &written, 1, 10), [(word, 1)]);
    }

    #[test]
    fn on_is_not_nominal() {
        let dict = FstDictionary::curated();

        assert!(!dict.get_word_metadata_str("on").unwrap().is_nominal());
    }

    #[test]
    fn dickens_is_not_a_swear_1656() {
        let dict = FstDictionary::curated();
        let metadata = dict.get_word_metadata_str("Dickens").unwrap();

        assert!(metadata.is_proper_noun());
        assert!(!metadata.is_swear());
        assert!(metadata.derived_from.is_none());
        assert!(dict.contains_exact_word_str("dickens"));
        assert!(dict.get_word_metadata_str("dick").unwrap().is_swear());
    }

    #[test]
    fn fuzzy_result_sorted_by_edit_distance() {
        let dict = FstDictionary::curated();

        let results = dict.fuzzy_match_str("hello", 3, 100);
        let is_sorted_by_dist = results
            .iter()
            .map(|fm| fm.edit_distance)
            .tuple_windows()
            .all(|(a, b)| a <= b);

        assert!(is_sorted_by_dist)
    }

    #[test]
    fn contractions_not_derived() {
        let dict = FstDictionary::curated();

        let contractions = ["there's", "we're", "here's"];

        for contraction in contractions {
            dbg!(contraction);
            assert!(
                dict.get_word_metadata_str(contraction)
                    .unwrap()
                    .derived_from
                    .is_none()
            )
        }
    }

    #[test]
    fn plural_llamas_derived_from_llama() {
        let dict = FstDictionary::curated();

        assert!(
            dict.get_word_metadata_str("llamas")
                .unwrap()
                .derived_from
                .contains(CanonicalWordId::from_word_str("llama"))
        )
    }

    #[test]
    fn plural_cats_derived_from_cat() {
        let dict = FstDictionary::curated();

        assert!(
            dict.get_word_metadata_str("cats")
                .unwrap()
                .derived_from
                .contains(CanonicalWordId::from_word_str("cat"))
        );
    }

    #[test]
    fn unhappy_derived_from_happy() {
        let dict = FstDictionary::curated();

        assert!(
            dict.get_word_metadata_str("unhappy")
                .unwrap()
                .derived_from
                .contains(CanonicalWordId::from_word_str("happy"))
        );
    }

    #[test]
    fn quickly_derived_from_quick() {
        let dict = FstDictionary::curated();

        assert!(
            dict.get_word_metadata_str("quickly")
                .unwrap()
                .derived_from
                .contains(CanonicalWordId::from_word_str("quick"))
        );
    }

    #[test]
    fn lowercase_fuzzy_match_matches_mutable_dictionary() {
        let (mutable, fst) =
            test_dictionaries(&["spelling", "spilling", "selling", "smelling", "shelling"]);

        let mutable_results = fuzzy_matches(&mutable, "speling", 3, 10);
        let fst_results = fuzzy_matches(&fst, "speling", 3, 10);

        assert_eq!(fst_results, mutable_results);
        assert_eq!(fst_results.first(), Some(&(String::from("spelling"), 1)));
    }

    #[test]
    fn capitalized_fuzzy_match_matches_mutable_dictionary() {
        let (mutable, fst) =
            test_dictionaries(&["spelling", "spilling", "selling", "smelling", "shelling"]);

        let mutable_results = fuzzy_matches(&mutable, "Speling", 3, 10);
        let fst_results = fuzzy_matches(&fst, "Speling", 3, 10);

        assert_eq!(fst_results, mutable_results);
        assert_eq!(fst_results.first(), Some(&(String::from("spelling"), 1)));
    }

    #[test]
    fn uppercase_fuzzy_match_matches_mutable_dictionary() {
        let (mutable, fst) =
            test_dictionaries(&["spelling", "spilling", "selling", "smelling", "shelling"]);

        let mutable_results = fuzzy_matches(&mutable, "SPELING", 3, 10);
        let fst_results = fuzzy_matches(&fst, "SPELING", 3, 10);

        assert_eq!(fst_results, mutable_results);
        assert_eq!(fst_results.first(), Some(&(String::from("spelling"), 1)));
    }

    #[test]
    fn query_casing_produces_the_same_fuzzy_matches() {
        let (_, fst) =
            test_dictionaries(&["spelling", "spilling", "selling", "smelling", "shelling"]);

        let lowercase = fuzzy_matches(&fst, "speling", 3, 10);
        let capitalized = fuzzy_matches(&fst, "Speling", 3, 10);
        let uppercase = fuzzy_matches(&fst, "SPELING", 3, 10);

        assert_eq!(lowercase, capitalized);
        assert_eq!(lowercase, uppercase);
    }
}
