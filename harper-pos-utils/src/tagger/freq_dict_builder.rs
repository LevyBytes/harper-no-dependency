#[cfg(feature = "training")]
use std::path::Path;

use harper_collections::HashMap;

use crate::{UPOS, tagger::FreqDict};

/// A mapping between words and the frequency of each UPOS.
/// If an element is missing from the map, it's count is assumed to be zero.
#[derive(Debug, Default)]
pub struct FreqDictBuilder {
    /// How often each word has each tag, in the order of [`UPOS::VARIANTS`].
    mapping: HashMap<String, [usize; UPOS::COUNT]>,
}

impl FreqDictBuilder {
    pub fn new() -> Self {
        Default::default()
    }

    pub fn inc(&mut self, word: &str, tag: &UPOS) {
        let counts = self.mapping.entry(word.to_lowercase()).or_default();
        counts[*tag as usize] += 1;
    }

    /// The tag a word has most often, the first one if there are several.
    fn most_freq_pos(counts: &[usize; UPOS::COUNT]) -> Option<UPOS> {
        let most = *counts.iter().max()?;

        UPOS::iter()
            .zip(counts)
            .find(|(_, count)| **count == most && most > 0)
            .map(|(pos, _)| pos)
    }

    /// Parse a `.conllu` file and use it to train a frequency dictionary.
    /// For error-handling purposes, this function should not be made accessible outside of training.
    #[cfg(feature = "training")]
    pub fn inc_from_conllu_file(&mut self, path: impl AsRef<Path>) {
        use crate::conllu_utils::iter_sentences_in_conllu;

        for sent in iter_sentences_in_conllu(path) {
            for token in sent.tokens {
                if let Some(upos) = token.upos {
                    self.inc(&token.form, &upos)
                }
            }
        }
    }

    pub fn build(self) -> FreqDict {
        let mapping = self
            .mapping
            .into_iter()
            .filter_map(|(word, counts)| Some((word, Self::most_freq_pos(&counts)?)))
            .collect();

        FreqDict { mapping }
    }
}
