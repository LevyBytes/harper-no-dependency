#[cfg(feature = "training")]
use std::path::Path;

use harper_collections::HashMap;
use harper_json::{Deserialize, Serialize};

use crate::UPOS;

use super::Chunker;

/// Tracks the number of times any given UPOS is associated with a noun phrase.
/// Used as the baseline for the chunker.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UPOSFreqDict {
    /// The # of times each [`UPOS`] was not part of an NP subtracted from the number of times it
    /// was.
    pub counts: HashMap<UPOS, isize>,
}

impl UPOSFreqDict {
    pub fn is_likely_np_component(&self, upos: &UPOS) -> bool {
        self.counts.get(upos).cloned().unwrap_or_default() > 0
    }
}

impl Chunker for UPOSFreqDict {
    fn chunk_sentence(&self, _sentence: &[String], tags: &[Option<UPOS>]) -> Vec<bool> {
        tags.iter()
            .map(|t| {
                t.as_ref()
                    .map(|t| self.is_likely_np_component(t))
                    .unwrap_or(false)
            })
            .collect()
    }
}

#[cfg(feature = "training")]
impl UPOSFreqDict {
    /// Increment the count for a particular lint kind.
    pub fn inc_is_np(&mut self, upos: UPOS, is_np: bool) {
        *self.counts.entry(upos).or_default() += if is_np { 1 } else { -1 };
    }

    /// Parse a `.conllu` file and use it to train a frequency dictionary.
    /// For error-handling purposes, this function should not be made accessible outside of training.
    pub fn inc_from_conllu_file(&mut self, path: impl AsRef<Path>) {
        use super::np_extraction::flag_tokens;
        use crate::conllu_utils::iter_sentences_in_conllu;

        for sent in iter_sentences_in_conllu(path) {
            for (token, is_np) in sent.tokens.iter().zip(flag_tokens(&sent)) {
                if let Some(upos) = token.upos {
                    self.inc_is_np(upos, is_np)
                }
            }
        }
    }
}

#[cfg(all(test, feature = "training"))]
mod tests {
    use super::UPOSFreqDict;
    use crate::UPOS::{NOUN, VERB};

    #[test]
    fn counts_the_first_word_of_a_kind() {
        let mut dict = UPOSFreqDict::default();
        dict.inc_is_np(NOUN, true);
        dict.inc_is_np(VERB, false);

        assert_eq!(dict.counts[&NOUN], 1);
        assert_eq!(dict.counts[&VERB], -1);
        assert!(dict.is_likely_np_component(&NOUN));
        assert!(!dict.is_likely_np_component(&VERB));
    }
}
